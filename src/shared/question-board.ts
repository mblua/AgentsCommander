// The question-board IPC contract (#5886). Mirrors the Rust question_board commands.
import {
  onProjectArchiveChanged, onTransportConnectionState, transport as ipcTransport,
} from "./ipc";
import { isTauri } from "./platform";
import { resolveRemoteToken } from "./remote-token";
import type { Transport } from "./transport";

export type QuestionState = "open" | "closed-by-agent" | "closed-by-user";
export type QuestionTurn = "user" | "agent" | null;

export interface QuestionMessage {
  id: number;
  author: "agent" | "user" | "system";
  text: string;
  picked: string[];
  createdAt: string;
}

export interface QuestionView {
  id: number;
  ownerFqn: string;
  project: string;
  room: string | null;
  projectKey?: string | null;
  roomKey?: string | null;
  taskTitle?: string | null;
  projectColor?: string | null;
  agent: string;
  question: string;
  level1: string;
  level2: string;
  options: string[];
  multiple: boolean;
  blocking: boolean;
  state: QuestionState;
  turn: QuestionTurn;
  createdAt: string;
  closedAt: string | null;
  messages: QuestionMessage[];
}

export interface QuestionBoardStatus {
  openCount: number;
  hasBlocking?: boolean;
  rooms: Array<{
    roomKey: string;
    count: number;
    blocking: boolean;
    /** Text of one question waiting for the user: a blocking one first, then the oldest. */
    question?: string;
    hidden?: boolean;
  }>;
}

/** Legacy events count all open questions, regardless of whose turn it is. */
export interface QuestionBoardChanged {
  openCount: number;
}

/** The project and room the board page is filtered on; "" means no filter. */
export interface QuestionBoardView {
  project: string;
  room: string;
}

/** Browser mode: open the board page in a new tab with the remote token. */
async function openInNewTab(view?: QuestionBoardView): Promise<void> {
  const token = resolveRemoteToken(new URLSearchParams(window.location.search), sessionStorage);
  const focused = view
    ? `&project=${encodeURIComponent(view.project)}&room=${encodeURIComponent(view.room)}`
    : "";
  window.open(
    "/?window=questions&remoteToken=" + encodeURIComponent(token) + focused,
    "_blank",
    "noopener",
  );
}

/** Question-board commands over an injected transport (Tauri or WS). */
export function createQuestionBoardAPI(transport: Pick<Transport, "invoke" | "listen">) {
  return {
    status: () => transport.invoke<QuestionBoardStatus>("question_board_status"),
    /** Opens the board, on one room when it is given. */
    open: (view?: QuestionBoardView) => {
      if (!isTauri) return openInNewTab(view);
      return view
        ? transport.invoke<void>("question_board_open", { project: view.project, room: view.room })
        : transport.invoke<void>("question_board_open");
    },
    /** From the page in the app's browser: tells the desktop windows what it shows. */
    reportView: (project: string, room: string) =>
      transport.invoke<{ ok: true }>("question_board_view_changed", { project, room }),
    onView: (cb: (view: QuestionBoardView) => void) =>
      transport.listen<QuestionBoardView>("question_board_view", cb),
    list: () => transport.invoke<{ questions: QuestionView[]; hiddenRoomKeys?: string[] }>(
      "question_board_list",
    ),
    setRoomHidden: (roomKey: string, hidden: boolean) =>
      transport.invoke<{ ok: true }>("question_board_set_room_hidden", { roomKey, hidden }),
    answer: (id: number, picked: string[], text: string) =>
      transport.invoke<{ ok: true }>("question_board_answer", { id, picked, text }),
    close: (id: number) => transport.invoke<{ ok: true }>("question_board_close", { id }),
    reopen: (id: number) => transport.invoke<{ ok: true }>("question_board_reopen", { id }),
    onChanged: (cb: (s: QuestionBoardChanged) => void) =>
      transport.listen<QuestionBoardChanged>("question_board_changed", cb),
  };
}

// Lazy and async: a test that mocks "./ipc" without `transport` gets a rejected promise,
// never a throw at import time. This `invoke` is the file's single forwarder site.
const commands = createQuestionBoardAPI({
  invoke: async <T>(cmd: string, args?: Record<string, unknown>) =>
    ipcTransport.invoke<T>(cmd, args),
  listen: async <T>(event: string, cb: (payload: T) => void) =>
    ipcTransport.listen<T>(event, cb),
});

export const QuestionBoardAPI = {
  ...commands,
  onArchive: async (cb: () => void) => onProjectArchiveChanged(cb),
  onConnected: async (cb: () => void) =>
    onTransportConnectionState(({ state }) => {
      if (state === "connected") cb();
    }),
};
