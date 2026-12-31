import { createEffect, createRoot, untrack } from "solid-js";
import { centralViewStore } from "../../main/stores/centralView";
import { homeStore } from "../../main/stores/home";
import { isTauri } from "../../shared/platform";
import { settingsStore } from "../../shared/stores/settings";
import type { AcWorkgroup } from "../../shared/types";
import { findReplicaSession } from "../components/room-session-source";
import { normalizeProjectPathForCompare } from "./project-refresh";
import { confirmedRoomIsActive } from "./room-activity";
import { loadedRooms, roomStopsStore } from "./room-stops";
import { sessionsStore } from "./sessions";
import { osFocused } from "./team-idle-watcher";

const ROOM_IDLE_CONFIRMATION_SECONDS_DEFAULT = 15;
/** Waits between attempts to confirm one stop; the last one repeats. */
const RETRY_DELAYS_MS = [5_000, 10_000, 20_000, 40_000, 60_000] as const;

/** One stop on its way to being confirmed. */
type Wait = {
  path: string;
  markedAt: number;
  attempts: number;
  timer: ReturnType<typeof setTimeout> | null;
};

/** The user is looking at the terminal of `room`. */
function roomIsViewed(room: AcWorkgroup): boolean {
  const activeId = sessionsStore.activeId;
  if (!osFocused() || activeId === null) return false;
  if (centralViewStore.view !== "terminal" || homeStore.visible) return false;
  return room.agents.some((replica) => findReplicaSession(room, replica)?.id === activeId);
}

// The mark can arrive before the busy edge, so a room that looks quiet still waits. A clock
// that moved back never makes the wait longer than the setting.
function firstDelayMs(markedAt: number): number {
  const seconds =
    settingsStore.current?.roomIdleConfirmationSeconds ?? ROOM_IDLE_CONFIRMATION_SECONDS_DEFAULT;
  return Math.min(markedAt + seconds * 1000 - Date.now(), seconds * 1000);
}

/** Confirms the stops the backend is waiting for and marks as opened the ones the user
 *  looks at. Start it once the first session list is applied: before that, every room looks
 *  as if it had no sessions. Does nothing in a browser. */
export function startRoomStopsRecorder(): () => void {
  if (!isTauri) return () => {};
  const waits = new Map<string, Wait>();
  const opening = new Set<string>();

  const cancel = (key: string, wait: Wait): void => {
    if (wait.timer !== null) clearTimeout(wait.timer);
    waits.delete(key);
  };

  const schedule = (key: string, wait: Wait, delayMs: number): void => {
    if (delayMs <= 0) {
      void settle(key, wait);
      return;
    }
    wait.timer = setTimeout(() => void settle(key, wait), delayMs);
  };

  const settle = async (key: string, wait: Wait): Promise<void> => {
    wait.timer = null;
    const room = loadedRooms().get(key)?.room;
    try {
      const viewed = room !== undefined && roomIsViewed(room);
      await roomStopsStore.settle(wait.path, wait.markedAt, viewed);
    } catch (error) {
      console.error("[room-stops] room_stops_settle failed:", error);
    }
    // The effect below drops the wait as soon as it is no longer needed, also while the
    // answer travels. If it is still here, the stop is not confirmed.
    if (waits.get(key) !== wait) return;
    const delay = RETRY_DELAYS_MS[Math.min(wait.attempts, RETRY_DELAYS_MS.length - 1)];
    wait.attempts += 1;
    schedule(key, wait, delay ?? 0);
  };

  const followWorkingRooms = (): void => {
    const rooms = loadedRooms();
    const quiet = new Map<string, { path: string; markedAt: number }>();
    for (const { path, working, markedAt } of roomStopsStore.records()) {
      const key = normalizeProjectPathForCompare(path);
      const loaded = working ? rooms.get(key) : undefined;
      if (!loaded || confirmedRoomIsActive(loaded.projectPath, loaded.room)) continue;
      quiet.set(key, { path, markedAt });
    }
    untrack(() => {
      for (const [key, wait] of waits) {
        if (quiet.get(key)?.markedAt !== wait.markedAt) cancel(key, wait);
      }
      for (const [key, { path, markedAt }] of quiet) {
        if (waits.has(key)) continue;
        const wait: Wait = { path, markedAt, attempts: 0, timer: null };
        waits.set(key, wait);
        schedule(key, wait, firstDelayMs(markedAt));
      }
    });
  };

  const markOpened = async (path: string, stop: string): Promise<void> => {
    opening.add(stop);
    try {
      await roomStopsStore.mark(path, "opened");
    } catch (error) {
      console.error("[room-stops] room_stops_mark failed:", error);
    } finally {
      opening.delete(stop);
    }
  };

  const openViewedEntries = (): void => {
    const rooms = loadedRooms();
    for (const { path, entry } of roomStopsStore.visible()) {
      const key = normalizeProjectPathForCompare(path);
      const room = rooms.get(key)?.room;
      if (entry.opened || !room || !roomIsViewed(room)) continue;
      const stop = `${key}|${entry.stoppedAt}`;
      if (!opening.has(stop)) void untrack(() => markOpened(path, stop));
    }
  };

  const dispose = createRoot((disposeRoot) => {
    createEffect(followWorkingRooms);
    createEffect(openViewedEntries);
    return disposeRoot;
  });
  return () => {
    dispose();
    for (const [key, wait] of waits) cancel(key, wait);
  };
}
