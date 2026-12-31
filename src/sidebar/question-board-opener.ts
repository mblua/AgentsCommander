// Opens the question board on a project or room from the sidebar, and says why when it cannot.
import { QuestionBoardAPI, type QuestionBoardTarget } from "../shared/question-board";
import { toastStore } from "../shared/stores/toasts";

const OPEN_ERROR = "The question board could not open. Try again.";

export async function openQuestionBoard(target: QuestionBoardTarget): Promise<void> {
  try {
    await QuestionBoardAPI.open(target);
  } catch (error) {
    console.error("[sidebar] question_board_open failed:", error);
    toastStore.error(typeof error === "string" ? error : OPEN_ERROR);
  }
}
