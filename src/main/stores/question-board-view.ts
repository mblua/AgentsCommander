import { createSignal } from "solid-js";
import type { WebBrowserSnapshot } from "../../shared/ipc";
import type { QuestionBoardView } from "../../shared/question-board";
import { centralViewStore } from "./centralView";
import { webBrowserStore } from "./webBrowser";

type PageLoad = Pick<WebBrowserSnapshot, "url" | "loading">;

const NO_PAGE: PageLoad = { url: "", loading: false };

// Last filters the question board page reported from the embedded web browser.
const [view, setView] = createSignal<QuestionBoardView | null>(null);
let page = NO_PAGE;

function isQuestionBoard(url: string): boolean {
  try {
    return new URL(url).searchParams.get("window") === "questions";
  } catch {
    return false;
  }
}

export const questionBoardViewStore = {
  receive(next: QuestionBoardView) {
    setView(next);
  },

  // Only the start of a load forgets the report. The page can report before its own load
  // ends, and a title or visibility change repeats `loading` for the same page.
  pageChanged({ url, loading }: PageLoad) {
    if (loading && (!page.loading || url !== page.url)) setView(null);
    page = { url, loading };
  },

  /** True while the central view shows the question board filtered on this room. */
  shows(project: string, room: string): boolean {
    const current = view();
    return centralViewStore.isBrowser && isQuestionBoard(webBrowserStore.url) &&
      current?.project === project && current.room === room;
  },
};

export function __resetQuestionBoardViewStoreForTests() {
  if (import.meta.env.MODE !== "test") return;
  setView(null);
  page = NO_PAGE;
}
