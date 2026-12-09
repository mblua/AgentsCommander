import { Component, createSignal, onCleanup, onMount, Show } from "solid-js";
import { QuestionBoardAPI } from "../../shared/question-board";
import type { UnlistenFn } from "../../shared/transport";

const OPEN_ERROR = "Enable the web server in Settings to open the question board.";
const ERROR_MS = 6000;

/** Sidebar row with the live open-question count; click opens the board. */
const QuestionBoardRow: Component = () => {
  const [count, setCount] = createSignal(0);
  const [error, setError] = createSignal<{ message: string; raw: string } | null>(null);
  let unlisten: UnlistenFn | null = null;
  let disposed = false;
  let errorTimer: ReturnType<typeof setTimeout> | undefined;

  onMount(() => {
    QuestionBoardAPI.status()
      .then((s) => setCount(s.openCount))
      .catch((e) => console.warn("[question-board] status failed:", e));
    QuestionBoardAPI.onChanged((s) => setCount(s.openCount))
      .then((fn) => {
        if (disposed) fn();
        else unlisten = fn;
      })
      .catch((e) => console.warn("[question-board] listen failed:", e));
  });

  onCleanup(() => {
    disposed = true;
    unlisten?.();
    clearTimeout(errorTimer);
  });

  const handleClick = () => {
    QuestionBoardAPI.open().catch((e) => {
      clearTimeout(errorTimer);
      setError({ message: OPEN_ERROR, raw: String(e) });
      errorTimer = setTimeout(() => setError(null), ERROR_MS);
    });
  };

  return (
    <>
      <button
        type="button"
        class="question-board-row"
        data-ac-testid="sidebar.questionBoard"
        title="Open the question board"
        onClick={handleClick}
      >
        Questions
        <Show when={count() > 0}>
          <span class="question-board-count">{count()}</span>
        </Show>
      </button>
      <Show when={error()}>
        {(err) => (
          <div class="question-board-row-error" role="status" title={err().raw}>
            {err().message}
          </div>
        )}
      </Show>
    </>
  );
};

export default QuestionBoardRow;
