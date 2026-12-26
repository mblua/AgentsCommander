// The room-stops IPC contract. Mirrors `src-tauri/src/commands/room_stops.rs`.
import { transport } from "./ipc";
import type { UnlistenFn } from "./transport";

/** One stop shown to the user. Times are milliseconds since 1970. */
export interface RoomStopEntry {
  stoppedAt: number;
  opened: boolean;
  dismissed: boolean;
  closedWhileWorking: boolean;
}

export interface RoomStopRecord {
  path: string;
  /** The room worked and nobody confirmed yet that it stopped. */
  working: boolean;
  markedAt: number;
  entry: RoomStopEntry | null;
}

/** The whole list, as every command answers it and the event carries it. */
export interface RoomStopsContent {
  /** Grows with every change, also across restarts of the app. */
  revision: number;
  rooms: RoomStopRecord[];
}

export type RoomStopMark = "opened" | "dismissed" | "restored";

// Every command name is a literal: `ipc-contract.test.ts` rejects a forwarder.
export const RoomStopsAPI = {
  list: async (): Promise<RoomStopsContent> =>
    transport.invoke<RoomStopsContent>("room_stops_list"),
  mark: async (path: string, mark: RoomStopMark): Promise<RoomStopsContent> =>
    transport.invoke<RoomStopsContent>("room_stops_mark", { path, mark }),
  /** Desktop only: a browser has no such command. */
  settle: async (path: string, markedAt: number, viewed: boolean): Promise<RoomStopsContent> =>
    transport.invoke<RoomStopsContent>("room_stops_settle", { path, markedAt, viewed }),
  onChanged: async (callback: (content: RoomStopsContent) => void): Promise<UnlistenFn> =>
    transport.listen<RoomStopsContent>("room_stops_changed", callback),
};
