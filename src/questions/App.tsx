// Question board page (#5886): data, filters bar, list and live updates.
import {
  For, Show, batch, createEffect, createMemo, createSignal, onCleanup, onMount, untrack,
} from "solid-js";
import type { Component } from "solid-js";
import { createStore, reconcile } from "solid-js/store";
import { QuestionBoardAPI, type QuestionView } from "../shared/question-board";
import { onProjectColorUpdated, projectColorStyle } from "../shared/project-color";
import { onTransportConnectionState } from "../shared/ipc";
import { getZoomState, initZoom, onZoomChange, setUiZoom, ZOOM_STEP } from "../shared/zoom";
import type { UnlistenFn } from "../shared/transport";
import {
  DEFAULT_FILTERS,
  groupKeys,
  groupRows,
  mergeOrder,
  nextWaiting,
  parseFilters,
  reconcileFilters,
  sortedIds,
  type BoardFilters,
} from "./board";
import { createDrafts } from "./drafts";
import FilterBar from "./FilterBar";
import { parsePageView } from "./view";
import QuestionCard, { emptyCardUi, type CardUi } from "./QuestionCard";
import "./styles/questions.css";

export interface QuestionsAppProps {
  embedded?: boolean;
  focusedRoom?: { project: string; room: string; nonce: number } | null;
  onOpenRoomTerminal?: (target: { project: string; room: string; roomKey?: string }) => void;
}

const errorText = (error: unknown): string =>
  error instanceof Error ? error.message : String(error);

const distinct = (values: (string | null)[]): string[] =>
  [...new Set(values.filter((v): v is string => !!v))].sort((a, b) => a.localeCompare(b));

const revealLabel = "Reveal hidden questions in this project";
const hideLabel = "Hide this room's questions for later";
const unhideLabel = "Unhide this room's questions";
const embeddedHideLabel = "Hide room";
const embeddedUnhideLabel = "Unhide room";

const filtersKey = "agentscommander.questions.filters.v1";

function readFilters() {
  try {
    return parseFilters(localStorage.getItem(filtersKey));
  } catch {
    return parseFilters(null);
  }
}

// An opening on a project or room, or embedded in mobile, neither reads nor writes saved filters.
function initialFilters(
  embedded: boolean | undefined,
  focused: ReturnType<typeof parsePageView>["focused"],
) {
  if (embedded) return { filters: { ...DEFAULT_FILTERS }, focus: false };
  if (focused) return { filters: { ...DEFAULT_FILTERS, ...focused }, focus: false };
  return readFilters();
}

function keepRevealedProjects(
  questions: readonly QuestionView[],
  hidden: ReadonlySet<string>,
  currentRevealed: ReadonlySet<string>,
): Set<string> {
  const keep = new Set<string>();
  for (const q of questions) {
    if (!q.roomKey || !hidden.has(q.roomKey)) continue;
    const { project } = groupKeys(q);
    if (currentRevealed.has(project)) keep.add(project);
  }
  return keep;
}

function isSameQuestionInstance(
  previous: QuestionView | undefined,
  next: QuestionView,
): boolean {
  return previous !== undefined &&
    previous.createdAt === next.createdAt &&
    previous.ownerFqn === next.ownerFqn;
}

const QuestionsApp: Component<QuestionsAppProps> = (props) => {
  const pageView = props.embedded
    ? { focused: null, inApp: false }
    : parsePageView(window.location.search);
  const saved = initialFilters(props.embedded, pageView.focused);
  const drafts = createDrafts();
  const [data, setData] = createStore<{ list: QuestionView[] }>({ list: [] });
  const [ui, setUi] = createStore<Record<number, CardUi | undefined>>({});
  const [order, setOrder] = createSignal<number[]>([]);
  const [filters, setFilters] = createSignal<BoardFilters>(saved.filters);
  const [refreshError, setRefreshError] = createSignal<string | null>(null);
  const [loaded, setLoaded] = createSignal(false);
  const byId = createMemo(() => new Map(data.list.map((q) => [q.id, q])));
  const projects = createMemo(() => distinct(data.list.map((q) => q.project)));
  const rooms = createMemo(() => {
    const { project } = filters();
    return distinct(data.list.filter((q) => !project || q.project === project).map((q) => q.room));
  });
  let pendingFocusedRoom: { project: string; room: string } | null = null;
  let pinnedFocusRoom: { project: string; room: string } | null = null;
  let lastFocusedNonce: number | undefined;
  const isPinnedFocus = (f: BoardFilters): boolean =>
    !!props.embedded &&
    pinnedFocusRoom !== null &&
    f.project === pinnedFocusRoom.project &&
    f.room === pinnedFocusRoom.room;
  const [hiddenKeys, setHiddenKeys] = createSignal(new Set<string>());
  const [revealed, setRevealed] = createSignal(new Set<string>());
  const [pendingRooms, setPendingRooms] = createStore<Record<string, boolean>>({});
  const [roomError, setRoomError] = createSignal<string>();
  const groups = createMemo(() => groupRows(order(), byId(), hiddenKeys(), filters()));
  const suppressed = (key: string) => {
    const room = groups().rooms.get(key);
    return !!room?.hidden && !revealed().has(room.project);
  };
  const headerKeys = createMemo(() =>
    groups().rows.filter((key): key is string => typeof key === "string"),
  );
  const [collapsed, setCollapsed] = createSignal(new Set<string>());
  const [focus, setFocus] = createSignal(saved.focus);
  // With a room chosen, Focus waits: the page works as if it were off and keeps its value.
  const focusOn = () => focus() && !filters().room;
  const saveFilters = () => {
    if (props.embedded || pageView.focused) return;
    try {
      localStorage.setItem(filtersKey, JSON.stringify({ ...filters(), focus: focus() }));
    } catch {
      // Storage is optional. Keep the current controls usable in memory.
    }
  };
  const [activeRoom, setActiveRoom] = createSignal<string>();
  let lastOpened: string | undefined;

  const roomOpen = (key: string) => focusOn() ? activeRoom() === key : !collapsed().has(key);
  const hidden = (q: QuestionView) => {
    const { project, room } = groupKeys(q);
    return collapsed().has(project) || !roomOpen(room) || suppressed(room);
  };
  const setExpanded = (key: string, expanded: boolean) => {
    const next = new Set(collapsed());
    if (expanded) next.delete(key);
    else next.add(key);
    setCollapsed(next);
  };
  const toggleReveal = (project: string) => {
    const next = new Set(revealed());
    if (!next.delete(project)) {
      next.add(project);
      setExpanded(project, true);
    }
    setRevealed(next);
  };
  const expandRoom = (key: string) => {
    lastOpened = key;
    if (focusOn()) setActiveRoom(key);
    else setExpanded(key, true);
  };
  const toggleRoom = (key: string) => {
    if (!roomOpen(key)) expandRoom(key);
    else if (focusOn()) setActiveRoom(undefined);
    else setExpanded(key, false);
  };
  const enterFocus = () => {
    const visible = groups().rows.filter((key): key is string => {
      if (typeof key !== "string" || suppressed(key)) return false;
      const room = groups().rooms.get(key);
      return !!room && !collapsed().has(room.project) && !collapsed().has(key);
    });
    setActiveRoom(lastOpened && visible.includes(lastOpened) ? lastOpened : visible[0]);
  };
  const changeFocus = (enabled: boolean) => {
    if (enabled) {
      enterFocus();
    } else {
      // Include filtered-out rooms, even those that arrived while focus was on.
      const next = new Set(collapsed());
      for (const q of data.list) {
        const { room } = groupKeys(q);
        if (room === activeRoom()) next.delete(room);
        else next.add(room);
      }
      setCollapsed(next);
      setActiveRoom(undefined);
    }
    setFocus(enabled);
    saveFilters();
  };

  const [zoom, setZoom] = createSignal(getZoomState().zoom);
  const [zoomReady, setZoomReady] = createSignal(false);
  const changeZoom = (value: number) => {
    void setUiZoom(value).catch((error) => console.error("Failed to change zoom:", error));
  };
  const pendingSends = new Map<number, ReturnType<typeof drafts.capture>>();
  let page!: HTMLDivElement;
  let bar!: HTMLDivElement;
  let list!: HTMLDivElement;

  const uiOf = (id: number): CardUi => ui[id] ?? emptyCardUi();
  const patch = (id: number, p: Partial<CardUi>) => {
    const q = byId().get(id);
    if (!q) return;
    setUi(id, p);
    if ("picks" in p || "draft" in p) drafts.save(q, uiOf(id), pendingSends.get(id));
  };
  const expandMatchingRoom = (
    target: { project: string; room: string },
    questions: readonly QuestionView[],
  ) => {
    const next = new Set(collapsed());
    let changed = false;
    for (const q of questions) {
      if (q.project !== target.project || q.room !== target.room) continue;
      const keys = groupKeys(q);
      if (next.delete(keys.project)) changed = true;
      if (next.delete(keys.room)) changed = true;
    }
    if (changed) setCollapsed(next);
  };
  const resort = () => setOrder(sortedIds(data.list, filters()));
  const setFilter = (p: Partial<BoardFilters>) => {
    pendingFocusedRoom = null;
    pinnedFocusRoom = null;
    const next = { ...filters(), ...p };
    const wasFocusOn = focusOn();
    setFilters(p.project === undefined ? next : reconcileFilters(next, data.list));
    saveFilters();
    resort();
    if (!wasFocusOn && focusOn()) enterFocus();
  };

  createEffect(() => {
    const target = props.focusedRoom;
    if (!target) return;
    const { project, room, nonce } = target;
    if (nonce === lastFocusedNonce) return;
    lastFocusedNonce = nonce;
    untrack(() => {
      const focused = { project, room };
      pinnedFocusRoom = focused;
      batch(() => {
        setFilters({ text: "", project, room, state: "open" });
        setFocus(false);
        if (!loaded()) {
          pendingFocusedRoom = focused;
          return;
        }
        pendingFocusedRoom = null;
        resort();
        expandMatchingRoom(focused, data.list);
      });
    });
  });

  /** First card whose bottom is below the bar's bottom, with its current top. */
  const readAnchor = (): { el: Element; top: number } | null => {
    const barBottom = Math.max(0, bar.getBoundingClientRect().bottom);
    for (const el of list.querySelectorAll("[data-question-id]:not([hidden])")) {
      const rect = el.getBoundingClientRect();
      if (rect.bottom > barBottom) return { el, top: rect.top };
    }
    return null;
  };

  // Moving keyed rows can blur a textarea even when Solid retains its DOM node.
  const preservePosition = (update: () => void) => {
    const anchor = loaded() ? readAnchor() : null;
    const active = document.activeElement;
    const field = active instanceof HTMLTextAreaElement && list.contains(active) ? active : null;
    const start = field?.selectionStart;
    const end = field?.selectionEnd;
    const direction = field?.selectionDirection;
    batch(update);
    if (field?.isConnected && !field.closest("[hidden]") && start != null && end != null) {
      if (document.activeElement !== field) field.focus({ preventScroll: true });
      field.setSelectionRange(start, end, direction);
    }
    if (!props.embedded && anchor?.el.isConnected && !anchor.el.hasAttribute("hidden")) {
      const delta = anchor.el.getBoundingClientRect().top - anchor.top;
      if (delta !== 0) window.scrollBy(0, delta);
    }
  };

  const applyPendingFocusedRoom = (next: readonly QuestionView[]) => {
    const pending = pendingFocusedRoom;
    pendingFocusedRoom = null;
    if (!pending) return;
    pinnedFocusRoom = pending;
    setFilters({ text: "", project: pending.project, room: pending.room, state: "open" });
    setFocus(false);
    expandMatchingRoom(pending, next);
  };

  const reconcileActiveFilters = (next: QuestionView[]) => {
    const current = filters();
    const valid = isPinnedFocus(current) ? current : reconcileFilters(current, next);
    if (valid !== current) {
      setFilters(valid);
      saveFilters();
    }
    return { valid, unchanged: valid === current };
  };

  const reconcileCardUi = (next: readonly QuestionView[]) => {
    // Reconcile mutates the old rows in place, including reused ids.
    const remaining = new Map(byId());
    for (const q of next) {
      const previous = remaining.get(q.id);
      remaining.delete(q.id);
      if (!isSameQuestionInstance(previous, q)) {
        const draft = drafts.read(q, pendingSends.get(q.id));
        setUi(q.id, { ...emptyCardUi(), ...draft });
        continue;
      }
      const picks = uiOf(q.id).picks;
      const kept = drafts.validPicks(q, picks);
      if (kept.length !== picks.length) setUi(q.id, { picks: kept });
    }
    for (const id of remaining.keys()) setUi(id, undefined);
  };

  const apply = (next: QuestionView[], keys: string[] = []) => preservePosition(() => {
    const hidden = new Set(keys);
    setHiddenKeys(hidden);
    if (revealed().size) setRevealed(keepRevealedProjects(next, hidden, revealed()));
    applyPendingFocusedRoom(next);
    const wasFocusOn = loaded() && focusOn();
    const { valid, unchanged } = reconcileActiveFilters(next);
    reconcileCardUi(next);
    setData("list", reconcile(next, { key: "id" }));
    setOrder(loaded() && unchanged
      ? mergeOrder(order(), next, valid) : sortedIds(next, valid));
    if (!wasFocusOn && focusOn()) enterFocus();
    setLoaded(true);
  });

  // At most one list() in flight, plus one follow-up when a trigger arrived meanwhile.
  let inFlight: Promise<void> | undefined;
  let again = false;
  let archiveGeneration = 0;
  let disposed = false;
  const refresh = () => {
    if (disposed) return;
    if (inFlight) again = true;
    else inFlight = loadSnapshots();
    return inFlight;
  };
  const loadSnapshots = async () => {
    try {
      do {
        again = false;
        const generation = archiveGeneration;
        try {
          const before = drafts.snapshot();
          const { questions, hiddenRoomKeys } = await QuestionBoardAPI.list();
          if (disposed) return;
          if (generation !== archiveGeneration) continue;
          apply(questions, hiddenRoomKeys);
          drafts.prune(before, questions);
          setRefreshError(null);
        } catch (error) {
          if (generation !== archiveGeneration) continue;
          if (!disposed) setRefreshError(`Could not refresh: ${errorText(error)}`);
        }
      } while (again && !disposed);
    } finally {
      inFlight = undefined;
    }
  };

  if (pageView.inApp) {
    const project = createMemo(() => filters().project);
    const room = createMemo(() => filters().room);
    let connections = 0;
    const report = async () => {
      const sentOn = connections;
      try {
        await QuestionBoardAPI.reportView(project(), room());
      } catch (error) {
        console.error("Failed to report the question board view:", error);
      }
      // Begun before a reconnection, it may have arrived after a newer report.
      if (sentOn !== connections && !disposed) void report();
    };
    createEffect(() => {
      if (loaded()) void report();
    });
    // A report made offline is lost: repeat the current one on every reconnection.
    const listening = QuestionBoardAPI.onConnected(() => {
      connections++;
      if (loaded()) void report();
    });
    onCleanup(() => void listening.then((off) => off()));
  }

  const changeRoom = async (key: string, hidden: boolean) => {
    if (pendingRooms[key]) return;
    setPendingRooms(key, true);
    setRoomError(undefined);
    try {
      await QuestionBoardAPI.setRoomHidden(key, hidden);
    } catch (error) {
      if (!disposed) setRoomError(`Could not update room: ${errorText(error)}`);
    }
    // A lost reply can still mean the write committed. Always await a fresh snapshot.
    if (disposed) return;
    await refresh();
    if (!disposed) setPendingRooms(key, false);
  };

  const toggle = (id: number) => {
    const q = byId().get(id);
    if (uiOf(id).open) patch(id, { open: false, formOpen: false, menu: false });
    else patch(id, { open: true, formOpen: q?.state === "open", menu: false });
  };

  const send = async (id: number) => {
    if (pendingSends.has(id)) return;
    const q = byId().get(id);
    if (!q) return;
    const sent = drafts.capture(q, uiOf(id));
    const text = sent.draft.trim();
    if (sent.picks.length === 0 && !text) return;
    pendingSends.set(id, sent);
    try {
      try {
        await QuestionBoardAPI.answer(id, sent.picks, text);
      } catch (error) {
        if (!disposed && sent.current()) patch(id, { error: errorText(error) });
        return;
      }
      const unchanged = drafts.remove(sent);
      if (disposed || !sent.current()) return;
      const index = data.list.findIndex((q) => q.id === id);
      if (index >= 0) setData("list", index, "turn", "agent");
      if (!unchanged) return;
      setUi(id, { picks: [], draft: "", open: false, formOpen: false, error: null });
      resort();
      const candidates = order().filter((candidate) => {
        const q = byId().get(candidate);
        return q && !suppressed(groupKeys(q).room);
      });
      const next = nextWaiting(candidates, byId(), id);
      if (next === undefined || disposed) return;
      const { project, room } = groupKeys(byId().get(next)!);
      batch(() => {
        setExpanded(project, true);
        expandRoom(room);
        patch(next, { open: true, formOpen: true });
      });
      const card = list.querySelector(`[data-question-id="${next}"]`);
      card?.scrollIntoView({ block: "nearest" });
      card?.querySelector("textarea")?.focus({ preventScroll: true });
    } finally {
      pendingSends.delete(id);
    }
  };

  const changeState = async (id: number, action: "close" | "reopen") => {
    patch(id, { menu: false });
    try {
      await (action === "close" ? QuestionBoardAPI.close(id) : QuestionBoardAPI.reopen(id));
    } catch (error) {
      patch(id, { error: errorText(error) });
      return;
    }
    patch(id, { error: null, formOpen: action === "reopen" && uiOf(id).open });
    resort();
  };

  // A click outside a card's three-dots area closes that card's menu.
  const closeMenus = (e: MouseEvent) => {
    const dots = e.target instanceof Element ? e.target.closest(".qb-dots") : null;
    const keep = Number(dots?.closest<HTMLElement>("[data-question-id]")?.dataset.questionId);
    for (const id of Object.keys(ui).map(Number)) {
      if (id !== keep && ui[id]?.menu) setUi(id, "menu", false);
    }
  };

  onMount(() => {
    let unsubscribeZoom: (() => void) | undefined;
    let stopZoom: (() => void) | undefined;
    // The shared shortcut handler deliberately skips Shift, needed for + on many layouts.
    const shiftedPlus = (e: KeyboardEvent) => {
      if (e.key !== "+" || !e.shiftKey || !(e.ctrlKey || e.metaKey) ||
          e.altKey || e.isComposing || e.defaultPrevented) return;
      e.preventDefault();
      changeZoom(getZoomState().zoom + ZOOM_STEP);
    };
    if (!props.embedded) {
      document.documentElement.dataset.window = "questions";
      unsubscribeZoom = onZoomChange((state) => setZoom(state.zoom));
      void initZoom("main").then((stop) => {
        if (disposed) return stop();
        stopZoom = stop;
        document.addEventListener("keydown", shiftedPlus);
        setZoomReady(true);
      }).catch((error) => console.error("Failed to initialize zoom:", error));
    }
    const unlistens: Promise<UnlistenFn>[] = [
      QuestionBoardAPI.onChanged(() => void refresh()),
      QuestionBoardAPI.onArchive(() => {
        archiveGeneration++;
        void refresh();
      }),
      onProjectColorUpdated(() => void refresh()),
      onTransportConnectionState((s) => {
        if (s.state === "connected") void refresh();
      }),
    ];
    const flush = () => drafts.flush(data.list, ui);
    const onVisibility = () => {
      if (document.hidden) flush();
      else void refresh();
    };
    window.addEventListener("blur", flush);
    window.addEventListener("pagehide", flush);
    document.addEventListener("visibilitychange", onVisibility);
    const timer = window.setInterval(() => {
      if (!document.hidden && !inFlight && data.list.length > 0) void refresh();
    }, 15_000);
    let gesture: {
      id: number;
      x: number;
      y: number;
      distance: number;
      actionLabel: boolean;
      nativeControl: HTMLInputElement | HTMLTextAreaElement | null;
    } | undefined;
    const pointerDown = (e: PointerEvent) => {
      gesture = undefined;
      const target = e.target;
      if (e.pointerType !== "mouse" || !e.isPrimary || e.button !== 0 ||
          !(target instanceof Element) || !page.contains(target)) return;
      gesture = {
        id: e.pointerId,
        x: e.clientX,
        y: e.clientY,
        distance: 0,
        actionLabel: target.closest(".qb-action-label") !== null,
        nativeControl:
          target instanceof HTMLInputElement || target instanceof HTMLTextAreaElement
            ? target : null,
      };
    };
    const displacement = (e: MouseEvent, origin: { x: number; y: number }) =>
      Math.max(Math.abs(e.clientX - origin.x), Math.abs(e.clientY - origin.y));
    const pointerMove = (e: PointerEvent) => {
      if (e.pointerId !== gesture?.id || !(e.buttons & 1)) return;
      gesture.distance = Math.max(gesture.distance, displacement(e, gesture));
    };
    const pointerCancel = (e: PointerEvent) => {
      if (e.pointerId === gesture?.id) gesture = undefined;
    };
    const hasPageSelection = (control: HTMLInputElement | HTMLTextAreaElement | null) => {
      if (control && page.contains(control)) {
        const { selectionStart, selectionEnd } = control;
        if (typeof selectionStart === "number" && typeof selectionEnd === "number" &&
            selectionStart < selectionEnd) return true;
      }
      const selection = document.getSelection();
      if (!selection || selection.isCollapsed) return false;
      for (let i = 0; i < selection.rangeCount; i++) {
        const range = selection.getRangeAt(i);
        if (!range.collapsed && range.intersectsNode(page)) return true;
      }
      return false;
    };
    const guardSelectionClick = (e: MouseEvent) => {
      const down = gesture;
      gesture = undefined;
      if (!down || e.detail <= 0) return;
      const distance = Math.max(down.distance, displacement(e, down));
      if (distance === 0) return;
      if ((down.actionLabel && distance >= 4) || hasPageSelection(down.nativeControl)) {
        e.preventDefault();
        e.stopPropagation();
      }
    };
    document.addEventListener("pointerdown", pointerDown, true);
    document.addEventListener("pointermove", pointerMove, true);
    document.addEventListener("pointercancel", pointerCancel, true);
    document.addEventListener("click", guardSelectionClick, true);
    document.addEventListener("click", closeMenus);
    let observer: ResizeObserver | undefined;
    if (typeof ResizeObserver !== "undefined") {
      const barHost = props.embedded ? page : document.documentElement;
      observer = new ResizeObserver(() => {
        barHost.style.setProperty("--qb-bar-h", `${bar.offsetHeight}px`);
      });
      observer.observe(bar);
    }
    void refresh();
    onCleanup(() => {
      disposed = true;
      window.clearInterval(timer);
      window.removeEventListener("blur", flush);
      window.removeEventListener("pagehide", flush);
      document.removeEventListener("visibilitychange", onVisibility);
      unsubscribeZoom?.();
      if (!props.embedded) {
        document.removeEventListener("keydown", shiftedPlus);
      }
      stopZoom?.();
      document.removeEventListener("pointerdown", pointerDown, true);
      document.removeEventListener("pointermove", pointerMove, true);
      document.removeEventListener("pointercancel", pointerCancel, true);
      document.removeEventListener("click", guardSelectionClick, true);
      document.removeEventListener("click", closeMenus);
      observer?.disconnect();
      for (const p of unlistens) void p.then((off) => off()).catch(() => undefined);
    });
  });

  const renderCard = (id: number) => (
    <Show when={byId().get(id)}>
      {(q) => (
        <QuestionCard
          q={q()}
          hidden={hidden(q())}
          ui={uiOf(id)}
          patch={(p) => patch(id, p)}
          onToggle={() => toggle(id)}
          onSend={() => void send(id)}
          onClose={() => void changeState(id, "close")}
          onReopen={() => void changeState(id, "reopen")}
        />
      )}
    </Show>
  );

  return (
    <div
      class="qb-page"
      classList={{ "qb-embedded": !!props.embedded }}
      data-ac-testid="questions.root"
      ref={page}
    >
      <FilterBar
        barRef={(el) => { bar = el; }}
        filters={filters()}
        projects={projects()}
        rooms={rooms()}
        focus={focus()}
        collapsible={Boolean(props.embedded)}
        zoom={zoom()}
        zoomReady={zoomReady()}
        onFilterChange={setFilter}
        onFocusChange={(enabled) => preservePosition(() => changeFocus(enabled))}
        onClearFilters={() => setFilter(DEFAULT_FILTERS)}
        onZoomChange={changeZoom}
      />
      <Show when={roomError()}>
        <div class="qb-refresh-error" role="alert">{roomError()}</div>
      </Show>
      <Show when={refreshError()}>
        <div
          data-ac-testid="questions.refreshError"
          class="qb-refresh-error" role="alert">{refreshError()}</div>
      </Show>
      <div class="qb-list" data-ac-testid="questions.list" ref={list}>
        <Show when={loaded() && groups().rows.length === 0}>
          <div class="qb-empty" data-ac-testid="questions.empty">
            No questions match these filters.
            <button type="button" onClick={() => setFilter(DEFAULT_FILTERS)}>Clear filters</button>
          </div>
        </Show>
        <For each={headerKeys()}>
          {(id) => {
            const encoded = encodeURIComponent(id);
            if (groups().projects.has(id)) {
              const project = () => groups().projects.get(id);
              const style = createMemo(() => projectColorStyle(project()?.color));
              return (
                <div class="qb-project-row" style={{ "--qb-project-color": style()?.background }}>
                  <button
                    type="button"
                    class="qb-project"
                    data-ac-testid={`questions.project.${encoded}`}
                    aria-expanded={!collapsed().has(id)}
                    onClick={() => setExpanded(id, collapsed().has(id))}
                  >
                    <span aria-hidden="true">{collapsed().has(id) ? "▸" : "▾"}</span>
                    <span class="qb-project-label" style={style()}>Project</span>
                    <span>: {project()?.name} ({project()?.total})</span>
                  </button>
                  <Show when={project()?.hasHidden}>
                    <button
                      type="button"
                      class="qb-eye"
                      title={revealLabel}
                      aria-label={revealLabel}
                      aria-pressed={revealed().has(id)}
                      onClick={() => toggleReveal(id)}
                    >
                      <svg
                        viewBox="0 0 24 24" fill="none" stroke="currentColor"
                        stroke-width="1.8" aria-hidden="true"
                      >
                        <path d="M2 12s3.5-7 10-7 10 7 10 7-3.5 7-10 7S2 12 2 12Z" />
                        <circle cx="12" cy="12" r="3" />
                        <Show when={!revealed().has(id)}><path d="M3 3l18 18" /></Show>
                      </svg>
                      {project()?.hiddenWaiting}
                    </button>
                  </Show>
                </div>
              );
            }
            const room = () => groups().rooms.get(id);
            const roomHidden = () => {
              const current = room();
              return !current || collapsed().has(current.project) || suppressed(id);
            };
            const label = () => {
              const isHidden = !!room()?.hidden;
              if (props.embedded) return isHidden ? embeddedUnhideLabel : embeddedHideLabel;
              return isHidden ? unhideLabel : hideLabel;
            };
            const firstQ = () => {
              const firstId = room()?.ids[0];
              return firstId === undefined ? undefined : byId().get(firstId);
            };
            const openTerminal = () => {
              const current = room();
              const q = firstQ();
              if (!current || q?.room == null || !props.onOpenRoomTerminal) return;
              props.onOpenRoomTerminal({
                project: groups().projects.get(current.project)?.name ?? q.project,
                room: q.room,
                roomKey: current.actionKey ?? q.roomKey ?? undefined,
              });
            };
            const renderHideButton = () => (
              <Show when={room()?.actionKey}>
                {(key) => (
                  <button
                    type="button"
                    class="qb-room-hide"
                    title={label()}
                    aria-label={label()}
                    disabled={pendingRooms[key()]}
                    onClick={() => void changeRoom(key(), !room()?.hidden)}
                  >{label()}</button>
                )}
              </Show>
            );
            return (
              <div
                class="qb-room-box"
                classList={{ "is-hidden-room": room()?.hidden }}
                hidden={roomHidden()}
              >
                <div class="qb-room-row">
                  <button
                    type="button"
                    class="qb-room"
                    data-ac-testid={`questions.room.${encoded}`}
                    hidden={roomHidden()}
                    aria-expanded={roomOpen(id)}
                    onClick={() => toggleRoom(id)}
                  >
                    <span aria-hidden="true">{roomOpen(id) ? "▾" : "▸"}</span>
                    <span>
                      <strong>{room()?.title}</strong>
                      <span class="qb-room-meta">
                        {room()?.name} · {room()?.waiting} waiting for you ·
                        {" "}{room()?.blocking} blocking
                      </span>
                    </span>
                  </button>
                  <Show when={props.onOpenRoomTerminal} fallback={renderHideButton()}>
                    <Show when={firstQ()?.room != null || room()?.actionKey}>
                      <div class="qb-room-actions">
                        <Show when={firstQ()?.room != null}>
                          <button
                            type="button"
                            class="qb-room-terminal"
                            data-ac-testid={`questions.room.${encoded}.terminal`}
                            onClick={openTerminal}
                          >&gt;_ Terminal</button>
                        </Show>
                        {renderHideButton()}
                      </div>
                    </Show>
                  </Show>
                </div>
                <div class="qb-room-cards" hidden={!roomOpen(id)}>
                  <For each={room()?.ids ?? []}>{renderCard}</For>
                </div>
              </div>
            );
          }}
        </For>
      </div>
    </div>
  );
};

export default QuestionsApp;
