import { createEffect, createRoot, createSignal } from "solid-js";
import {
  RoomStopsAPI,
  type RoomStopEntry,
  type RoomStopMark,
  type RoomStopRecord,
  type RoomStopsContent,
} from "../../shared/room-stops";
import { sessionRuntimeState } from "../../shared/session-activity";
import type { AcWorkgroup } from "../../shared/types";
import { findReplicaSession, roomCiRunning } from "../components/room-session-source";
import { projectStore } from "./project";
import { normalizeProjectPathForCompare } from "./project-refresh";
import { sessionsStore } from "./sessions";
import { tempRoomsStore } from "./temp-rooms";

export type RoomStopsStatus = "loading" | "ready" | "error";
/** A record that has a stop to show. */
export type StoppedRoom = RoomStopRecord & { entry: RoomStopEntry };
export interface LoadedRoom {
  projectPath: string;
  room: AcWorkgroup;
}

const [content, setContent] = createSignal<RoomStopsContent | null>(null);
const [failed, setFailed] = createSignal(false);
// Only the newest request may report a failure.
let lastRequest = 0;

/** The only way in for the list. Events and answers can arrive out of order. */
function receive(next: RoomStopsContent): void {
  setContent((current) => (current && next.revision < current.revision ? current : next));
}

async function load(): Promise<void> {
  const request = ++lastRequest;
  setFailed(false);
  try {
    receive(await RoomStopsAPI.list());
  } catch (error) {
    console.error("[room-stops] room_stops_list failed:", error);
    if (request === lastRequest) setFailed(true);
  }
}

/** The loaded rooms, temporary ones included, by normalized path. */
export function loadedRooms(): Map<string, LoadedRoom> {
  const rooms = new Map<string, LoadedRoom>();
  for (const project of [...projectStore.projects, ...tempRoomsStore.railProjects()]) {
    for (const room of project.workgroups) {
      const key = normalizeProjectPathForCompare(room.path);
      rooms.set(key, { projectPath: project.path, room });
    }
  }
  return rooms;
}

function hasLiveSession(room: AcWorkgroup): boolean {
  return room.agents.some((replica) => {
    const session = findReplicaSession(room, replica);
    return session !== undefined && sessionRuntimeState(session.status) !== "exited";
  });
}

function records(): RoomStopRecord[] {
  return content()?.rooms ?? [];
}

function entries(): StoppedRoom[] {
  const rooms = loadedRooms();
  return records().filter((record): record is StoppedRoom => {
    if (record.entry === null || record.working) return false;
    const room = rooms.get(normalizeProjectPathForCompare(record.path))?.room;
    return room !== undefined && !(roomCiRunning(room) && hasLiveSession(room));
  });
}

export const roomStopsStore = {
  /** Listens, then asks for the list, and asks again on every reconnection. */
  start(): () => void {
    let stopped = false;
    let unlisten: (() => void) | undefined;
    const listening = RoomStopsAPI.onChanged(receive).then(
      (off) => {
        if (stopped) off();
        else unlisten = off;
      },
      (error) => console.error("[room-stops] cannot listen for changes:", error),
    );
    const dispose = createRoot((disposeRoot) => {
      let requested: number | null = null;
      createEffect(() => {
        const generation = sessionsStore.connectionGeneration;
        if (!sessionsStore.transportConnected) {
          requested = null;
          return;
        }
        if (requested === generation) return;
        requested = generation;
        void listening.then(() => (stopped ? undefined : load()));
      });
      return disposeRoot;
    });
    return () => {
      stopped = true;
      unlisten?.();
      dispose();
    };
  },

  status(): RoomStopsStatus {
    if (content() !== null) return "ready";
    return failed() ? "error" : "loading";
  },
  reload: load,
  records,
  /** Stops of loaded rooms; one with a live session waits while its CI runs. */
  entries,
  visible: (): StoppedRoom[] => entries().filter(({ entry }) => !entry.dismissed),
  dismissed: (): StoppedRoom[] => entries().filter(({ entry }) => entry.dismissed),

  async mark(path: string, mark: RoomStopMark): Promise<void> {
    receive(await RoomStopsAPI.mark(path, mark));
  },
  /** Confirms the stop of the mark made at `markedAt`. Desktop only. */
  async settle(path: string, markedAt: number, viewed: boolean): Promise<void> {
    receive(await RoomStopsAPI.settle(path, markedAt, viewed));
  },

  resetForTests(): void {
    lastRequest += 1;
    setContent(null);
    setFailed(false);
  },
};
