// The `Updates` tab of the sidebar: every room that stopped, in all the projects. It stays
// mounted while `Rooms` is chosen, so the notice of the last dismissal, the fold and the last
// prompts survive a change of tab.
import {
  createEffect, createMemo, createSignal, For, Match, onCleanup, Show, Switch, untrack,
  type Component,
} from "solid-js";
import { onLastPrompt, SessionAPI } from "../../shared/ipc";
import {
  getProjectColor, onProjectColorUpdated, projectColorStyle, type ProjectColor,
} from "../../shared/project-color";
import { QuestionBoardAPI } from "../../shared/question-board";
import { useQuestionBoardCounts } from "../../shared/question-board-counts";
import type { RoomStopMark } from "../../shared/room-stops";
import { toastStore } from "../../shared/stores/toasts";
import { TEMP_ROOMS_GROUPS_KEY } from "../../shared/temp-rooms";
import type { UnlistenFn } from "../../shared/transport";
import type { AcWorkgroup, Session } from "../../shared/types";
import { openRoom, openRoomMenu } from "../room-opener";
import { clockStore } from "../stores/clock";
import { projectStore } from "../stores/project";
import { normalizeProjectPathForCompare } from "../stores/project-refresh";
import {
  loadedRooms, roomStopsStore, type LoadedRoom, type StoppedRoom,
} from "../stores/room-stops";
import { sessionsStore } from "../stores/sessions";
import { sidebarViewStore } from "../stores/sidebar-view";
import { TEMP_ROOMS_LABEL } from "../stores/temp-rooms";
import { orchestratorInFront, questionsOf, sortUpdates, updateText } from "../update-entry";
import UpdateEntry from "./UpdateEntry";

type Update = LoadedRoom & { stop: StoppedRoom; projectName: string };

const DISMISS_NOTICE_MS = 8_000;
const BOARD_ERROR = "The question board could not open. Try again.";

/** Resolves once the listener is on. It never rejects, so a first read can still follow. */
async function listenWhileMounted(register: () => Promise<UnlistenFn>): Promise<void> {
  let disposed = false;
  let unlisten: UnlistenFn | undefined;
  onCleanup(() => {
    disposed = true;
    unlisten?.();
  });
  try {
    unlisten = await register();
    if (disposed) unlisten();
  } catch (error) {
    console.error("[updates] cannot listen for changes:", error);
  }
}

/** Grows with every connection; null while there is none. */
function connection(): number | null {
  return sessionsStore.transportConnected ? sessionsStore.connectionGeneration : null;
}

/** The sessions with their current last prompt: the sidebar only keeps the one it loaded. */
function createCurrentSessions(chosen: () => boolean): () => readonly Session[] {
  const [prompts, setPrompts] = createSignal<ReadonlyMap<string, string | null>>(new Map());
  let sinceRequest = new Map<string, string | null>();

  const load = async (): Promise<void> => {
    const received = new Map<string, string | null>();
    sinceRequest = received;
    try {
      const sessions = await SessionAPI.list();
      if (sinceRequest !== received) return;
      // A prompt that arrived after the request is newer than the answer.
      setPrompts(new Map([...sessions.map((s) => [s.id, s.lastPrompt] as const), ...received]));
    } catch (error) {
      console.error("[updates] cannot read the last prompts:", error);
    }
  };
  const listening = listenWhileMounted(() => onLastPrompt(({ sessionId, text }) => {
    sinceRequest.set(sessionId, text);
    setPrompts((current) => new Map(current).set(sessionId, text));
  }));
  // Prompts sent before the listener was on, or without a connection, are only in the list. It
  // is read when `Updates` opens, and on a reconnection while it is open.
  createEffect(() => {
    if (chosen() && connection() !== null) void listening.then(load);
  });

  return createMemo(() => sessionsStore.sessions.map((session) => {
    const lastPrompt = prompts().get(session.id);
    return lastPrompt === undefined ? session : { ...session, lastPrompt };
  }));
}

/** The color of each project, read once per project and again when it changes. */
function createProjectColors(
  projectPaths: () => ReadonlySet<string>,
): (projectPath: string) => ProjectColor | null {
  const [colors, setColors] = createSignal<ReadonlyMap<string, ProjectColor | null>>(new Map());
  const connectionOf = new Map<string, number>();
  const requests = new Map<string, number>();

  const read = async (path: string): Promise<void> => {
    const request = (requests.get(path) ?? 0) + 1;
    requests.set(path, request);
    try {
      const color = await getProjectColor(path);
      if (requests.get(path) === request) setColors((current) => new Map(current).set(path, color));
    } catch (error) {
      console.error("[updates] cannot read a project color:", error);
    }
  };
  const listening = listenWhileMounted(() => onProjectColorUpdated((path) => {
    if (requests.has(path)) void read(path);
  }));
  createEffect(() => {
    const generation = connection();
    const paths = projectPaths();
    if (generation === null) return;
    void listening.then(() => {
      for (const path of paths) {
        if (connectionOf.get(path) === generation) continue;
        connectionOf.set(path, generation);
        void read(path);
      }
    });
  });

  return (path) => colors().get(path) ?? null;
}

/** Shows failures as a toast; answers whether the mark was made. */
async function markStop(path: string, mark: RoomStopMark): Promise<boolean> {
  try {
    await roomStopsStore.mark(path, mark);
    return true;
  } catch (error) {
    console.error("[updates] room_stops_mark failed:", error);
    const reason = error instanceof Error ? error.message : String(error);
    toastStore.error(`Could not update the entry: ${reason}`);
    return false;
  }
}

/** The one notice with `Undo`. A new one replaces it, and it leaves with its dismissal. */
function createDismissNotice(): (path: string) => void {
  const [notice, setNotice] = createSignal<{ toast: number; path: string } | null>(null);

  createEffect(() => {
    const shown = notice();
    if (!shown) return;
    const record = roomStopsStore.records().find(({ path }) => path === shown.path);
    if (record?.entry?.dismissed && !record.working) return;
    setNotice(null);
    untrack(() => toastStore.dismiss(shown.toast));
  });

  return (path) => {
    const previous = notice();
    if (previous) toastStore.dismiss(previous.toast);
    // Without a `tag`: pushing the same tag again does not restart the 8 s.
    const toast = toastStore.push({
      message: "Room dismissed.",
      durationMs: DISMISS_NOTICE_MS,
      action: { label: "Undo", onClick: () => void markStop(path, "restored") },
    });
    setNotice({ toast, path });
  };
}

function projectNameOf(projectPath: string): string {
  const project = projectStore.projects.find(({ path }) => path === projectPath);
  return project?.folderName ?? TEMP_ROOMS_LABEL;
}

export interface UpdatesViewProps {
  /** The session list is loaded. Until then no room is known to be closed. */
  ready: boolean;
  active?: boolean;
  showHeaderBar?: boolean;
  embedded?: boolean;
  onOpenRoom?: (update: {
    projectPath: string;
    projectName: string;
    room: AcWorkgroup;
  }) => void;
  onOpenBoard?: (view: { project: string; room: string }) => void;
}

const UpdatesView: Component<UpdatesViewProps> = (viewProps) => {
  const chosen = createMemo(() => viewProps.active ?? sidebarViewStore.view() === "updates");
  const [showDismissed, setShowDismissed] = createSignal(false);
  const questionCounts = useQuestionBoardCounts();
  const sessions = createCurrentSessions(chosen);
  const showDismissNotice = createDismissNotice();
  const visibleStops = createMemo(() => roomStopsStore.visible());
  const unopenedCount = createMemo(
    () => visibleStops().filter(({ entry }) => !entry.opened).length,
  );

  const updates = createMemo(() => {
    const rooms = loadedRooms();
    const byPath = new Map<string, Update>();
    for (const stop of roomStopsStore.entries()) {
      const loaded = rooms.get(normalizeProjectPathForCompare(stop.path));
      if (!loaded) continue;
      byPath.set(stop.path, { ...loaded, stop, projectName: projectNameOf(loaded.projectPath) });
    }
    return byPath;
  });
  const colorOf = createProjectColors(createMemo(() => new Set(
    [...updates().values()].map(({ projectPath }) => projectPath)
      .filter((path) => path !== TEMP_ROOMS_GROUPS_KEY),
  )));

  const markOpened = ({ stop }: Update): void => {
    if (!stop.entry.opened) void markStop(stop.path, "opened");
  };
  const dismissOrRestore = async ({ stop }: Update): Promise<void> => {
    if (stop.entry.dismissed) {
      await markStop(stop.path, "restored");
      return;
    }
    if (await markStop(stop.path, "dismissed")) showDismissNotice(stop.path);
  };
  const press = (update: Update): void => {
    markOpened(update);
    if (!viewProps.ready) return;
    if (viewProps.onOpenRoom) {
      viewProps.onOpenRoom({
        projectPath: update.projectPath,
        projectName: update.projectName,
        room: update.room,
      });
      return;
    }
    if (orchestratorInFront(update.room)) return;
    const temporary = update.projectPath === TEMP_ROOMS_GROUPS_KEY;
    void openRoom(temporary ? "temporary" : "project", update.room);
  };
  const openBoard = async ({ projectName, room }: Update): Promise<void> => {
    if (viewProps.onOpenBoard) {
      viewProps.onOpenBoard({ project: projectName, room: room.name });
      return;
    }
    try {
      await QuestionBoardAPI.open({ project: projectName, room: room.name });
    } catch (error) {
      console.error("[updates] question_board_open failed:", error);
      toastStore.error(typeof error === "string" ? error : BOARD_ERROR);
    }
  };

  const Entry: Component<{ update: Update }> = (props) => {
    const text = createMemo(() => updateText({
      projectName: props.update.projectName,
      room: props.update.room,
      entry: props.update.stop.entry,
      sessions: sessions(),
      sessionsLoaded: viewProps.ready,
      questions: questionsOf(props.update.room, questionCounts().rooms),
      nowMs: clockStore.nowMs,
      embedded: viewProps.embedded,
    }));
    return (
      <UpdateEntry
        text={text()}
        entry={props.update.stop.entry}
        projectName={props.update.projectName}
        projectStyle={projectColorStyle(colorOf(props.update.projectPath))}
        roomName={props.update.room.name}
        onPress={() => press(props.update)}
        onMenu={(event) => openRoomMenu(props.update.projectPath, event, props.update.room)}
        onDismissOrRestore={() => void dismissOrRestore(props.update)}
        onOpenBoard={() => void openBoard(props.update)}
      />
    );
  };
  // By path: every change brings new objects, and a drawn entry must keep its focus.
  const Entries: Component<{ stops: StoppedRoom[] }> = (props) => (
    <For each={sortUpdates(props.stops, sidebarViewStore.newestFirst()).map(({ path }) => path)}>
      {(path) => <Show when={updates().get(path)}>{(update) => <Entry update={update()} />}</Show>}
    </For>
  );

  return (
    <div
      class="updates-view"
      role="tabpanel"
      id="sidebar-updates-panel"
      aria-labelledby="sidebar-updates-tab"
      hidden={!chosen()}
    >
      <Show when={chosen()}>
        <Show when={viewProps.showHeaderBar}>
          <div class="updates-mobile-header">
            <span class="updates-mobile-summary">
              {visibleStops().length} {visibleStops().length === 1 ? "update" : "updates"} ·{" "}
              {unopenedCount()} unopened
            </span>
            <button
              type="button"
              class="updates-mobile-sort"
              data-ac-testid="updates.mobileOrder"
              aria-label={sidebarViewStore.newestFirst()
                ? "Newest first. Show oldest first"
                : "Oldest first. Show newest first"}
              onClick={() => sidebarViewStore.toggleOrder()}
            >
              {sidebarViewStore.newestFirst() ? "Newest first ⇅" : "Oldest first ⇅"}
            </button>
          </div>
        </Show>
        <Switch>
          <Match when={roomStopsStore.status() === "loading"}>
            <p class="updates-empty" role="status">Loading updates...</p>
          </Match>
          <Match when={roomStopsStore.status() === "error"}>
            <div class="updates-empty" role="alert">
              <p>Could not load updates.</p>
              <button
                type="button"
                class="update-action"
                data-ac-testid="updates.retry"
                onClick={() => void roomStopsStore.reload()}
              >
                Retry
              </button>
            </div>
          </Match>
          <Match when={roomStopsStore.visible().length === 0}>
            <p class="updates-empty">
              No updates. Rooms appear here when all their agents stop working.
            </p>
          </Match>
        </Switch>
        <Entries stops={roomStopsStore.visible()} />
        <Show when={roomStopsStore.dismissed().length > 0}>
          <button
            type="button"
            class="updates-dismissed-toggle"
            aria-expanded={showDismissed()}
            data-ac-testid="updates.dismissed"
            onClick={() => setShowDismissed((shown) => !shown)}
          >
            {showDismissed() ? "▾" : "▸"} Dismissed ({roomStopsStore.dismissed().length})
          </button>
          <Show when={showDismissed()}>
            <Entries stops={roomStopsStore.dismissed()} />
          </Show>
        </Show>
      </Show>
    </div>
  );
};

export default UpdatesView;
