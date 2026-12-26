import { createMemo, Show } from "solid-js";
import { useQuestionBoardCounts } from "../../shared/question-board-counts";

export function idleTitle(autoClose: boolean) {
  return (
    "Time this team has been idle. Resets when you message the orchestrator or " +
    "any member is active (persists across restarts)." +
    (autoClose ? " The team auto-closes at the configured limit." : "")
  );
}

// Mirror question_board/store.rs room_key, independent of the web client's OS.
export function roomKey(root: string) {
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
  if (parts.length < (windows ? 5 : 4)) return;
  const agent = parts.pop();
  if (!agent?.startsWith("__agent_") || agent === "__agent_") return;

  let hash = 0x6c62272e07bb014262b821756295c58dn;
  for (const byte of new TextEncoder().encode(prefix + parts.join("/"))) {
    hash = BigInt.asUintN(128, (hash ^ BigInt(byte)) * 0x1000000000000000000013bn);
  }
  return hash.toString(16).padStart(32, "0");
}

function RoomCount(props: { path: string }) {
  const counts = useQuestionBoardCounts();
  const key = createMemo(() => roomKey(props.path));
  const room = createMemo(() => {
    const id = key();
    const match = id && counts().rooms.get(id);
    return match && match.count > 0 ? match : undefined;
  });
  return (
    <Show when={room()}>
      {(current) => {
        const title = () => {
          const { count, blocking, hidden } = current();
          const text = count === 1
            ? "1 question in this room needs your answer"
            : count + " questions in this room need your answer";
          if (hidden) return text + " (hidden)";
          return text + (blocking ? " (blocking)" : "");
        };
        return (
          <span
            class="question-board-count room-question-count"
            classList={{
              "room-hidden-count": current().hidden,
              blocking: !current().hidden && current().blocking,
            }}
            title={title()}
            aria-label={title()}
          >
            {current().count}
          </span>
        );
      }}
    </Show>
  );
}

export function RoomQuestions(props: { path: string; coord: boolean }) {
  return (
    <Show when={props.coord}>
      <RoomCount path={props.path} />
    </Show>
  );
}
