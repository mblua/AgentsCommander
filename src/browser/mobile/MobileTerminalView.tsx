import {
  batch,
  createEffect,
  createMemo,
  createSignal,
  For,
  on,
  onCleanup,
  Show,
  untrack,
  type Component,
} from "solid-js";
import { PtyAPI, SessionAPI } from "../../shared/ipc";
import { sessionProfileBadge } from "../../shared/profile-utils";
import { projectColorStyle, type ProjectColor } from "../../shared/project-color";
import { useQuestionBoardCounts } from "../../shared/question-board-counts";
import { sessionRuntimeState } from "../../shared/session-activity";
import { settingsStore } from "../../shared/stores/settings";
import type { TempRoomInfo } from "../../shared/temp-rooms";
import type { AcAgentReplica, AcWorkgroup, Session } from "../../shared/types";
import { roomKey } from "../../sidebar/components/ReplicaBadges";
import { replicaSessionName } from "../../sidebar/components/room-session-source";
import { normalizeProjectPathForCompare } from "../../sidebar/stores/project-refresh";
import { sessionsStore } from "../../sidebar/stores/sessions";
import MobileTerminalCanvas from "./MobileTerminalCanvas";
import { roomShortTag } from "./rooms-model";
import { wakeMobileTarget } from "./wake-room";
import "./styles/mobile-terminal.css";

export interface MobileTerminalTarget {
  title: string;
  roomName: string;
  isRootAgent: boolean;
  isTempRoom: boolean;
  projectPath: string | null;
  projectName: string | null;
  projectColor?: ProjectColor | null;
  room: AcWorkgroup | null;
  tempRoom: TempRoomInfo | null;
  initialSessionId?: string | null;
  initialReplicaPath?: string | null;
}

export interface MobileTerminalViewProps {
  target: MobileTerminalTarget;
  onBack: () => void;
  onOpenQuestions: (view: { project: string; room: string }) => void;
}

const ROOT_KEY = "__root__";
const TEMP_KEY = "__temp__";
const encoder = new TextEncoder();

const QUICK_KEYS = [
  { id: "esc", label: "Esc", bytes: new Uint8Array([0x1b]) },
  { id: "ctrl-c", label: "Ctrl+C", bytes: new Uint8Array([0x03]) },
  { id: "shift-tab", label: "Shift+Tab", bytes: new Uint8Array([0x1b, 0x5b, 0x5a]) },
  { id: "up", label: "↑", bytes: new Uint8Array([0x1b, 0x5b, 0x41]) },
  { id: "down", label: "↓", bytes: new Uint8Array([0x1b, 0x5b, 0x42]) },
] as const;

function normalizePath(path: string | null | undefined): string | null {
  const trimmed = path?.trim();
  return trimmed ? normalizeProjectPathForCompare(trimmed) : null;
}

function pickPreferredSession(matches: readonly Session[]): Session | null {
  if (matches.length === 0) return null;
  const live = matches.find((item) => sessionRuntimeState(item.status) !== "exited");
  return live ?? matches[0] ?? null;
}

function orchestratorOf(room: AcWorkgroup | null): AcAgentReplica | null {
  if (!room || room.agents.length === 0) return null;
  if (room.agents.length === 1) return room.agents[0] ?? null;
  return room.agents.find((agent) => agent.isCoordinator) ?? room.agents[0] ?? null;
}

function cleanAgentName(name: string): string {
  const normalized = name.replaceAll("\\", "/");
  const leaf = normalized.slice(normalized.lastIndexOf("/") + 1);
  return leaf.replace(/^__?agent_/, "");
}

function findReplicaSessions(
  room: AcWorkgroup,
  replica: AcAgentReplica,
  sessions: readonly Session[],
): Session[] {
  const expectedName = replicaSessionName(room, replica);
  const expectedPath = normalizePath(replica.path);
  if (!expectedPath) return [];
  return sessions.filter(
    (item) =>
      item.name === expectedName && normalizePath(item.workingDirectory) === expectedPath,
  );
}

function findTempRoomSessions(
  target: MobileTerminalTarget,
  sessions: readonly Session[],
): Session[] {
  const expectedName = target.tempRoom?.name ?? target.room?.name ?? target.roomName;
  const expectedPath = normalizePath(target.tempRoom?.path ?? target.room?.path);
  if (!expectedPath) return [];
  return sessions.filter(
    (item) =>
      item.name === expectedName && normalizePath(item.workingDirectory) === expectedPath,
  );
}

function resolveInitialReplicaKey(
  target: MobileTerminalTarget,
  sessions: readonly Session[],
): string {
  if (target.isRootAgent) return ROOT_KEY;
  if (target.isTempRoom) return TEMP_KEY;
  const agents = target.room?.agents ?? [];
  const requestedPath = normalizePath(target.initialReplicaPath);
  if (requestedPath) {
    const match = agents.find((agent) => normalizePath(agent.path) === requestedPath);
    return match ? match.path : target.initialReplicaPath ?? "";
  }
  if (target.initialSessionId && target.room) {
    const initialSession = sessions.find((item) => item.id === target.initialSessionId);
    const sessionPath = normalizePath(initialSession?.workingDirectory);
    if (sessionPath) {
      const match = agents.find((agent) => normalizePath(agent.path) === sessionPath);
      if (match) return match.path;
    }
  }
  return orchestratorOf(target.room)?.path ?? "";
}

function errorMessageOf(error: unknown): string {
  if (error instanceof Error) return error.message;
  if (typeof error === "string") return error;
  return String(error);
}

interface AgentPillItem {
  key: string;
  name: string;
  replica: AcAgentReplica;
}

const MobileTerminalView: Component<MobileTerminalViewProps> = (props) => {
  const questionCounts = useQuestionBoardCounts();
  const [selectedReplicaKey, setSelectedReplicaKey] = createSignal<string>(
    resolveInitialReplicaKey(props.target, sessionsStore.sessions),
  );
  const [waking, setWaking] = createSignal(false);
  const [wakeError, setWakeError] = createSignal<string | null>(null);
  const [draft, setDraft] = createSignal("");

  let disposed = false;
  onCleanup(() => {
    disposed = true;
  });

  createEffect(
    on(
      () => props.target,
      (target) => {
        setSelectedReplicaKey(
          resolveInitialReplicaKey(target, untrack(() => sessionsStore.sessions)),
        );
        setWakeError(null);
        setDraft("");
      },
      { defer: true },
    ),
  );

  const selectedReplica = createMemo<AcAgentReplica | null>(() => {
    if (props.target.isRootAgent || props.target.isTempRoom) return null;
    const room = props.target.room;
    if (!room) return null;
    const selectedNorm = normalizePath(selectedReplicaKey());
    if (selectedNorm) {
      const matched = room.agents.find((agent) => normalizePath(agent.path) === selectedNorm);
      if (matched) return matched;
    }
    return orchestratorOf(room);
  });

  const selectedSession = createMemo<Session | null>(() => {
    const key = selectedReplicaKey();
    const sessions = sessionsStore.sessions;
    if (key === ROOT_KEY || props.target.isRootAgent) {
      return pickPreferredSession(sessions.filter((item) => item.isRootAgent));
    }
    if (key === TEMP_KEY || props.target.isTempRoom) {
      return pickPreferredSession(findTempRoomSessions(props.target, sessions));
    }
    const room = props.target.room;
    const replica = selectedReplica();
    if (room && replica) {
      return pickPreferredSession(findReplicaSessions(room, replica, sessions));
    }
    if (props.target.initialSessionId) {
      return sessions.find((item) => item.id === props.target.initialSessionId) ?? null;
    }
    return null;
  });

  const liveSessionId = createMemo<string | null>(() => {
    const current = selectedSession();
    return current && sessionRuntimeState(current.status) !== "exited" ? current.id : null;
  });

  const roomAgentPills = createMemo<AgentPillItem[]>(() => {
    if (props.target.isRootAgent || props.target.isTempRoom) return [];
    const room = props.target.room;
    if (!room || room.agents.length === 0) return [];
    const orchestrator = orchestratorOf(room);
    const currentNorm = normalizePath(selectedReplicaKey());
    const pills: AgentPillItem[] = [];
    const seen = new Set<string>();

    const pushReplica = (replica: AcAgentReplica): void => {
      const norm = normalizePath(replica.path) ?? replica.path;
      if (seen.has(norm)) return;
      seen.add(norm);
      pills.push({
        key: replica.path,
        name: cleanAgentName(replica.name),
        replica,
      });
    };

    if (orchestrator) {
      pushReplica(orchestrator);
    }
    for (const replica of room.agents) {
      if (orchestrator && replica.path === orchestrator.path) continue;
      const matched = pickPreferredSession(
        findReplicaSessions(room, replica, sessionsStore.sessions),
      );
      const isLive = matched !== null && sessionRuntimeState(matched.status) !== "exited";
      const isSelected = currentNorm !== null && normalizePath(replica.path) === currentNorm;
      if (isLive || isSelected) {
        pushReplica(replica);
      }
    }
    return pills;
  });

  const contextLabel = createMemo<string>(() => {
    const sid = liveSessionId();
    if (!sid) return "CTX --%";
    const raw = sessionsStore.contextPercentBySessionId[sid];
    return typeof raw === "number" && Number.isFinite(raw)
      ? `CTX ${Math.round(raw)}%`
      : "CTX --%";
  });

  const agentBadgeLabel = createMemo<string | null>(() => {
    const current = selectedSession();
    const replica = selectedReplica();
    const direct = current?.agentLabel?.trim();
    const agentId =
      current?.agentId ?? replica?.currentCodingAgentId ?? replica?.preferredAgentId ?? null;
    const configured = agentId
      ? settingsStore.current?.agents?.find((agent) => agent.id === agentId)?.label ?? null
      : null;
    const label = direct || configured;
    const profile = current
      ? sessionProfileBadge(current)
      : replica?.currentProfile?.trim() || null;
    if (label && profile) return `${label} · ${profile}`;
    if (label) return label;
    if (profile) return `Profile ${profile}`;
    return null;
  });

  const pendingQuestions = createMemo<number>(() => {
    if (props.target.isRootAgent) return 0;
    const room = props.target.room;
    const orchestrator = orchestratorOf(room);
    const roomsMap = questionCounts().rooms;
    const qKey = orchestrator ? roomKey(orchestrator.path) : undefined;
    const fallbackKey = room ? normalizePath(room.path) : null;
    const summary =
      (qKey ? roomsMap.get(qKey) : undefined) ??
      (fallbackKey ? roomsMap.get(fallbackKey) : undefined);
    return summary && summary.count > 0 ? summary.count : 0;
  });

  const handleSelectAgent = (replicaPath: string): void => {
    setSelectedReplicaKey(replicaPath);
    setWakeError(null);
  };

  const handleWake = async (): Promise<void> => {
    if (waking()) return;
    const existingSessionId = selectedSession()?.id ?? null;
    const replica = selectedReplica();
    setWaking(true);
    setWakeError(null);
    try {
      const session = await wakeMobileTarget({
        isRootAgent: props.target.isRootAgent,
        isTempRoom: props.target.isTempRoom,
        existingSessionId,
        room: props.target.room,
        replica,
        tempRoom: props.target.tempRoom,
      });
      if (existingSessionId && session.id !== existingSessionId) {
        batch(() => {
          sessionsStore.removeSession(existingSessionId);
          sessionsStore.addSession(session);
        });
      } else {
        sessionsStore.addSession(session);
      }
    } catch (error) {
      if (!disposed) {
        setWakeError(errorMessageOf(error));
      }
    } finally {
      if (!disposed) {
        setWaking(false);
      }
    }
  };

  const handleQuickKey = (bytes: Uint8Array): void => {
    const sid = liveSessionId();
    if (!sid) return;
    void PtyAPI.write(sid, bytes).catch((error) => {
      console.warn("[mobile-terminal] quick key write failed:", error);
    });
  };

  const handleOpenQuestions = (): void => {
    props.onOpenQuestions({
      project: props.target.projectName ?? "",
      room: props.target.roomName,
    });
  };

  const handleComposerSubmit = (event: Event): void => {
    event.preventDefault();
    const sid = liveSessionId();
    const text = draft().trim();
    if (!sid || !text) return;
    setDraft("");
    void PtyAPI.write(sid, encoder.encode(`${text}\r`)).catch((error) => {
      console.warn("[mobile-terminal] composer write failed:", error);
    });
    void SessionAPI.setLastPrompt(sid, text).catch((error) => {
      console.warn("[mobile-terminal] setLastPrompt failed:", error);
    });
  };

  const isPillActive = (replicaPath: string): boolean => {
    const selectedNorm = normalizePath(selectedReplicaKey());
    if (selectedNorm) {
      return normalizePath(replicaPath) === selectedNorm;
    }
    const activeReplica = selectedReplica();
    return (
      activeReplica !== null &&
      normalizePath(activeReplica.path) === normalizePath(replicaPath)
    );
  };

  return (
    <section
      class="mt-screen"
      aria-label="Mobile Terminal"
      data-ac-testid="mobile.terminal.root"
    >
      <header class="mt-header">
        <button
          type="button"
          class="mt-back"
          data-ac-testid="mobile.terminal.back"
          aria-label="Back"
          onClick={() => props.onBack()}
        >
          ←
        </button>

        <div class="mt-header-info">
          <div class="mt-header-title" data-ac-testid="mobile.terminal.title">
            {props.target.title}
          </div>
          <div class="mt-header-meta">
            <Show when={!props.target.isRootAgent && props.target.projectName}>
              {(projectName) => (
                <span
                  class="mt-chip-project"
                  style={projectColorStyle(props.target.projectColor)}
                  data-ac-testid="mobile.terminal.projectChip"
                >
                  {projectName()}
                </span>
              )}
            </Show>
            <Show when={!props.target.isRootAgent}>
              <span class="mt-chip-room" data-ac-testid="mobile.terminal.roomChip">
                {roomShortTag(props.target.roomName)}
              </span>
            </Show>
            <span class="mt-ctx" data-ac-testid="mobile.terminal.ctx">
              {contextLabel()}
            </span>
            <Show when={agentBadgeLabel()}>
              {(label) => (
                <span class="mt-agent-badge" data-ac-testid="mobile.terminal.agentBadge">
                  {label()}
                </span>
              )}
            </Show>
          </div>
        </div>
      </header>

      <Show when={roomAgentPills().length > 0}>
        <div
          class="mt-pills"
          role="group"
          aria-label="Room agents"
          data-ac-testid="mobile.terminal.agents"
        >
          <For each={roomAgentPills()}>
            {(pill) => (
              <button
                type="button"
                class="mt-pill"
                classList={{ "mt-pill-active": isPillActive(pill.key) }}
                aria-pressed={isPillActive(pill.key)}
                data-ac-testid={`mobile.terminal.agent.${pill.name}`}
                onClick={() => handleSelectAgent(pill.key)}
              >
                {pill.name}
              </button>
            )}
          </For>
        </div>
      </Show>

      <div class="mt-body">
        <Show
          when={liveSessionId()}
          fallback={
            <div class="mt-offline" data-ac-testid="mobile.terminal.offline">
              <div class="mt-offline-title">
                {selectedSession() ? "Session exited" : "Session is offline"}
              </div>
              <p class="mt-offline-sub">
                Wake this session to attach a live terminal without changing desktop focus.
              </p>
              <button
                type="button"
                class="mt-wake-btn"
                data-ac-testid="mobile.terminal.wake"
                disabled={waking()}
                onClick={() => void handleWake()}
              >
                {waking() ? "Waking..." : "Wake"}
              </button>
              <Show when={wakeError()}>
                {(message) => (
                  <div
                    class="mt-wake-error"
                    role="alert"
                    data-ac-testid="mobile.terminal.wakeError"
                  >
                    {message()}
                  </div>
                )}
              </Show>
            </div>
          }
        >
          {(sessionId) => <MobileTerminalCanvas sessionId={sessionId()} />}
        </Show>
      </div>

      <Show when={liveSessionId() !== null || pendingQuestions() > 0}>
        <div class="mt-quickbar" data-ac-testid="mobile.terminal.quickbar">
          <Show when={liveSessionId() !== null}>
            <For each={QUICK_KEYS}>
              {(item) => (
                <button
                  type="button"
                  class="mt-key-btn"
                  data-ac-testid={`mobile.terminal.key.${item.id}`}
                  onClick={() => handleQuickKey(item.bytes)}
                >
                  {item.label}
                </button>
              )}
            </For>
          </Show>
          <Show when={pendingQuestions() > 0}>
            <button
              type="button"
              class="mt-qb-btn"
              data-ac-testid="mobile.terminal.qb"
              onClick={handleOpenQuestions}
            >
              {`QB (${pendingQuestions()})`}
            </button>
          </Show>
        </div>
      </Show>

      <Show when={liveSessionId() !== null}>
        <form class="mt-composer" onSubmit={handleComposerSubmit}>
          <input
            type="text"
            class="mt-composer-input"
            placeholder="Send message to terminal..."
            aria-label="Send message to terminal"
            value={draft()}
            data-ac-testid="mobile.terminal.composer"
            onInput={(event) => setDraft(event.currentTarget.value)}
          />
          <button
            type="submit"
            class="mt-send-btn"
            data-ac-testid="mobile.terminal.send"
            disabled={draft().trim().length === 0}
          >
            Send
          </button>
        </form>
      </Show>
    </section>
  );
};

export default MobileTerminalView;
