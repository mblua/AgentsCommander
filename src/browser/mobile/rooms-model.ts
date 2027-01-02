import type { ProjectColor } from "../../shared/project-color";
import { sessionProfileBadge } from "../../shared/profile-utils";
import type { QuestionBoardStatus } from "../../shared/question-board";
import type { RoomStopEntry, RoomStopRecord } from "../../shared/room-stops";
import {
  isWorkingActivity,
  sessionActivity,
  sessionRuntimeState,
} from "../../shared/session-activity";
import { TEMP_ROOMS_GROUPS_KEY, type TempRoomInfo } from "../../shared/temp-rooms";
import type {
  AcAgentReplica,
  AcWorkgroup,
  AgentConfig,
  BridgeInfo,
  Session,
  TaskSnapshot,
} from "../../shared/types";
import type { ProjectState } from "../../sidebar/stores/project-merge";
import { normalizeProjectPathForCompare } from "../../sidebar/stores/project-refresh";
import {
  effectiveAutoClosedAt,
  effectiveLastUserMessageAt,
  effectiveManuallyClosedAt,
} from "../../sidebar/stores/replica-volatile";

export type MobileRoomStatus = "running" | "needs-you" | "waiting" | "exited";

export interface MobileRoomRow {
  key: string;
  isRootAgent: boolean;
  isTempRoom: boolean;
  title: string;
  roomName: string;
  roomTag: string;
  roomPath: string | null;
  orchestratorPath: string | null;
  orchestratorName: string | null;
  projectKey: string | null;
  projectName: string | null;
  projectColor: ProjectColor | null;
  status: MobileRoomStatus;
  session: Session | null;
  sessionId: string | null;
  activityAtMs: number | null;
  contextPercent: number | null;
  pendingQuestions: number;
  hasBlockingQuestion: boolean;
  hasBlockedMenu: boolean;
  hasRaisedHand: boolean;
  preview: string;
  activeWorkers: string[];
  agentLabel: string | null;
  profileBadge: string | null;
  telegramBotLabel: string | null;
  telegramBotColor: string | null;
  room: AcWorkgroup | null;
  orchestratorReplica: AcAgentReplica | null;
}

export interface MobileRoomsFilterState {
  hideExited: boolean;
  statuses: MobileRoomStatus[];
  projectKey: string;
  query: string;
}

export const DEFAULT_MOBILE_ROOMS_FILTER: MobileRoomsFilterState = {
  hideExited: true,
  statuses: [],
  projectKey: "",
  query: "",
};

export const ROOT_AGENT_ROW_KEY = "__root__";
export const EXITED_PREVIEW_TEXT = "Session exited — tap to wake";
const READY_PREVIEW_TEXT = "Ready";
const BLOCKED_MENU_FALLBACK_TEXT = "Interactive menu requires user input";

export type MobileRoomQuestionSummary = QuestionBoardStatus["rooms"][number];

export interface BuildMobileRoomRowsInput {
  projects: readonly ProjectState[];
  tempRooms?: readonly TempRoomInfo[];
  sessions: readonly Session[];
  bridges?: readonly BridgeInfo[];
  agents?: readonly AgentConfig[];
  projectColors?: ReadonlyMap<string, ProjectColor | null>;
  lastPrompts?: ReadonlyMap<string, string | null>;
  contextPercentBySessionId?: Readonly<Record<string, number | null | undefined>>;
  comanagedBySessionId?: Readonly<Record<string, boolean | undefined>>;
  roomStops?: readonly (Pick<RoomStopRecord, "path"> & { entry: RoomStopEntry | null })[];
  questionsByRoomKey?: ReadonlyMap<string, MobileRoomQuestionSummary>;
  taskSnapshot?: (roomPath: string) => TaskSnapshot | undefined;
}

const STATUS_PRIORITY: Record<MobileRoomStatus, number> = {
  "needs-you": 0,
  running: 1,
  waiting: 2,
  exited: 3,
};

const MINUTE_MS = 60_000;
const HOUR_MS = 3_600_000;
const DAY_MS = 86_400_000;

function normalizePathOrNull(path: string | null | undefined): string | null {
  const trimmed = path?.trim();
  return trimmed ? normalizeProjectPathForCompare(trimmed) : null;
}

function isLiveSession(session: Session | null | undefined): session is Session {
  return (
    session !== null &&
    session !== undefined &&
    sessionRuntimeState(session.status) !== "exited"
  );
}

function pickPreferredSession(matches: readonly Session[]): Session | undefined {
  if (matches.length === 0) return undefined;
  const live = matches.find((item) => sessionRuntimeState(item.status) !== "exited");
  return live ?? matches[0];
}

function replicaSessionName(room: AcWorkgroup, replica: AcAgentReplica): string {
  return replica.sessionName ?? `${room.name}/${replica.name}`;
}

function matchReplicaSession(
  room: AcWorkgroup,
  replica: AcAgentReplica,
  sessions: readonly Session[],
): Session | undefined {
  const expectedName = replicaSessionName(room, replica);
  const expectedPath = normalizePathOrNull(replica.path);
  if (!expectedPath) return undefined;
  const matches = sessions.filter(
    (item) =>
      item.name === expectedName && normalizePathOrNull(item.workingDirectory) === expectedPath,
  );
  return pickPreferredSession(matches);
}

function orchestratorOf(room: AcWorkgroup): AcAgentReplica | undefined {
  if (room.agents.length === 1) return room.agents[0];
  return room.agents.find((agent) => agent.isCoordinator) ?? room.agents[0];
}

function cleanAgentName(name: string): string {
  const normalized = name.replaceAll("\\", "/");
  const leaf = normalized.slice(normalized.lastIndexOf("/") + 1);
  return leaf.replace(/^__?agent_/, "");
}

function firstNonEmptyLine(text: string | null | undefined): string | null {
  if (!text) return null;
  for (const raw of text.split(/\r?\n/)) {
    const trimmed = raw.trim();
    if (trimmed.length > 0) return trimmed;
  }
  return null;
}

function parsePositiveEpochMs(value: number | string | null | undefined): number | null {
  if (typeof value === "number") {
    return Number.isFinite(value) && value > 0 ? value : null;
  }
  if (typeof value === "string") {
    const trimmed = value.trim();
    if (!trimmed) return null;
    const parsed = Date.parse(trimmed);
    return Number.isFinite(parsed) && parsed > 0 ? parsed : null;
  }
  return null;
}

function maxEpochMs(values: readonly (number | string | null | undefined)[]): number | null {
  let max: number | null = null;
  for (const value of values) {
    const parsed = parsePositiveEpochMs(value);
    if (parsed !== null && (max === null || parsed > max)) {
      max = parsed;
    }
  }
  return max;
}

/** Pure mirror of `question_board/store.rs` `room_key` (FNV-1a 128-bit) without IPC imports. */
function roomKeyForReplicaPath(root: string): string | undefined {
  const drive = /^[a-zA-Z]:[\\/]/;
  const windows = drive.test(root) || root.startsWith("//") || root.startsWith("\\\\");
  let path = root;
  let prefix = "/";
  if (windows) {
    path = root.replaceAll("\\", "/").replace(/[A-Z]/g, (c) => c.toLowerCase());
    if (path.startsWith("//?/unc/")) {
      path = "//" + path.slice(8);
    } else if (path.startsWith("//?/")) {
      path = path.slice(4);
      if (!drive.test(path)) return undefined;
    }
    prefix = path.startsWith("//") ? "//" : "";
  } else if (!path.startsWith("/")) {
    return undefined;
  }
  const parts = path.split("/").filter(Boolean);
  if (parts.length < (windows ? 5 : 4)) return undefined;
  const agent = parts.pop();
  if (!agent?.startsWith("__agent_") || agent === "__agent_") return undefined;

  let hash = 0x6c62272e07bb014262b821756295c58dn;
  for (const byte of new TextEncoder().encode(prefix + parts.join("/"))) {
    hash = BigInt.asUintN(128, (hash ^ BigInt(byte)) * 0x1000000000000000000013bn);
  }
  return hash.toString(16).padStart(32, "0");
}

function resolveProjectColor(
  projectPath: string,
  colors: ReadonlyMap<string, ProjectColor | null> | undefined,
): ProjectColor | null {
  if (!colors || colors.size === 0) return null;
  if (colors.has(projectPath)) return colors.get(projectPath) ?? null;
  const target = normalizeProjectPathForCompare(projectPath);
  for (const [key, color] of colors) {
    if (normalizeProjectPathForCompare(key) === target) return color ?? null;
  }
  return null;
}

function resolveAgentLabel(
  session: Session | null,
  replica: AcAgentReplica | null,
  agents: readonly AgentConfig[] | undefined,
): string | null {
  const direct = session?.agentLabel?.trim();
  if (direct) return direct;
  const agentId = session?.agentId ?? replica?.currentCodingAgentId ?? null;
  if (!agentId || !agents) return null;
  return agents.find((agent) => agent.id === agentId)?.label ?? null;
}

function resolveProfileBadge(
  session: Session | null,
  replica: AcAgentReplica | null,
): string | null {
  if (session) return sessionProfileBadge(session);
  const profile = replica?.currentProfile?.trim();
  return profile || null;
}

function resolveLastPrompt(
  session: Session | null,
  lastPrompts: ReadonlyMap<string, string | null> | undefined,
): string | null {
  if (!session) return null;
  const live = lastPrompts?.get(session.id);
  const raw = live !== undefined ? live : session.lastPrompt;
  const trimmed = raw?.trim();
  return trimmed || null;
}

function buildTempRoomWorkgroup(room: TempRoomInfo): AcWorkgroup {
  return {
    name: room.name,
    path: room.path,
    task: null,
    taskTitle: room.taskTitle,
    agents: [
      {
        name: room.name,
        path: room.path,
        repoPaths: [],
        isCoordinator: false,
        sessionName: room.name,
      },
    ],
  };
}

function displayRoomName(name: string): string {
  const trimmed = name.trim();
  return /^wg-/i.test(trimmed) ? `room-${trimmed.slice(3)}` : trimmed;
}

/** Returns real `room-N` / `temp-room-trN` / full name — NEVER `WG-N`. */
export function roomShortTag(name: string): string {
  const trimmed = name.trim();
  const numbered = /^(?:room|wg)-(\d+)(?:-|$)/i.exec(trimmed);
  if (numbered?.[1]) return `room-${numbered[1]}`;
  const temp = /^temp-room-tr(\d+)(?:-|$)/i.exec(trimmed);
  if (temp?.[1]) return `temp-room-tr${temp[1]}`;
  if (/^wg-/i.test(trimmed)) return `room-${trimmed.slice(3)}`;
  return trimmed;
}

/** Short circular avatar label (1–3 chars), never emitting `WG`. */
export function roomAvatarLabel(
  row: Pick<MobileRoomRow, "isRootAgent" | "isTempRoom" | "roomName" | "title">,
): string {
  if (row.isRootAgent) return "RA";
  if (row.isTempRoom) {
    const temp = /^temp-room-tr(\d+)/i.exec(row.roomName.trim());
    if (temp?.[1]) return temp[1].length <= 2 ? `T${temp[1]}` : "TR";
    return "TR";
  }
  const numbered = /^(?:room|wg)-(\d+)/i.exec(row.roomName.trim());
  if (numbered?.[1]) return `R${numbered[1]}`;
  const words = (row.title || row.roomName)
    .replace(/[^a-zA-Z0-9\s]/g, " ")
    .trim()
    .split(/\s+/)
    .filter(Boolean);
  if (words.length >= 2) {
    const first = words[0]?.[0] ?? "";
    const second = words[1]?.[0] ?? "";
    const pair = `${first}${second}`.toUpperCase();
    return pair === "WG" ? "RM" : pair;
  }
  const single = words[0]?.slice(0, 2).toUpperCase() ?? "";
  if (!single || single === "WG") return "RM";
  return single;
}

/** Wall-clock relative time formatter for `.mr-time`. */
export function formatMobileRoomTime(activityAtMs: number | null, nowMs: number): string {
  if (activityAtMs === null || !Number.isFinite(activityAtMs) || !Number.isFinite(nowMs)) {
    return "";
  }
  const diffMs = Math.max(0, nowMs - activityAtMs);
  if (diffMs < MINUTE_MS) return "now";
  if (diffMs < HOUR_MS) return `${Math.floor(diffMs / MINUTE_MS)}m`;
  if (diffMs < DAY_MS) return `${Math.floor(diffMs / HOUR_MS)}h`;
  return `${Math.floor(diffMs / DAY_MS)}d`;
}

function buildRootAgentRow(
  input: BuildMobileRoomRowsInput,
  bridgesBySessionId: ReadonlyMap<string, BridgeInfo>,
): MobileRoomRow {
  const rootSession =
    pickPreferredSession(input.sessions.filter((item) => item.isRootAgent)) ?? null;
  if (!rootSession) {
    return {
      key: ROOT_AGENT_ROW_KEY,
      isRootAgent: true,
      isTempRoom: false,
      title: "Root Agent",
      roomName: "Root Agent",
      roomTag: "Root Agent",
      roomPath: null,
      orchestratorPath: null,
      orchestratorName: "Root Agent",
      projectKey: null,
      projectName: null,
      projectColor: null,
      status: "exited",
      session: null,
      sessionId: null,
      activityAtMs: null,
      contextPercent: null,
      pendingQuestions: 0,
      hasBlockingQuestion: false,
      hasBlockedMenu: false,
      hasRaisedHand: false,
      preview: EXITED_PREVIEW_TEXT,
      activeWorkers: [],
      agentLabel: null,
      profileBadge: null,
      telegramBotLabel: null,
      telegramBotColor: null,
      room: null,
      orchestratorReplica: null,
    };
  }

  const live = isLiveSession(rootSession);
  const comanaged = Boolean(input.comanagedBySessionId?.[rootSession.id]);
  const activity = sessionActivity(rootSession, { comanaged });
  const hasBlockedMenu =
    live &&
    rootSession.communication?.kind === "blockedMenu" &&
    rootSession.communication.visible === true;
  const hasRaisedHand =
    live &&
    rootSession.communication?.kind === "raiseHand" &&
    rootSession.communication.visible === true;

  let status: MobileRoomStatus;
  if (!live) {
    status = "exited";
  } else if (hasBlockedMenu || hasRaisedHand || activity === "pendingReview") {
    status = "needs-you";
  } else if (isWorkingActivity(activity) || activity === "comanaged") {
    status = "running";
  } else {
    status = "waiting";
  }

  const rawCtx = live ? input.contextPercentBySessionId?.[rootSession.id] : null;
  const contextPercent =
    typeof rawCtx === "number" && Number.isFinite(rawCtx) ? Math.round(rawCtx) : null;
  const lastPrompt = resolveLastPrompt(rootSession, input.lastPrompts);
  const blockedMessage = hasBlockedMenu
    ? rootSession.communication?.message?.trim() || BLOCKED_MENU_FALLBACK_TEXT
    : null;
  const preview =
    blockedMessage ??
    lastPrompt ??
    (status === "exited" ? EXITED_PREVIEW_TEXT : READY_PREVIEW_TEXT);
  const bridge = bridgesBySessionId.get(rootSession.id);

  return {
    key: ROOT_AGENT_ROW_KEY,
    isRootAgent: true,
    isTempRoom: false,
    title: "Root Agent",
    roomName: "Root Agent",
    roomTag: "Root Agent",
    roomPath: null,
    orchestratorPath: rootSession.workingDirectory || null,
    orchestratorName: "Root Agent",
    projectKey: null,
    projectName: null,
    projectColor: null,
    status,
    session: rootSession,
    sessionId: rootSession.id,
    activityAtMs: maxEpochMs([
      rootSession.communication?.updatedAt,
      rootSession.createdAt,
    ]),
    contextPercent,
    pendingQuestions: 0,
    hasBlockingQuestion: false,
    hasBlockedMenu,
    hasRaisedHand,
    preview,
    activeWorkers: [],
    agentLabel: resolveAgentLabel(rootSession, null, input.agents),
    profileBadge: resolveProfileBadge(rootSession, null),
    telegramBotLabel: bridge?.botLabel ?? null,
    telegramBotColor: bridge?.color ?? null,
    room: null,
    orchestratorReplica: null,
  };
}

interface RoomRowContext {
  room: AcWorkgroup;
  projectKey: string;
  projectName: string;
  projectColor: ProjectColor | null;
  isTempRoom: boolean;
  input: BuildMobileRoomRowsInput;
  bridgesBySessionId: ReadonlyMap<string, BridgeInfo>;
  stopEntryByRoomPath: ReadonlyMap<string, RoomStopEntry>;
}

interface WorkgroupReplicaSignals {
  blockedMenuMessage: string | null;
  hasBlockedMenu: boolean;
  hasRaisedHand: boolean;
  anyLiveWorkerWorking: boolean;
  activeWorkers: string[];
}

interface WorkgroupQuestionInfo {
  summary: MobileRoomQuestionSummary | undefined;
  pendingQuestions: number;
  hasBlockingQuestion: boolean;
}

function resolveWorkgroupQuestions(
  orchestrator: AcAgentReplica | null,
  normalizedRoomPath: string,
  questionsByRoomKey: ReadonlyMap<string, MobileRoomQuestionSummary> | undefined,
): WorkgroupQuestionInfo {
  const qKey = orchestrator ? roomKeyForReplicaPath(orchestrator.path) : undefined;
  const summary =
    (qKey ? questionsByRoomKey?.get(qKey) : undefined) ??
    questionsByRoomKey?.get(normalizedRoomPath);
  const count = summary?.count ?? 0;
  const pendingQuestions = count > 0 ? count : 0;
  const hasBlockingQuestion = pendingQuestions > 0 && summary?.blocking === true;
  return { summary, pendingQuestions, hasBlockingQuestion };
}

function hasVisibleCommunication(
  session: Session,
  kind: "blockedMenu" | "raiseHand",
): boolean {
  return session.communication?.kind === kind && session.communication.visible === true;
}

function isSessionWorking(
  session: Session,
  comanagedBySessionId: BuildMobileRoomRowsInput["comanagedBySessionId"],
): boolean {
  const comanaged = Boolean(comanagedBySessionId?.[session.id]);
  const activity = sessionActivity(session, { comanaged });
  return isWorkingActivity(activity) || activity === "comanaged";
}

function recordLiveReplicaSignal(
  signals: WorkgroupReplicaSignals,
  replica: AcAgentReplica,
  matched: Session,
  opts: {
    orchestrator: AcAgentReplica | null;
    effectiveTaskTitle: string | null;
    comanagedBySessionId: BuildMobileRoomRowsInput["comanagedBySessionId"];
  },
): void {
  if (hasVisibleCommunication(matched, "blockedMenu")) {
    signals.hasBlockedMenu = true;
    signals.blockedMenuMessage ??=
      matched.communication?.message?.trim() || BLOCKED_MENU_FALLBACK_TEXT;
  }
  if (
    replica.isCoordinator &&
    opts.effectiveTaskTitle !== null &&
    hasVisibleCommunication(matched, "raiseHand")
  ) {
    signals.hasRaisedHand = true;
  }
  if (opts.orchestrator?.path === replica.path) return;
  signals.activeWorkers.push(cleanAgentName(replica.name));
  if (isSessionWorking(matched, opts.comanagedBySessionId)) {
    signals.anyLiveWorkerWorking = true;
  }
}

function collectReplicaSignals(
  room: AcWorkgroup,
  orchestrator: AcAgentReplica | null,
  effectiveTaskTitle: string | null,
  input: BuildMobileRoomRowsInput,
): WorkgroupReplicaSignals {
  const signals: WorkgroupReplicaSignals = {
    blockedMenuMessage: null,
    hasBlockedMenu: false,
    hasRaisedHand: false,
    anyLiveWorkerWorking: false,
    activeWorkers: [],
  };
  const opts = {
    orchestrator,
    effectiveTaskTitle,
    comanagedBySessionId: input.comanagedBySessionId,
  };
  for (const replica of room.agents) {
    const matched = matchReplicaSession(room, replica, input.sessions);
    if (isLiveSession(matched)) {
      recordLiveReplicaSignal(signals, replica, matched, opts);
    }
  }
  return signals;
}

function resolveWorkgroupStatus(
  orchestratorSession: Session | null,
  pendingQuestions: number,
  signals: WorkgroupReplicaSignals,
  comanagedBySessionId: BuildMobileRoomRowsInput["comanagedBySessionId"],
): MobileRoomStatus {
  if (!isLiveSession(orchestratorSession)) return "exited";
  const comanaged = Boolean(comanagedBySessionId?.[orchestratorSession.id]);
  const orchActivity = sessionActivity(orchestratorSession, { comanaged });
  if (
    pendingQuestions > 0 ||
    signals.hasBlockedMenu ||
    signals.hasRaisedHand ||
    orchActivity === "pendingReview"
  ) {
    return "needs-you";
  }
  if (
    isWorkingActivity(orchActivity) ||
    orchActivity === "comanaged" ||
    signals.anyLiveWorkerWorking
  ) {
    return "running";
  }
  return "waiting";
}

function resolveWorkgroupActivityMs(
  stopEntry: RoomStopEntry | undefined,
  orchestrator: AcAgentReplica | null,
  orchestratorSession: Session | null,
  snapshot: TaskSnapshot | undefined,
): number | null {
  return maxEpochMs([
    stopEntry?.stoppedAt,
    orchestrator ? effectiveLastUserMessageAt(orchestrator) : undefined,
    orchestratorSession?.communication?.updatedAt,
    snapshot?.statusRecord?.recordedAt,
    orchestrator ? effectiveAutoClosedAt(orchestrator) : undefined,
    orchestrator ? effectiveManuallyClosedAt(orchestrator) : undefined,
    orchestratorSession?.createdAt,
  ]);
}

function resolveContextPercent(
  session: Session | null,
  contextPercentBySessionId: BuildMobileRoomRowsInput["contextPercentBySessionId"],
): number | null {
  if (!isLiveSession(session)) return null;
  const raw = contextPercentBySessionId?.[session.id];
  return typeof raw === "number" && Number.isFinite(raw) ? Math.round(raw) : null;
}

function resolveWorkgroupPreview(opts: {
  questions: WorkgroupQuestionInfo;
  blockedMenuMessage: string | null;
  snapshot: TaskSnapshot | undefined;
  orchestratorSession: Session | null;
  lastPrompts: BuildMobileRoomRowsInput["lastPrompts"];
  status: MobileRoomStatus;
}): string {
  const questionPreview =
    opts.questions.pendingQuestions > 0
      ? opts.questions.summary?.question?.trim() || null
      : null;
  const statusLine = firstNonEmptyLine(opts.snapshot?.status);
  const lastPrompt = resolveLastPrompt(opts.orchestratorSession, opts.lastPrompts);
  return (
    questionPreview ??
    opts.blockedMenuMessage ??
    statusLine ??
    lastPrompt ??
    (opts.status === "exited" ? EXITED_PREVIEW_TEXT : READY_PREVIEW_TEXT)
  );
}

function buildWorkgroupRow(ctx: RoomRowContext): MobileRoomRow {
  const { room, input } = ctx;
  const normalizedRoomPath = normalizeProjectPathForCompare(room.path);
  const orchestrator = orchestratorOf(room) ?? null;
  const orchestratorSession = orchestrator
    ? matchReplicaSession(room, orchestrator, input.sessions) ?? null
    : null;
  const snapshot = input.taskSnapshot?.(room.path);
  const effectiveTaskTitle = snapshot?.taskTitle?.trim() || room.taskTitle?.trim() || null;

  const questions = resolveWorkgroupQuestions(
    orchestrator,
    normalizedRoomPath,
    input.questionsByRoomKey,
  );
  const signals = collectReplicaSignals(room, orchestrator, effectiveTaskTitle, input);
  const status = resolveWorkgroupStatus(
    orchestratorSession,
    questions.pendingQuestions,
    signals,
    input.comanagedBySessionId,
  );
  const stopEntry = ctx.stopEntryByRoomPath.get(normalizedRoomPath);
  const activityAtMs = resolveWorkgroupActivityMs(
    stopEntry,
    orchestrator,
    orchestratorSession,
    snapshot,
  );
  const contextPercent = resolveContextPercent(
    orchestratorSession,
    input.contextPercentBySessionId,
  );
  const preview = resolveWorkgroupPreview({
    questions,
    blockedMenuMessage: signals.blockedMenuMessage,
    snapshot,
    orchestratorSession,
    lastPrompts: input.lastPrompts,
    status,
  });
  const bridge = orchestratorSession
    ? ctx.bridgesBySessionId.get(orchestratorSession.id)
    : undefined;
  const title = effectiveTaskTitle ?? displayRoomName(room.name);

  return {
    key: normalizedRoomPath,
    isRootAgent: false,
    isTempRoom: ctx.isTempRoom,
    title,
    roomName: room.name,
    roomTag: roomShortTag(room.name),
    roomPath: room.path,
    orchestratorPath: orchestrator?.path ?? null,
    orchestratorName: orchestrator ? cleanAgentName(orchestrator.name) : null,
    projectKey: ctx.projectKey,
    projectName: ctx.projectName,
    projectColor: ctx.projectColor,
    status,
    session: orchestratorSession,
    sessionId: orchestratorSession?.id ?? null,
    activityAtMs,
    contextPercent,
    pendingQuestions: questions.pendingQuestions,
    hasBlockingQuestion: questions.hasBlockingQuestion,
    hasBlockedMenu: signals.hasBlockedMenu,
    hasRaisedHand: signals.hasRaisedHand,
    preview,
    activeWorkers: signals.activeWorkers,
    agentLabel: resolveAgentLabel(orchestratorSession, orchestrator, input.agents),
    profileBadge: resolveProfileBadge(orchestratorSession, orchestrator),
    telegramBotLabel: bridge?.botLabel ?? null,
    telegramBotColor: bridge?.color ?? null,
    room,
    orchestratorReplica: orchestrator,
  };
}

function compareMobileRoomRows(a: MobileRoomRow, b: MobileRoomRow): number {
  const statusDelta = STATUS_PRIORITY[a.status] - STATUS_PRIORITY[b.status];
  if (statusDelta !== 0) return statusDelta;
  const timeDelta = (b.activityAtMs ?? 0) - (a.activityAtMs ?? 0);
  if (timeDelta !== 0) return timeDelta;
  const titleDelta = a.title.localeCompare(b.title);
  if (titleDelta !== 0) return titleDelta;
  return a.key.localeCompare(b.key);
}

/** Projects Root Agent, project rooms, and temp rooms into sorted mobile rows. */
export function buildMobileRoomRows(input: BuildMobileRoomRowsInput): MobileRoomRow[] {
  const bridgesBySessionId = new Map<string, BridgeInfo>();
  for (const item of input.bridges ?? []) {
    bridgesBySessionId.set(item.sessionId, item);
  }

  const stopEntryByRoomPath = new Map<string, RoomStopEntry>();
  for (const record of input.roomStops ?? []) {
    if (record.entry !== null) {
      stopEntryByRoomPath.set(normalizeProjectPathForCompare(record.path), record.entry);
    }
  }

  const rows: MobileRoomRow[] = [buildRootAgentRow(input, bridgesBySessionId)];

  for (const project of input.projects) {
    const color = resolveProjectColor(project.path, input.projectColors);
    for (const room of project.workgroups) {
      rows.push(
        buildWorkgroupRow({
          room,
          projectKey: project.path,
          projectName: project.folderName,
          projectColor: color,
          isTempRoom: false,
          input,
          bridgesBySessionId,
          stopEntryByRoomPath,
        }),
      );
    }
  }

  for (const tempRoom of input.tempRooms ?? []) {
    rows.push(
      buildWorkgroupRow({
        room: buildTempRoomWorkgroup(tempRoom),
        projectKey: TEMP_ROOMS_GROUPS_KEY,
        projectName: "Temp Rooms",
        projectColor: null,
        isTempRoom: true,
        input,
        bridgesBySessionId,
        stopEntryByRoomPath,
      }),
    );
  }

  rows.sort(compareMobileRoomRows);
  return rows;
}

/** Updates `hideExited` and strips `"exited"` from `statuses` when enabling it. */
export function withHideExited(
  filter: MobileRoomsFilterState,
  hideExited: boolean,
): MobileRoomsFilterState {
  return {
    ...filter,
    hideExited,
    statuses: hideExited
      ? filter.statuses.filter((status) => status !== "exited")
      : filter.statuses,
  };
}

function matchesProjectFilter(row: MobileRoomRow, projectKey: string): boolean {
  if (projectKey === "") return true;
  if (row.projectKey === null) return false;
  return (
    normalizeProjectPathForCompare(row.projectKey) ===
    normalizeProjectPathForCompare(projectKey)
  );
}

function matchesQueryFilter(row: MobileRoomRow, normalizedQuery: string): boolean {
  if (normalizedQuery === "") return true;
  const fields = [
    row.title,
    row.roomName,
    row.roomTag,
    row.projectName ?? "",
    row.preview,
    row.agentLabel ?? "",
    row.profileBadge ?? "",
    row.telegramBotLabel ?? "",
    row.activeWorkers.join(" "),
    row.status,
  ];
  return fields.some((field) => field.toLowerCase().includes(normalizedQuery));
}

/** Filters mobile room rows using combinable status, project, hideExited, and query filters. */
export function filterMobileRoomRows(
  rows: readonly MobileRoomRow[],
  filter: MobileRoomsFilterState,
): MobileRoomRow[] {
  const effectiveStatuses = filter.hideExited
    ? filter.statuses.filter((status) => status !== "exited")
    : filter.statuses;
  const normalizedQuery = filter.query.trim().toLowerCase();

  return rows.filter((row) => {
    if (filter.hideExited && row.status === "exited") return false;
    if (effectiveStatuses.length > 0 && !effectiveStatuses.includes(row.status)) {
      return false;
    }
    if (!matchesProjectFilter(row, filter.projectKey)) return false;
    return matchesQueryFilter(row, normalizedQuery);
  });
}

/** Counts exited rows currently hidden by `hideExited` under the active project/query scope. */
export function countHiddenExitedRooms(
  rows: readonly MobileRoomRow[],
  filter: MobileRoomsFilterState,
): number {
  if (!filter.hideExited) return 0;
  const normalizedQuery = filter.query.trim().toLowerCase();
  let count = 0;
  for (const row of rows) {
    if (row.status !== "exited") continue;
    if (!matchesProjectFilter(row, filter.projectKey)) continue;
    if (!matchesQueryFilter(row, normalizedQuery)) continue;
    count += 1;
  }
  return count;
}
