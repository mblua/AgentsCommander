// Question board page (#6158): what the page URL asks for. No DOM, no IPC.

export interface PageView {
  /** The room this opening is focused on; null when the URL does not name both. */
  focused: { project: string; room: string } | null;
  /** The page runs in the app's browser and tells the app which room it shows. */
  inApp: boolean;
}

export function parsePageView(search: string): PageView {
  const params = new URLSearchParams(search);
  const project = params.get("project");
  const room = params.get("room");
  return {
    focused: project && room ? { project, room } : null,
    inApp: params.get("view") === "app",
  };
}
