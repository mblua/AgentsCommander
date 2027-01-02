import { createMemo, Show } from "solid-js";
import type { QuestionBoardTarget } from "../../shared/question-board";
import { useQuestionBoardCounts } from "../../shared/question-board-counts";
import { openQuestionBoard } from "../question-board-opener";

export function idleTitle(autoClose: boolean) {
  return (
    "Time this team has been idle. Resets when you message the orchestrator or " +
    "any member is active (persists across restarts)." +
    (autoClose ? " The team auto-closes at the configured limit." : "")
  );
}

// Mirror question_board/store.rs normalized_path, independent of the web client's OS.
function pathParts(root: string, depth: number) {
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
      if (!drive.test(path)) return;
    }
    prefix = path.startsWith("//") ? "//" : "";
  } else if (!path.startsWith("/")) {
    return;
  }
  const parts = path.split("/").filter(Boolean);
  const rootParts = windows ? 2 : 1;
  return parts.length < rootParts + depth ? undefined : { prefix, parts };
}

function hashPath(path: string) {
  let hash = 0x6c62272e07bb014262b821756295c58dn;
  for (const byte of new TextEncoder().encode(path)) {
    hash = BigInt.asUintN(128, (hash ^ BigInt(byte)) * 0x1000000000000000000013bn);
  }
  return hash.toString(16).padStart(32, "0");
}

/** Mirrors question_board/store.rs room_key. */
export function roomKey(root: string) {
  const path = pathParts(root, 3);
  const agent = path?.parts.pop();
  if (!path || !agent?.startsWith("__agent_") || agent === "__agent_") return;
  return hashPath(path.prefix + path.parts.join("/"));
}

/** Mirrors question_board/store.rs path_key. */
export function projectKey(root: string) {
  const path = pathParts(root, 0);
  return path && hashPath(path.prefix + path.parts.join("/"));
}

/** Pending questions of a room or project; a click opens the board on them. */
export function QuestionCount(props: {
  scope: "room" | "project";
  count: number;
  blocking: boolean;
  hidden?: boolean;
  target: QuestionBoardTarget;
  testId: string;
  lastIndicator?: boolean;
}) {
  const title = () => {
    const text = props.count === 1
      ? `1 question in this ${props.scope} needs your answer`
      : `${props.count} questions in this ${props.scope} need your answer`;
    const blocking = props.blocking ? " (blocking)" : "";
    const state = props.hidden ? " (hidden)" : blocking;
    return `${text}${state}. Open the question board`;
  };
  return (
    <button
      type="button"
      class="question-board-count"
      classList={{
        "room-question-count": props.scope === "room",
        "room-hidden-count": props.hidden,
        blocking: !props.hidden && props.blocking,
        "project-header-indicator--last": props.lastIndicator,
      }}
      title={title()}
      aria-label={title()}
      data-ac-testid={props.testId}
      onClick={(event) => {
        // The row skips a prevented click; it must still reach window to close an open menu.
        event.preventDefault();
        void openQuestionBoard(props.target);
      }}
    >
      {props.count}
    </button>
  );
}

interface RoomProps {
  path: string;
  target: QuestionBoardTarget;
  testId: string;
}

function RoomCount(props: RoomProps) {
  const counts = useQuestionBoardCounts();
  const key = createMemo(() => roomKey(props.path));
  const room = createMemo(() => {
    const id = key();
    const match = id && counts().rooms.get(id);
    return match && match.count > 0 ? match : undefined;
  });
  return (
    <Show when={room()}>
      {(current) => (
        <QuestionCount
          scope="room"
          count={current().count}
          blocking={current().blocking}
          hidden={current().hidden}
          target={props.target}
          testId={props.testId}
        />
      )}
    </Show>
  );
}

export function RoomQuestions(props: RoomProps & { coord: boolean }) {
  return (
    <Show when={props.coord}>
      <RoomCount path={props.path} target={props.target} testId={props.testId} />
    </Show>
  );
}
