// Opens or reopens a room's orchestrator, or shows the menu of its row, from outside
// that row. The panel that draws the rows registers how; whoever asks only names the room.
import { createSignal } from "solid-js";
import { launchErrorMessage } from "../shared/launch-errors";
import { toastStore } from "../shared/stores/toasts";
import type { AcWorkgroup } from "../shared/types";
import { normalizeProjectPathForCompare } from "./stores/project-refresh";

export type RoomKind = "project" | "temporary";
type OpenRoom = (room: AcWorkgroup) => Promise<void>;
type OpenRoomMenu = (event: MouseEvent, room: AcWorkgroup) => void;

const openers = new Map<RoomKind, OpenRoom>();
const menus = new Map<string, OpenRoomMenu>();
const [opening, setOpening] = createSignal<readonly string[]>([]);

/** Returns the function that removes `open`, but not a newer one under the same key. */
function register<Key, Open>(registry: Map<Key, Open>, key: Key, open: Open): () => void {
  registry.set(key, open);
  return () => {
    if (registry.get(key) === open) registry.delete(key);
  };
}

/** Returns the function that removes this opener. */
export function registerRoomOpener(kind: RoomKind, open: OpenRoom): () => void {
  return register(openers, kind, open);
}

/** Each project has its own menu; the temporary rooms share `TEMP_ROOMS_GROUPS_KEY`.
 * Returns the function that removes this menu. */
export function registerRoomMenu(projectPath: string, open: OpenRoomMenu): () => void {
  return register(menus, projectPath, open);
}

/** Call it inside the event handler: the menu belongs to `event.currentTarget`, which is
 * lost afterwards. Without a registered menu it does nothing. */
export function openRoomMenu(projectPath: string, event: MouseEvent, room: AcWorkgroup): void {
  menus.get(projectPath)?.(event, room);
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
