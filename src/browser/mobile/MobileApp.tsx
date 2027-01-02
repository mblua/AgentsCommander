import { createMemo, createSignal, Show, type Component } from "solid-js";
import appIconUrl from "../../../src-tauri/icons/64x64.png";
import QuestionsApp from "../../questions/App";
import ToastHost from "../../shared/components/ToastHost";
import type { ProjectColor } from "../../shared/project-color";
import { useQuestionBoardCounts } from "../../shared/question-board-counts";
import { sessionRuntimeState } from "../../shared/session-activity";
import { settingsStore } from "../../shared/stores/settings";
import { toastStore } from "../../shared/stores/toasts";
import { TEMP_ROOMS_GROUPS_KEY } from "../../shared/temp-rooms";
import type { AcAgentReplica, AcWorkgroup } from "../../shared/types";
import { roomKey } from "../../sidebar/components/ReplicaBadges";
import UpdatesView from "../../sidebar/components/UpdatesView";
import { bridgesStore } from "../../sidebar/stores/bridges";
import { projectStore } from "../../sidebar/stores/project";
import { normalizeProjectPathForCompare } from "../../sidebar/stores/project-refresh";
import { roomStopsStore } from "../../sidebar/stores/room-stops";
import { sessionsStore } from "../../sidebar/stores/sessions";
import { tempRoomsStore } from "../../sidebar/stores/temp-rooms";
import MobileRoomsView, { type MobileRoomsProjectOption } from "./MobileRoomsView";
import MobileTerminalView, { type MobileTerminalTarget } from "./MobileTerminalView";
import { useMobileSync } from "./mobile-sync";
import {
  buildMobileRoomRows,
  DEFAULT_MOBILE_ROOMS_FILTER,
  filterMobileRoomRows,
  type MobileRoomRow,
  type MobileRoomsFilterState,
} from "./rooms-model";
import "../../shared/styles/toast.css";
import "./styles/mobile-shell.css";

export type MobileTab = "questions" | "rooms" | "updates";

export interface MobileAppProps {
  light: boolean;
  onToggleTheme: () => void;
  onSwitchToDesktop: () => void;
}

interface FocusedQuestionRoom {
  project: string;
  room: string;
  nonce: number;
}

function orchestratorOf(room: AcWorkgroup): AcAgentReplica | null {
  if (room.agents.length === 0) return null;
  if (room.agents.length === 1) return room.agents[0] ?? null;
  return room.agents.find((agent) => agent.isCoordinator) ?? room.agents[0] ?? null;
}

function resolveProjectColor(
  projectPath: string,
  colors: ReadonlyMap<string, ProjectColor | null>,
): ProjectColor | null {
  if (colors.has(projectPath)) return colors.get(projectPath) ?? null;
  const target = normalizeProjectPathForCompare(projectPath);
  for (const [key, color] of colors) {
    if (normalizeProjectPathForCompare(key) === target) return color ?? null;
  }
  return null;
}

interface LoadedQuestionRoom {
  projectPath: string;
  projectName: string;
  room: AcWorkgroup;
}

interface QuestionRoomCandidateProject {
  readonly path: string;
  readonly folderName: string;
  readonly workgroups: readonly AcWorkgroup[];
}

function findLoadedRoom(
  candidates: readonly QuestionRoomCandidateProject[],
  matches: (room: AcWorkgroup, projectName: string) => boolean,
): LoadedQuestionRoom | null {
  for (const project of candidates) {
    const room = project.workgroups.find((item) => matches(item, project.folderName));
    if (room) {
      return {
        projectPath: project.path,
        projectName: project.folderName,
        room,
      };
    }
  }
  return null;
}

function hasOrchestratorRoomKey(room: AcWorkgroup, targetRoomKey: string): boolean {
  const orchestrator = orchestratorOf(room);
  return orchestrator !== null && roomKey(orchestrator.path) === targetRoomKey;
}

function findLoadedRoomForQuestion(target: {
  project: string;
  room: string;
  roomKey?: string;
}): LoadedQuestionRoom | null {
  const candidates = [...projectStore.projects, ...tempRoomsStore.railProjects()];
  if (target.roomKey) {
    const targetKey = target.roomKey;
    const byKey = findLoadedRoom(
      candidates,
      (room) => hasOrchestratorRoomKey(room, targetKey),
    );
    if (byKey) return byKey;
  }
  return findLoadedRoom(
    candidates,
    (room, projectName) => projectName === target.project && room.name === target.room,
  );
}

const MobileApp: Component<MobileAppProps> = (props) => {
  const sync = useMobileSync();
  const questionCounts = useQuestionBoardCounts();

  const themeLabel = () => `Switch to ${props.light ? "dark" : "light"} theme`;

  const [activeTab, setActiveTab] = createSignal<MobileTab>("rooms");
  const [roomsFilter, setRoomsFilter] = createSignal<MobileRoomsFilterState>({
    ...DEFAULT_MOBILE_ROOMS_FILTER,
  });
  const [terminalTarget, setTerminalTarget] = createSignal<MobileTerminalTarget | null>(null);
  const [focusedQb, setFocusedQb] = createSignal<FocusedQuestionRoom | null>(null);
  let focusNonce = 0;

  const runningCount = createMemo(
    () =>
      sessionsStore.sessions.filter(
        (item) => sessionRuntimeState(item.status) !== "exited",
      ).length,
  );

  const allRoomRows = createMemo(() =>
    buildMobileRoomRows({
      projects: projectStore.projects,
      tempRooms: tempRoomsStore.rooms(),
      sessions: sessionsStore.sessions,
      bridges: bridgesStore.bridges,
      agents: settingsStore.current?.agents,
      projectColors: sync.projectColors(),
      lastPrompts: sync.lastPrompts(),
      contextPercentBySessionId: sessionsStore.contextPercentBySessionId,
      comanagedBySessionId: sessionsStore.comanagedBySessionId,
      roomStops: roomStopsStore.records(),
      questionsByRoomKey: questionCounts().rooms,
      taskSnapshot: (roomPath) => projectStore.taskSnapshot(roomPath),
    }),
  );

  const filteredRows = createMemo(() =>
    filterMobileRoomRows(allRoomRows(), roomsFilter()),
  );

  const projectOptions = createMemo<MobileRoomsProjectOption[]>(() => {
    const colors = sync.projectColors();
    return projectStore.projects.map((project) => ({
      key: project.path,
      name: project.folderName,
      color: resolveProjectColor(project.path, colors),
    }));
  });

  const questionsBadge = createMemo(() => questionCounts().openCount);
  const roomsBadge = createMemo(() => filteredRows().length);
  const updatesBadge = createMemo(
    () => roomStopsStore.visible().filter((stop) => !stop.entry.opened).length,
  );

  const jumpToFocusedQb = (view: { project: string; room: string }): void => {
    focusNonce += 1;
    setFocusedQb({ project: view.project, room: view.room, nonce: focusNonce });
    setTerminalTarget(null);
    setActiveTab("questions");
  };

  const findTempRoomByPath = (path: string | null) => {
    if (!path) return null;
    const normalized = normalizeProjectPathForCompare(path);
    return (
      tempRoomsStore.rooms().find(
        (item) => normalizeProjectPathForCompare(item.path) === normalized,
      ) ?? null
    );
  };

  const openTerminalFromRoom = (row: MobileRoomRow): void => {
    const tempRoom = row.isTempRoom ? findTempRoomByPath(row.roomPath) : null;
    setTerminalTarget({
      title: row.title,
      roomName: row.roomName,
      isRootAgent: row.isRootAgent,
      isTempRoom: row.isTempRoom,
      projectPath: row.isTempRoom ? TEMP_ROOMS_GROUPS_KEY : row.projectKey,
      projectName: row.projectName,
      projectColor: row.projectColor,
      room: row.room,
      tempRoom,
      initialSessionId: row.sessionId,
      initialReplicaPath: row.orchestratorPath,
    });
  };

  const openTerminalFromUpdate = (update: {
    projectPath: string;
    projectName: string;
    room: AcWorkgroup;
  }): void => {
    const isTempRoom = update.projectPath === TEMP_ROOMS_GROUPS_KEY;
    const tempRoom = isTempRoom ? findTempRoomByPath(update.room.path) : null;
    const snapshot = projectStore.taskSnapshot(update.room.path);
    const title =
      snapshot?.taskTitle?.trim() ||
      update.room.taskTitle?.trim() ||
      update.room.name;
    const orchestrator = orchestratorOf(update.room);
    setTerminalTarget({
      title,
      roomName: update.room.name,
      isRootAgent: false,
      isTempRoom,
      projectPath: update.projectPath,
      projectName: isTempRoom ? "Temp Rooms" : update.projectName,
      projectColor: isTempRoom
        ? null
        : resolveProjectColor(update.projectPath, sync.projectColors()),
      room: update.room,
      tempRoom,
      initialReplicaPath: orchestrator?.path ?? null,
    });
  };

  const openTerminalFromQuestion = (target: {
    project: string;
    room: string;
    roomKey?: string;
  }): void => {
    const matched = findLoadedRoomForQuestion(target);
    if (!matched) {
      toastStore.info(`Room "${target.room}" in "${target.project}" is not loaded.`);
      return;
    }
    openTerminalFromUpdate(matched);
  };

  return (
    <div class="mob-shell" data-ac-testid="mobile.shell">
      <div class="mob-main" hidden={terminalTarget() !== null} data-ac-testid="mobile.main">
        <header class="mob-header">
          <div class="mob-brand">
            <img
              src={appIconUrl}
              class="mob-brand-icon"
              alt=""
              draggable={false}
            />
            <span class="mob-brand-title">AgentsCommander</span>
          </div>
          <span class="mob-running-pill" data-ac-testid="mobile.runningPill">
            {`${runningCount()} running`}
          </span>
          <button
            type="button"
            class="mob-view-toggle"
            title={themeLabel()}
            aria-label={themeLabel()}
            data-ac-testid="mobile.themeToggle"
            onClick={() => props.onToggleTheme()}
          >
            {props.light ? "\uD83C\uDF19" : "\u2600\uFE0F"}
          </button>
          <button
            type="button"
            class="mob-view-toggle"
            data-ac-testid="mobile.viewToggle"
            onClick={() => props.onSwitchToDesktop()}
          >
            Desktop
          </button>
        </header>

        <div class="mob-tabs" role="tablist" aria-label="Mobile sections">
          <button
            type="button"
            role="tab"
            id="mob-tab-questions"
            class="mob-tab"
            aria-selected={activeTab() === "questions"}
            aria-controls="mob-panel-questions"
            data-ac-testid="mobile.tab.questions"
            onClick={() => setActiveTab("questions")}
          >
            <span>Question Board</span>
            <span
              class="mob-tab-badge"
              classList={{ "mob-tab-badge-zero": questionsBadge() === 0 }}
              data-ac-testid="mobile.tab.questions.badge"
            >
              {questionsBadge()}
            </span>
          </button>

          <button
            type="button"
            role="tab"
            id="mob-tab-rooms"
            class="mob-tab"
            aria-selected={activeTab() === "rooms"}
            aria-controls="mob-panel-rooms"
            data-ac-testid="mobile.tab.rooms"
            onClick={() => setActiveTab("rooms")}
          >
            <span>Rooms</span>
            <span
              class="mob-tab-badge"
              classList={{ "mob-tab-badge-zero": roomsBadge() === 0 }}
              data-ac-testid="mobile.tab.rooms.badge"
            >
              {roomsBadge()}
            </span>
          </button>

          <button
            type="button"
            role="tab"
            id="mob-tab-updates"
            class="mob-tab"
            aria-selected={activeTab() === "updates"}
            aria-controls="mob-panel-updates"
            data-ac-testid="mobile.tab.updates"
            onClick={() => setActiveTab("updates")}
          >
            <span>Updates</span>
            <span
              class="mob-tab-badge"
              classList={{ "mob-tab-badge-zero": updatesBadge() === 0 }}
              data-ac-testid="mobile.tab.updates.badge"
            >
              {updatesBadge()}
            </span>
          </button>
        </div>

        <div class="mob-panels">
          <div
            id="mob-panel-questions"
            class="mob-panel"
            role="tabpanel"
            aria-labelledby="mob-tab-questions"
            hidden={activeTab() !== "questions"}
            data-ac-testid="mobile.panel.questions"
          >
            <QuestionsApp
              embedded
              focusedRoom={focusedQb()}
              onOpenRoomTerminal={openTerminalFromQuestion}
            />
          </div>

          <div
            id="mob-panel-rooms"
            class="mob-panel"
            role="tabpanel"
            aria-labelledby="mob-tab-rooms"
            hidden={activeTab() !== "rooms"}
            data-ac-testid="mobile.panel.rooms"
          >
            <MobileRoomsView
              rows={allRoomRows()}
              filter={roomsFilter()}
              onFilterChange={setRoomsFilter}
              projects={projectOptions()}
              hasTempRooms={tempRoomsStore.rooms().length > 0}
              ready={sync.ready()}
              onOpenRoom={openTerminalFromRoom}
            />
          </div>

          <div
            id="mob-panel-updates"
            class="mob-panel"
            role="tabpanel"
            aria-labelledby="mob-tab-updates"
            hidden={activeTab() !== "updates"}
            data-ac-testid="mobile.panel.updates"
          >
            <UpdatesView
              ready={sync.ready()}
              active={activeTab() === "updates"}
              showHeaderBar
              embedded
              onOpenRoom={openTerminalFromUpdate}
              onOpenBoard={jumpToFocusedQb}
            />
          </div>
        </div>
      </div>

      <Show when={terminalTarget()}>
        {(target) => (
          <MobileTerminalView
            target={target()}
            onBack={() => setTerminalTarget(null)}
            onOpenQuestions={jumpToFocusedQb}
          />
        )}
      </Show>

      <ToastHost />
    </div>
  );
};

export default MobileApp;
