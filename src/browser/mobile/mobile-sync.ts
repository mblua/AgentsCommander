import { createSignal, onCleanup, type Accessor } from "solid-js";
import {
  getTransportConnectionState,
  onAcProjectRefreshRequested,
  onLastPrompt,
  onProjectArchiveChanged,
  onSessionBusy,
  onSessionComanagedState,
  onSessionCommunicationChanged,
  onSessionContext,
  onSessionCreated,
  onSessionDestroyed,
  onSessionIdle,
  onSessionRenamed,
  onTelegramBridgeAttached,
  onTelegramBridgeDetached,
  onTransportConnectionState,
  onWorkgroupTaskUpdated,
  PtyAPI,
  SessionAPI,
  SettingsAPI,
  TelegramAPI,
} from "../../shared/ipc";
import { taskFirstLine } from "../../shared/markdown";
import {
  getProjectColor,
  onProjectColorUpdated,
  type ProjectColor,
} from "../../shared/project-color";
import { sessionRuntimeState } from "../../shared/session-activity";
import { settingsStore } from "../../shared/stores/settings";
import type { TransportConnectionState, UnlistenFn } from "../../shared/transport";
import type { BridgeInfo, Session, SettingsSnapshot } from "../../shared/types";
import { bridgesStore } from "../../sidebar/stores/bridges";
import { projectStore } from "../../sidebar/stores/project";
import { findLoadedProjectPathForRefresh } from "../../sidebar/stores/project-refresh";
import { roomStopsStore } from "../../sidebar/stores/room-stops";
import { sessionsStore } from "../../sidebar/stores/sessions";
import { tempRoomsStore } from "../../sidebar/stores/temp-rooms";

const SESSION_LIST_MAX_ATTEMPTS = 5;
const SESSION_LIST_RETRY_MS = 25;

export interface MobileSyncHandle {
  ready: Accessor<boolean>;
  projectColors: Accessor<ReadonlyMap<string, ProjectColor | null>>;
  lastPrompts: Accessor<ReadonlyMap<string, string | null>>;
}

type BridgeDelta =
  | { kind: "attach"; info: BridgeInfo }
  | { kind: "detach"; sessionId: string };

async function runBestEffort<T>(
  task: () => Promise<T>,
  label: string,
  isDisposed: () => boolean,
): Promise<T | null> {
  try {
    return await task();
  } catch (error) {
    if (!isDisposed()) console.warn(`[mobile-sync] ${label} failed:`, error);
    return null;
  }
}

async function initProjectsFromSettings(
  appSettings: SettingsSnapshot,
  isDisposed: () => boolean,
): Promise<void> {
  await runBestEffort(
    () =>
      projectStore.initFromSettings(
        appSettings.projectPaths ?? [],
        appSettings.projectPath ?? null,
        appSettings.archivedProjectPaths ?? [],
        appSettings.projectPathResolution,
      ),
    "initFromSettings",
    isDisposed,
  );
}

async function reloadLoadedProjects(isDisposed: () => boolean): Promise<void> {
  const results = await Promise.allSettled(
    projectStore.projects.map((project) => projectStore.reloadProject(project.path)),
  );
  for (const result of results) {
    if (result.status === "rejected" && !isDisposed()) {
      console.warn("[mobile-sync] reloadProject failed:", result.reason);
    }
  }
}

async function hydrateProjects(
  appSettings: SettingsSnapshot | null,
  isReconnect: boolean,
  isStillCurrent: () => boolean,
  isDisposed: () => boolean,
): Promise<boolean> {
  if (appSettings !== null) {
    await initProjectsFromSettings(appSettings, isDisposed);
    if (!isStillCurrent()) return false;
  }
  if (isReconnect && projectStore.projects.length > 0) {
    await reloadLoadedProjects(isDisposed);
    if (!isStillCurrent()) return false;
  }
  return true;
}

/** Live WebSocket store synchronization for the mobile shell without mounting
 *  desktop SidebarApp or mutating desktop selection authority. */
export function useMobileSync(): MobileSyncHandle {
  const [ready, setReady] = createSignal(false);
  const [projectColors, setProjectColors] = createSignal<
    ReadonlyMap<string, ProjectColor | null>
  >(new Map());
  const [lastPrompts, setLastPrompts] = createSignal<ReadonlyMap<string, string | null>>(
    new Map(),
  );

  let disposed = false;
  let hasConnectedOnce = false;
  let hydrateEpoch = 0;
  let observedConnection: TransportConnectionState = {
    state: "disconnected",
    generation: -1,
  };
  const unlisteners: UnlistenFn[] = [];
  const colorRequestIds = new Map<string, number>();
  let livePromptsDuringList: Map<string, string | null> | null = null;
  let liveContextDuringHydrate: Set<string> | null = null;
  let liveBridgesDuringList: BridgeDelta[] | null = null;

  const isCurrentEpoch = (epoch: number): boolean => !disposed && epoch === hydrateEpoch;

  const setPromptEntry = (sessionId: string, text: string | null): void => {
    setLastPrompts((prev) => {
      if (prev.get(sessionId) === text) return prev;
      const next = new Map(prev);
      next.set(sessionId, text);
      return next;
    });
  };

  const deletePromptEntry = (sessionId: string): void => {
    setLastPrompts((prev) => {
      if (!prev.has(sessionId)) return prev;
      const next = new Map(prev);
      next.delete(sessionId);
      return next;
    });
  };

  const upsertBridge = (info: BridgeInfo): void => {
    bridgesStore.removeBridge(info.sessionId);
    bridgesStore.addBridge(info);
  };

  const refreshProjectColor = async (incomingPath: string): Promise<void> => {
    const canonical =
      findLoadedProjectPathForRefresh(projectStore.projects, incomingPath) ?? incomingPath;
    const requestId = (colorRequestIds.get(canonical) ?? 0) + 1;
    colorRequestIds.set(canonical, requestId);
    try {
      const color = await getProjectColor(canonical);
      if (disposed || colorRequestIds.get(canonical) !== requestId) return;
      setProjectColors((prev) => {
        if (prev.get(canonical) === color) return prev;
        const next = new Map(prev);
        next.set(canonical, color);
        return next;
      });
    } catch (error) {
      if (!disposed) {
        console.warn("[mobile-sync] getProjectColor failed:", canonical, error);
      }
    }
  };

  const hydrateSessionsAndContext = async (
    isReconnect: boolean,
    epoch: number,
  ): Promise<void> => {
    let listedSessions: Session[] | null = null;
    try {
      for (let attempt = 0; attempt < SESSION_LIST_MAX_ATTEMPTS; attempt++) {
        const generation = sessionsStore.rowMembershipGeneration;
        const capturedPrompts = new Map<string, string | null>();
        livePromptsDuringList = capturedPrompts;
        const sessions = await SessionAPI.list();
        if (livePromptsDuringList === capturedPrompts) livePromptsDuringList = null;
        if (!isCurrentEpoch(epoch)) return;
        if (sessionsStore.setSessionsIfRowMembershipUnchanged(sessions, generation)) {
          listedSessions = sessions;
          setLastPrompts(() => {
            const next = new Map<string, string | null>();
            for (const item of sessions) next.set(item.id, item.lastPrompt);
            for (const [id, text] of capturedPrompts) next.set(id, text);
            return next;
          });
          break;
        }
        await new Promise((resolve) => setTimeout(resolve, SESSION_LIST_RETRY_MS));
        if (!isCurrentEpoch(epoch)) return;
      }
    } catch (error) {
      livePromptsDuringList = null;
      if (!disposed) console.warn("[mobile-sync] list_sessions failed:", error);
    }
    if (!isCurrentEpoch(epoch)) return;

    const liveWithAgent = (listedSessions ?? sessionsStore.sessions).filter(
      (item) => item.agentId !== null && sessionRuntimeState(item.status) !== "exited",
    );
    const seenContext = new Set<string>();
    liveContextDuringHydrate = seenContext;
    await Promise.allSettled(
      liveWithAgent.map(async (item) => {
        try {
          const percent = await PtyAPI.getSessionContext(item.id);
          if (!isCurrentEpoch(epoch) || seenContext.has(item.id)) return;
          if (isReconnect) {
            sessionsStore.setSessionContext(item.id, percent);
          } else {
            sessionsStore.hydrateSessionContext(item.id, percent);
          }
        } catch (error) {
          if (!disposed) {
            console.warn("[mobile-sync] getSessionContext failed:", item.id, error);
          }
        }
      }),
    );
    if (liveContextDuringHydrate === seenContext) liveContextDuringHydrate = null;
  };

  const hydrateBridges = async (epoch: number): Promise<void> => {
    const capturedDeltas: BridgeDelta[] = [];
    liveBridgesDuringList = capturedDeltas;
    try {
      const bridges = await TelegramAPI.listBridges();
      if (liveBridgesDuringList === capturedDeltas) liveBridgesDuringList = null;
      if (!isCurrentEpoch(epoch)) return;
      bridgesStore.setBridges(bridges);
      for (const delta of capturedDeltas) {
        if (delta.kind === "attach") upsertBridge(delta.info);
        else bridgesStore.removeBridge(delta.sessionId);
      }
    } catch (error) {
      if (liveBridgesDuringList === capturedDeltas) liveBridgesDuringList = null;
      if (!disposed) console.warn("[mobile-sync] listBridges failed:", error);
    }
  };

  const isDisposed = (): boolean => disposed;

  const hydrate = async (isReconnect: boolean, epoch: number): Promise<void> => {
    const appSettings = await runBestEffort(
      () => SettingsAPI.get(),
      "SettingsAPI.get",
      isDisposed,
    );
    if (!isCurrentEpoch(epoch)) return;

    await runBestEffort(() => settingsStore.load(), "settingsStore.load", isDisposed);
    if (!isCurrentEpoch(epoch)) return;

    const projectsReady = await hydrateProjects(
      appSettings,
      isReconnect,
      () => isCurrentEpoch(epoch),
      isDisposed,
    );
    if (!projectsReady) return;

    const tempRoomsTask = runBestEffort(
      () => tempRoomsStore.refresh(),
      "tempRoomsStore.refresh",
      isDisposed,
    );
    const colorsTask = Promise.allSettled(
      projectStore.projects.map((project) => refreshProjectColor(project.path)),
    );

    await Promise.allSettled([
      tempRoomsTask,
      hydrateSessionsAndContext(isReconnect, epoch),
      hydrateBridges(epoch),
      colorsTask,
    ]);
    if (!isCurrentEpoch(epoch)) return;
    setReady(true);
  };

  const applyConnectionState = (connection: TransportConnectionState): void => {
    if (disposed) return;
    if (connection.generation < observedConnection.generation) return;
    if (
      connection.generation === observedConnection.generation &&
      connection.state === observedConnection.state
    ) {
      return;
    }
    observedConnection = { ...connection };
    sessionsStore.observeConnection(connection);
    projectStore.invalidateTaskSnapshots();
    if (connection.state !== "connected") {
      hydrateEpoch += 1;
      return;
    }
    projectStore.refreshTaskSnapshots();
    const isReconnect = hasConnectedOnce;
    hasConnectedOnce = true;
    const epoch = ++hydrateEpoch;
    void hydrate(isReconnect, epoch);
  };

  const register = async (pending: Promise<UnlistenFn>): Promise<void> => {
    try {
      const unlisten = await pending;
      if (disposed) {
        unlisten();
        return;
      }
      unlisteners.push(unlisten);
    } catch (error) {
      if (!disposed) console.warn("[mobile-sync] listener registration failed:", error);
    }
  };

  const stopRoomStops = roomStopsStore.start();

  const start = async (): Promise<void> => {
    await Promise.all([
      register(
        onSessionCreated((created) => {
          if (disposed) return;
          sessionsStore.addSession(created);
          if (created.lastPrompt !== null) {
            livePromptsDuringList?.set(created.id, created.lastPrompt);
            setPromptEntry(created.id, created.lastPrompt);
          }
        }),
      ),
      register(
        onSessionDestroyed(({ id }) => {
          if (disposed) return;
          sessionsStore.removeSession(id);
          bridgesStore.removeBridge(id);
          liveBridgesDuringList?.push({ kind: "detach", sessionId: id });
          deletePromptEntry(id);
        }),
      ),
      register(
        onSessionRenamed(({ id, name }) => {
          if (!disposed) sessionsStore.renameSession(id, name);
        }),
      ),
      register(
        onSessionCommunicationChanged(({ sessionId, communication }) => {
          if (!disposed) sessionsStore.setCommunication(sessionId, communication);
        }),
      ),
      register(
        onSessionIdle(({ id, comanaged }) => {
          if (disposed) return;
          sessionsStore.markActivity(id);
          if (comanaged === true) {
            sessionsStore.setSessionComanaged(id, true);
            sessionsStore.setSessionWaiting(id, true);
          } else {
            sessionsStore.setSessionWaiting(id, true);
          }
        }),
      ),
      register(
        onSessionBusy(({ id }) => {
          if (!disposed) sessionsStore.setSessionWaiting(id, false);
        }),
      ),
      register(
        onSessionComanagedState(({ id, active }) => {
          if (!disposed) sessionsStore.setSessionComanaged(id, active === true);
        }),
      ),
      register(
        onSessionContext(({ sessionId, percent }) => {
          if (disposed) return;
          liveContextDuringHydrate?.add(sessionId);
          sessionsStore.setSessionContext(sessionId, percent);
        }),
      ),
      register(
        onLastPrompt(({ sessionId, text }) => {
          if (disposed) return;
          livePromptsDuringList?.set(sessionId, text);
          setPromptEntry(sessionId, text);
        }),
      ),
      register(
        onWorkgroupTaskUpdated((data) => {
          if (disposed) return;
          const wgPath = data.workgroupRoot;
          if (wgPath) {
            projectStore.updateWorkgroupTask(wgPath, taskFirstLine(data.task), data.taskTitle);
            void projectStore.refreshTaskSnapshot(wgPath);
          }
        }),
      ),
      register(
        onProjectArchiveChanged((data) => {
          if (disposed) return;
          void projectStore
            .applyArchiveChange(data)
            .then(() => {
              if (!disposed && !data.archived && data.reason !== "remove") {
                void refreshProjectColor(data.path);
              }
            })
            .catch((error) => {
              if (!disposed) console.warn("[mobile-sync] applyArchiveChange failed:", error);
            });
        }),
      ),
      register(
        onAcProjectRefreshRequested((data) => {
          if (disposed) return;
          void projectStore
            .reloadProjectIfLoaded(data.projectPath)
            .catch((error) => {
              if (!disposed) {
                console.warn("[mobile-sync] reloadProjectIfLoaded failed:", error);
              }
            });
        }),
      ),
      register(
        onProjectColorUpdated((path) => {
          if (!disposed) void refreshProjectColor(path);
        }),
      ),
      register(
        onTelegramBridgeAttached((info) => {
          if (disposed) return;
          liveBridgesDuringList?.push({ kind: "attach", info });
          upsertBridge(info);
        }),
      ),
      register(
        onTelegramBridgeDetached(({ sessionId }) => {
          if (disposed) return;
          liveBridgesDuringList?.push({ kind: "detach", sessionId });
          bridgesStore.removeBridge(sessionId);
        }),
      ),
    ]);

    if (disposed) return;
    await register(onTransportConnectionState(applyConnectionState));
    if (disposed) return;
    // Mirror SidebarApp initial connection hydration so already-connected WS
    // sockets, Desktop->Mobile switches, and FakeTransport trigger room_stops_list
    // and full snapshot hydration immediately.
    applyConnectionState(getTransportConnectionState());
  };

  void start();

  onCleanup(() => {
    disposed = true;
    hydrateEpoch += 1;
    livePromptsDuringList = null;
    liveContextDuringHydrate = null;
    liveBridgesDuringList = null;
    colorRequestIds.clear();
    projectStore.invalidateTaskSnapshots();
    stopRoomStops();
    for (const unlisten of unlisteners) unlisten();
    unlisteners.length = 0;
  });

  return { ready, projectColors, lastPrompts };
}
