import { Component, createSignal, onCleanup, Show } from "solid-js";
import { QuestionBoardAPI } from "../../shared/question-board";
import { useQuestionBoardCounts } from "./QuestionBoardCounts";

const OPEN_ERROR = "Enable the web server in Settings to open the question board.";
const ERROR_MS = 6000;

/** Sidebar row with the live open-question count; click opens the board. */
const QuestionBoardRow: Component = () => {
  const counts = useQuestionBoardCounts();
  const [error, setError] = createSignal<{ message: string; raw: string } | null>(null);
  let errorTimer: ReturnType<typeof setTimeout> | undefined;
  onCleanup(() => clearTimeout(errorTimer));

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
        <Show when={counts().openCount > 0}>
          <span class="question-board-count">{counts().openCount}</span>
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
