// Which sidebar tab is chosen and how `Updates` is ordered. Memory only: both
// return to their defaults when the app restarts.
import { createSignal } from "solid-js";

export type SidebarView = "rooms" | "updates";

const [view, setView] = createSignal<SidebarView>("rooms");
const [newestFirst, setNewestFirst] = createSignal(false);

export const sidebarViewStore = {
  view,
  show: (next: SidebarView): void => { setView(next); },
  /** The order of `Updates`; oldest first until the user reverses it. */
  newestFirst,
  toggleOrder: (): void => { setNewestFirst((newest) => !newest); },
  resetForTests: (): void => {
    setView("rooms");
    setNewestFirst(false);
  },
};
