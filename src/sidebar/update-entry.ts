// What one entry of the `Updates` list says, and the order of the list. Draws nothing.
import { centralViewStore } from "../main/stores/centralView";
import { homeStore } from "../main/stores/home";
import { questionBoardViewStore } from "../main/stores/question-board-view";
import type { QuestionBoardStatus } from "../shared/question-board";
import type { RoomStopEntry } from "../shared/room-stops";
import { sessionRuntimeState } from "../shared/session-activity";
import type { AcAgentReplica, AcWorkgroup, Session } from "../shared/types";
import { roomKey } from "./components/ReplicaBadges";
import { findReplicaSession, replicaHasBlockedMenu } from "./components/room-session-source";
import { projectStore } from "./stores/project";
import { effectiveAutoClosedAt, effectiveManuallyClosedAt } from "./stores/replica-volatile";
import type { StoppedRoom } from "./stores/room-stops";
import { sessionsStore } from "./stores/sessions";

/** The questions of one room that wait for the user. */
export type RoomQuestions = QuestionBoardStatus["rooms"][number];
/** Also the CSS class of the state. */
export type UpdateState = "stopped" | "question" | "menu" | "closed" | "closed-working";

export interface UpdateSource {
  /** `folderName` of the project: the name the question board filters by. */
  projectName: string;
  room: AcWorkgroup;
  entry: RoomStopEntry;
  sessions: readonly Session[];
  /** False until the session list arrives: a room without a session may still be live. */
  sessionsLoaded: boolean;
  questions: RoomQuestions | undefined;
  nowMs: number;
  /** When true, ignore desktop active-session and question-board view highlights. */
  embedded?: boolean;
}

export interface UpdateButton {
  text: string;
  /** What it opens is already in front, so pressing it does nothing. */
  showing: boolean;
}

export interface UpdateText {
  title: string;
  state: UpdateState;
  /** Null when `time` already says the state. */
  label: string | null;
  time: string;
  /** Where the room was left. */
  summary: string;
  dismissButton: "Dismiss" | "Restore";
  /** The terminal of any live session of the room is in front. */
  front: boolean;
  /** Null when the room has no open questions. */
  boardButton: UpdateButton | null;
}

const LABELS: Record<UpdateState, string | null> = {
  stopped: null,
  question: "Needs your answer",
  menu: "Menu waiting",
  closed: "Closed",
  "closed-working": "Closed while working",
};

const MINUTE_MS = 60_000;

/** Minutes up to 59, then whole hours. The clock ticks every 30 s, so it can be behind. */
function timeAgo(verb: "Stopped" | "Closed", at: number, nowMs: number): string {
  const minutes = Math.max(0, Math.floor((nowMs - at) / MINUTE_MS));
  const age = minutes < 60 ? `${minutes}m` : `${Math.floor(minutes / 60)}h`;
  return `${verb} ${age} ago`;
}

/** The only agent of a temporary room is not marked as its orchestrator. */
function orchestratorOf(room: AcWorkgroup): AcAgentReplica | undefined {
  return room.agents.length === 1 ? room.agents[0] : room.agents.find((a) => a.isCoordinator);
}

function isLive(session: Session | undefined): session is Session {
  return session !== undefined && sessionRuntimeState(session.status) !== "exited";
}

function liveSessions(room: AcWorkgroup, sessions: readonly Session[]): Session[] {
  return room.agents.map((replica) => findReplicaSession(room, replica, sessions)).filter(isLive);
}

/** An exited session can keep its last notice, but its menu is gone. */
function menuIsWaiting({ room, sessions }: UpdateSource): boolean {
  return room.agents.some((replica) =>
    isLive(findReplicaSession(room, replica, sessions)) && replicaHasBlockedMenu(room, replica));
}

/** When the orchestrator was closed, if that was after the room stopped. */
function closedAfter(room: AcWorkgroup, stoppedAt: number): number | null {
  const orchestrator = orchestratorOf(room);
  if (!orchestrator) return null;
  const times = [effectiveAutoClosedAt(orchestrator), effectiveManuallyClosedAt(orchestrator)]
    .map((iso) => Date.parse(iso ?? ""))
    .filter((at) => at > stoppedAt);
  return times.length > 0 ? Math.max(...times) : null;
}

function hasOpenQuestions(questions: RoomQuestions | undefined): questions is RoomQuestions {
  return questions !== undefined && questions.count > 0;
}

function stateOf(
  source: UpdateSource,
  live: boolean,
): Pick<UpdateText, "state" | "label" | "time"> {
  const { room, entry, questions, nowMs } = source;
  const stopped = timeAgo("Stopped", entry.stoppedAt, nowMs);
  const say = (state: UpdateState, time: string) => ({ state, label: LABELS[state], time });
  if (!live && source.sessionsLoaded) {
    if (entry.closedWhileWorking) {
      return say("closed-working", timeAgo("Closed", entry.stoppedAt, nowMs));
    }
    const closedAt = closedAfter(room, entry.stoppedAt);
    if (closedAt === null) return say("closed", stopped);
    return { state: "closed", label: null, time: timeAgo("Closed", closedAt, nowMs) };
  }
  if (hasOpenQuestions(questions)) return say("question", stopped);
  return say(menuIsWaiting(source) ? "menu" : "stopped", stopped);
}

function firstLineWithText(text: string | null | undefined): string | undefined {
  return text?.split(/\r?\n/).map((line) => line.trim()).find((line) => line !== "");
}

function summaryOf(source: UpdateSource): string {
  const { room, sessions, questions } = source;
  if (hasOpenQuestions(questions) && questions.question?.trim()) return questions.question.trim();
  if (menuIsWaiting(source)) return "Interactive menu requires user input";
  const status = firstLineWithText(projectStore.taskSnapshot(room.path)?.status);
  if (status) return status;
  const orchestrator = orchestratorOf(room);
  const session = orchestrator && findReplicaSession(room, orchestrator, sessions);
  const prompt = session?.lastPrompt?.trim();
  return prompt ? `Last prompt: ${prompt}` : "No status written";
}

function sessionInFront(sessions: readonly Session[]): boolean {
  return centralViewStore.view === "terminal" && !homeStore.visible &&
    sessions.some((session) => session.id === sessionsStore.activeId);
}

/** False while a worker of the room is in front. */
export function orchestratorInFront(room: AcWorkgroup): boolean {
  const orchestrator = orchestratorOf(room);
  const session = orchestrator && findReplicaSession(room, orchestrator, sessionsStore.sessions);
  // An exited session can stay selected, but it has no terminal to show.
  return isLive(session) && sessionInFront([session]);
}

function boardButtonOf({
  projectName,
  room,
  questions,
  embedded,
}: UpdateSource): UpdateButton | null {
  if (!hasOpenQuestions(questions)) return null;
  const showing = embedded ? false : questionBoardViewStore.shows(projectName, room.name);
  return { text: showing ? "Showing QB Focused" : "Open QB Focused", showing };
}

/** The questions of `room`, found by the folder of its orchestrator. */
export function questionsOf(
  room: AcWorkgroup,
  byRoomKey: ReadonlyMap<string, RoomQuestions>,
): RoomQuestions | undefined {
  const orchestrator = orchestratorOf(room);
  const key = orchestrator && roomKey(orchestrator.path);
  return key ? byRoomKey.get(key) : undefined;
}

export function updateText(source: UpdateSource): UpdateText {
  const { room, entry, sessions, embedded } = source;
  const live = liveSessions(room, sessions);
  return {
    title: room.taskTitle?.trim() || room.name,
    ...stateOf(source, live.length > 0),
    summary: summaryOf(source),
    dismissButton: entry.dismissed ? "Restore" : "Dismiss",
    front: embedded ? false : sessionInFront(live),
    boardButton: boardButtonOf(source),
  };
}

/** Oldest stop first, and by path when two stopped at once; `newestFirst` reverses it. */
export function sortUpdates(stops: readonly StoppedRoom[], newestFirst: boolean): StoppedRoom[] {
  const oldestFirst = [...stops].sort(
    (a, b) => a.entry.stoppedAt - b.entry.stoppedAt || (a.path < b.path ? -1 : 1),
  );
  return newestFirst ? oldestFirst.reverse() : oldestFirst;
}
