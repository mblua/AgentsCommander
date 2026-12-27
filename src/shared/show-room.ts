// The TASK panel asks the sidebar of the main window to show a room.
import { transport, WindowAPI } from "./ipc";

const EVENT = "show_room_requested";
type ShowRoom = (workingDirectory: string) => void;

const sidebars = new Set<ShowRoom>();

/** A detached window has no sidebar: it brings the main window forward and asks there. */
export async function requestShowRoom(workingDirectory: string, detached: boolean): Promise<void> {
  if (!detached) {
    for (const show of sidebars) show(workingDirectory);
    return;
  }
  await WindowAPI.focusMain();
  await transport.emit(EVENT, { workingDirectory });
}

/** Returns the function that stops answering. The own window works even if `listen` fails. */
export function onShowRoomRequested(show: ShowRoom): () => void {
  sidebars.add(show);
  const listening = transport.listen<{ workingDirectory?: unknown } | null>(EVENT, (request) => {
    if (typeof request?.workingDirectory === "string") show(request.workingDirectory);
  });
  listening.catch((error) => console.error("[show-room] cannot listen:", error));
  return () => {
    sidebars.delete(show);
    void listening.then((stop) => stop(), () => {});
  };
}
