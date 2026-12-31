import {
  onWebBrowserOpenRequested, onWebBrowserState, type WebBrowserSnapshot,
} from "../shared/ipc";
import { QuestionBoardAPI } from "../shared/question-board";
import type { UnlistenFn } from "../shared/transport";
import { centralViewStore } from "./stores/centralView";
import { questionBoardViewStore } from "./stores/question-board-view";
import { webBrowserStore } from "./stores/webBrowser";

function applyPage(snapshot: WebBrowserSnapshot): void {
  webBrowserStore.apply(snapshot);
  questionBoardViewStore.pageChanged(snapshot);
}

/**
 * Wires the embedded web browser events for the main window.
 *
 * - `web_browser_state`: mirrors URL, title and loading into the store, also
 *   while the browser view is hidden, so the URL bar is current on reopen.
 * - `web_browser_open_requested`: an orchestrator navigated through the CLI
 *   while the view was hidden; bring the browser over the terminal pane.
 * - `question_board_view`: the question board page in that browser says which
 *   project and room it shows; a new page load forgets it.
 */
export async function wireWebBrowserListeners(): Promise<UnlistenFn[]> {
  return [
    await onWebBrowserState(applyPage),
    await onWebBrowserOpenRequested((snapshot) => {
      applyPage(snapshot);
      centralViewStore.showBrowser();
    }),
    await QuestionBoardAPI.onView((view) => questionBoardViewStore.receive(view)),
  ];
}
