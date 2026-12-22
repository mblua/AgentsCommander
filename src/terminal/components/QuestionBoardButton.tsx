import { Component, onCleanup } from "solid-js";
import { QuestionBoardAPI } from "../../shared/question-board";
import { useQuestionBoardCounts } from "../../shared/question-board-counts";

const OPEN_ERROR = "Enable the web server in Settings to open the question board.";

const QuestionBoardButton: Component<{ onError: (message: string) => void }> = (props) => {
  const counts = useQuestionBoardCounts();
  let disposed = false;
  onCleanup(() => {
    disposed = true;
  });

  const handleClick = () => {
    QuestionBoardAPI.open().catch((error: unknown) => {
      if (!disposed) props.onError(typeof error === "string" ? error : OPEN_ERROR);
    });
  };

  const label = () => {
    const count = counts().openCount;
    return count > 99 ? "99+" : count || "?";
  };

  return (
    <button
      type="button"
      class="question-board-button"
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
          "has-questions": counts().openCount > 0,
          "has-blocking": counts().openCount > 0 && counts().hasBlocking,
        }}
      >
        <path d="M6 1h16a5 5 0 0 1 5 5v9a5 5 0 0 1-5 5H12l-6 5v-5a5 5 0 0 1-5-5V6a5 5 0 0 1 5-5Z" />
        <text x="14" y="14.5" text-anchor="middle">{label()}</text>
      </svg>
    </button>
  );
};

export default QuestionBoardButton;
