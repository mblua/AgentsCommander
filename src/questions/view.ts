// Question board page (#6158): what the page URL asks for. No DOM, no IPC.

export interface PageView {
  /** The project, and maybe room ("" = all), this opening is on; null when no project comes. */
  focused: { project: string; room: string } | null;
  /** The page runs in the app's browser and tells the app which room it shows. */
  inApp: boolean;
}

export function parsePageView(search: string): PageView {
  const params = new URLSearchParams(search);
  const project = params.get("project");
  const room = params.get("room") ?? "";
  return {
    focused: project ? { project, room } : null,
    inApp: params.get("view") === "app",
  };
}
