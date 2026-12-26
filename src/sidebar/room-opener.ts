// Opens or reopens a room's orchestrator, or shows the menu of its row, from outside that
// row. The panel that draws the rows registers how; whoever asks only names the room.
import { createSignal } from "solid-js";
import { launchErrorMessage } from "../shared/launch-errors";
import { toastStore } from "../shared/stores/toasts";
import type { AcWorkgroup } from "../shared/types";
import { normalizeProjectPathForCompare } from "./stores/project-refresh";

export type RoomKind = "project" | "temporary";
type OpenRoom = (room: AcWorkgroup) => Promise<void>;

type ShowRoomMenu = (event: MouseEvent, room: AcWorkgroup) => void;

const openers = new Map<RoomKind, OpenRoom>();
const menus = new Map<string, ShowRoomMenu>();
const [opening, setOpening] = createSignal<readonly string[]>([]);

/** Returns the function that removes this opener. */
export function registerRoomOpener(kind: RoomKind, open: OpenRoom): () => void {
  openers.set(kind, open);
  return () => {
    if (openers.get(kind) === open) openers.delete(kind);
  };
}

/** Each project has its own row menu. Returns the function that removes this one. */
export function registerRoomMenu(projectPath: string, show: ShowRoomMenu): () => void {
  menus.set(projectPath, show);
  return () => {
    if (menus.get(projectPath) === show) menus.delete(projectPath);
  };
}

/** Call it inside the handler of `event`: the menu marks its `currentTarget`. */
export function showRoomMenu(projectPath: string, event: MouseEvent, room: AcWorkgroup): void {
  const show = menus.get(projectPath);
  if (!show) return;
  // Every open menu closes when a right click reaches the window. `show` stops this one, and
  // closes only the menus of its own list.
  window.dispatchEvent(new MouseEvent("contextmenu"));
  show(event, room);
}

/** Normalized paths of the rooms being opened: two different rooms can overlap. */
export const openingRoom = opening;

/** Never rejects: a failure shows a toast. Ignored while the same room is opening. */
export async function openRoom(kind: RoomKind, room: AcWorkgroup): Promise<void> {
  const path = normalizeProjectPathForCompare(room.path);
  if (opening().includes(path)) return;
  setOpening((paths) => [...paths, path]);
  try {
    const open = openers.get(kind);
    if (!open) throw new Error(`Cannot open ${room.name}: its list is not loaded.`);
    await open(room);
  } catch (error) {
    console.error("[room-opener] failed to open the room:", error);
    toastStore.error(launchErrorMessage(error));
  } finally {
    setOpening((paths) => paths.filter((other) => other !== path));
  }
}
