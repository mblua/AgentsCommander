// Question board page (#5886): data, filters bar, list and live updates.
import { For, Show, createMemo, createSignal, onCleanup, onMount, type Component } from "solid-js";
import { createStore, reconcile } from "solid-js/store";
import { QuestionBoardAPI, type QuestionView } from "../shared/question-board";
import { onTransportConnectionState } from "../shared/ipc";
import type { UnlistenFn } from "../shared/transport";
import {
  DEFAULT_FILTERS,
  mergeOrder,
  nextWaiting,
  sortedIds,
  type BoardFilters,
  type StateFilter,
} from "./board";
import QuestionCard, { emptyCardUi, type CardUi } from "./QuestionCard";
import "./styles/questions.css";

const errorText = (error: unknown): string =>
  error instanceof Error ? error.message : String(error);

const distinct = (values: (string | null)[]): string[] =>
  [...new Set(values.filter((v): v is string => !!v))].sort((a, b) => a.localeCompare(b));

const QuestionsApp: Component = () => {
  const [data, setData] = createStore<{ list: QuestionView[] }>({ list: [] });
  const [ui, setUi] = createStore<Record<number, CardUi>>({});
  const [order, setOrder] = createSignal<number[]>([]);
  const [filters, setFilters] = createSignal<BoardFilters>({ ...DEFAULT_FILTERS });
  const [refreshError, setRefreshError] = createSignal<string | null>(null);
  const [loaded, setLoaded] = createSignal(false);
  const byId = createMemo(() => new Map(data.list.map((q) => [q.id, q])));
  const projects = createMemo(() => distinct(data.list.map((q) => q.project)));
  const rooms = createMemo(() => distinct(data.list.map((q) => q.room)));
  const pendingSends = new Set<number>();
  let page!: HTMLDivElement;
  let bar!: HTMLDivElement;
  let list!: HTMLDivElement;

  const uiOf = (id: number): CardUi => ui[id] ?? emptyCardUi();
  const patch = (id: number, p: Partial<CardUi>) => {
    if (!ui[id]) setUi(id, emptyCardUi());
    setUi(id, p);
  };
  const resort = () => setOrder(sortedIds(data.list, filters()));
  const setFilter = (p: Partial<BoardFilters>) => {
    setFilters({ ...filters(), ...p });
    resort();
  };

  /** First card whose bottom is below the bar's bottom, with its current top. */
  const readAnchor = (): { el: Element; top: number } | null => {
    const barBottom = bar.getBoundingClientRect().bottom;
    for (const el of list.querySelectorAll("[data-question-id]")) {
      const rect = el.getBoundingClientRect();
      if (rect.bottom > barBottom) return { el, top: rect.top };
    }
    return null;
  };

  const apply = (next: QuestionView[]) => {
    const anchor = loaded() ? readAnchor() : null;
    setData("list", reconcile(next, { key: "id" }));
    setOrder(loaded() ? mergeOrder(order(), next, filters()) : sortedIds(next, filters()));
    setLoaded(true);
    if (anchor?.el.isConnected) {
      const delta = anchor.el.getBoundingClientRect().top - anchor.top;
      if (delta !== 0) window.scrollBy(0, delta);
    }
  };

  // At most one list() in flight, plus one follow-up when a trigger arrived meanwhile.
  let inFlight = false;
  let again = false;
  let disposed = false;
  const refresh = async () => {
    if (inFlight) {
      again = true;
      return;
    }
    inFlight = true;
    try {
      do {
        again = false;
        try {
          const { questions } = await QuestionBoardAPI.list();
          if (disposed) return;
          apply(questions);
          setRefreshError(null);
        } catch (error) {
          if (!disposed) setRefreshError(`Could not refresh: ${errorText(error)}`);
        }
      } while (again && !disposed);
    } finally {
      inFlight = false;
    }
  };

  const toggle = (id: number) => {
    const q = byId().get(id);
    if (uiOf(id).open) patch(id, { open: false, formOpen: false, menu: false });
    else patch(id, { open: true, formOpen: q?.state === "open", menu: false });
  };

  const send = async (id: number) => {
    if (pendingSends.has(id)) return;
    const u = uiOf(id);
    const text = u.draft.trim();
    if (u.picks.length === 0 && !text) return;
    pendingSends.add(id);
    try {
      try {
        await QuestionBoardAPI.answer(id, [...u.picks], text);
      } catch (error) {
        patch(id, { error: errorText(error) });
        return;
      }
      const index = data.list.findIndex((q) => q.id === id);
      if (index >= 0) setData("list", index, "turn", "agent");
      patch(id, { picks: [], draft: "", open: false, formOpen: false, error: null });
      resort();
      const next = nextWaiting(order(), byId(), id);
      if (next === undefined) return;
      patch(next, { open: true, formOpen: true });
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
    const keep = Number(dots?.closest("[data-question-id]")?.getAttribute("data-question-id"));
    for (const id of Object.keys(ui).map(Number)) {
      if (id !== keep && ui[id]?.menu) setUi(id, "menu", false);
    }
  };

  onMount(() => {
    document.documentElement.dataset.window = "questions";
    const unlistens: Promise<UnlistenFn>[] = [
      QuestionBoardAPI.onChanged(() => void refresh()),
      onTransportConnectionState((s) => {
        if (s.state === "connected") void refresh();
      }),
    ];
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
      if (!gesture || e.pointerId !== gesture.id || !(e.buttons & 1)) return;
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
      observer = new ResizeObserver(() => {
        document.documentElement.style.setProperty("--qb-bar-h", `${bar.offsetHeight}px`);
      });
      observer.observe(bar);
    }
    void refresh();
    onCleanup(() => {
      disposed = true;
      document.removeEventListener("pointerdown", pointerDown, true);
      document.removeEventListener("pointermove", pointerMove, true);
      document.removeEventListener("pointercancel", pointerCancel, true);
      document.removeEventListener("click", guardSelectionClick, true);
      document.removeEventListener("click", closeMenus);
      observer?.disconnect();
      for (const p of unlistens) void p.then((off) => off()).catch(() => undefined);
    });
  });

  return (
    <div class="qb-page" data-ac-testid="questions.root" ref={page}>
      <div class="qb-bar" ref={bar}>
        <input
          type="search"
          data-ac-testid="questions.search"
          placeholder="Search text..."
          aria-label="Search text"
          value={filters().text}
          onInput={(e) => setFilter({ text: e.currentTarget.value })}
        />
        <select
          aria-label="Project"
          data-ac-testid="questions.filter.project"
          value={filters().project}
          onChange={(e) => setFilter({ project: e.currentTarget.value })}
        >
          <option value="">All projects</option>
          <For each={projects()}>{(p) => <option value={p}>{p}</option>}</For>
        </select>
        <select
          aria-label="Room"
          data-ac-testid="questions.filter.room"
          value={filters().room}
          onChange={(e) => setFilter({ room: e.currentTarget.value })}
        >
          <option value="">All rooms</option>
          <For each={rooms()}>{(r) => <option value={r}>{r}</option>}</For>
        </select>
        <select
          aria-label="State"
          data-ac-testid="questions.filter.state"
          value={filters().state}
          onChange={(e) => setFilter({ state: e.currentTarget.value as StateFilter })}
        >
          <option value="open">Open</option>
          <option value="closed">Closed</option>
          <option value="all">All</option>
        </select>
      </div>
      <Show when={refreshError()}>
        <div
          data-ac-testid="questions.refreshError"
          class="qb-refresh-error" role="alert">{refreshError()}</div>
      </Show>
      <div class="qb-list" data-ac-testid="questions.list" ref={list}>
        <Show when={loaded() && order().length === 0}>
          <div
            data-ac-testid="questions.empty"
            class="qb-empty">No questions match these filters.</div>
        </Show>
        <For each={order()}>
          {(id) => (
            <Show when={byId().get(id)}>
              {(q) => (
                <QuestionCard
                  q={q()}
                  ui={uiOf(id)}
                  patch={(p) => patch(id, p)}
                  onToggle={() => toggle(id)}
                  onSend={() => void send(id)}
                  onClose={() => void changeState(id, "close")}
                  onReopen={() => void changeState(id, "reopen")}
                />
              )}
            </Show>
          )}
        </For>
      </div>
    </div>
  );
};

export default QuestionsApp;
