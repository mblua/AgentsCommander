// Opens or reopens a room's orchestrator from outside its row. The panel that
// draws the rows registers how; whoever asks only names the room.
import { createSignal } from "solid-js";
import { launchErrorMessage } from "../shared/launch-errors";
import { toastStore } from "../shared/stores/toasts";
import type { AcWorkgroup } from "../shared/types";
import { normalizeProjectPathForCompare } from "./stores/project-refresh";

export type RoomKind = "project" | "temporary";
type OpenRoom = (room: AcWorkgroup) => Promise<void>;

const openers = new Map<RoomKind, OpenRoom>();
const [opening, setOpening] = createSignal<readonly string[]>([]);

/** Returns the function that removes this opener. */
export function registerRoomOpener(kind: RoomKind, open: OpenRoom): () => void {
  openers.set(kind, open);
  return () => {
    if (openers.get(kind) === open) openers.delete(kind);
  };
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
