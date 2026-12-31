import { type Component, createSignal, onCleanup, Show } from "solid-js";
import LastPrompt from "./LastPrompt";
import QuestionBoardButton from "./QuestionBoardButton";

const LastPromptRow: Component<{ sessionId?: string }> = (props) => {
  const [error, setError] = createSignal<{ message: string }>();
  let timer: number | undefined;

  function showError(message: string) {
    window.clearTimeout(timer);
    setError({ message });
    timer = window.setTimeout(() => setError(undefined), 3000);
  }

  onCleanup(() => window.clearTimeout(timer));

  return (
    <div class="last-prompt-row">
      <LastPrompt sessionId={props.sessionId} />
      <div class="question-board-slot">
        <QuestionBoardButton onError={showError} />
      </div>
      <Show when={error()} keyed>
        {(notice) => <div class="toast-error" role="alert">{notice.message}</div>}
      </Show>
    </div>
  );
};

export default LastPromptRow;
