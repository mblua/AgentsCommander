import { Component, createSignal, onCleanup, onMount } from "solid-js";
import { QuestionBoardAPI, type QuestionBoardStatus } from "../../shared/question-board";
import type { UnlistenFn } from "../../shared/transport";

const OPEN_ERROR = "Enable the web server in Settings to open the question board.";

const QuestionBoardButton: Component<{ onError: (message: string) => void }> = (props) => {
  const [status, setStatus] = createSignal<QuestionBoardStatus>({ openCount: 0 });
  let unlisten: UnlistenFn | undefined;
  let disposed = false;
  let reading = false;
  let pending = false;

  // Notices can arrive out of order. Only a read with no intervening notice is current.
  const refresh = async () => {
    if (disposed) return;
    pending = true;
    if (reading) return;
    reading = true;
    while (pending && !disposed) {
      pending = false;
      try {
        const next = await QuestionBoardAPI.status();
        if (!disposed && !pending) setStatus(next);
      } catch (error) {
        if (!disposed) console.warn("[question-board] status failed:", error);
      }
    }
    reading = false;
  };

  onMount(async () => {
    try {
      const stop = await QuestionBoardAPI.onChanged(refresh);
      if (disposed) stop();
      else unlisten = stop;
    } catch (error) {
      if (!disposed) console.warn("[question-board] listen failed:", error);
    }
    void refresh();
  });

  onCleanup(() => {
    disposed = true;
    unlisten?.();
  });

  const handleClick = () => {
    QuestionBoardAPI.open().catch(() => {
      if (!disposed) props.onError(OPEN_ERROR);
    });
  };

  const label = () => {
    const count = status().openCount;
    return count > 99 ? "99+" : count || "?";
  };

  return (
    <button
      type="button"
      class="toolbar-gear-btn question-board-button"
      data-ac-testid="sidebar.questionBoard"
      title="Open the question board"
      aria-label="Open the question board"
      onClick={handleClick}
    >
      <svg
        aria-hidden="true"
        width="28"
        height="26"
        viewBox="0 0 28 26"
        classList={{
          "has-questions": status().openCount > 0,
          "has-blocking": status().openCount > 0 && status().hasBlocking === true,
        }}
      >
        <path d="M6 1h16a5 5 0 0 1 5 5v9a5 5 0 0 1-5 5H12l-6 5v-5a5 5 0 0 1-5-5V6a5 5 0 0 1 5-5Z" />
        <text x="14" y="14.5" text-anchor="middle">{label()}</text>
      </svg>
    </button>
  );
};

export default QuestionBoardButton;
