import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { toastStore } from "../shared/stores/toasts";
import type { AcWorkgroup } from "../shared/types";
import {
  openingRoom, openRoom, openRoomMenu, registerRoomMenu, registerRoomOpener,
} from "./room-opener";

const roomAt = (path: string): AcWorkgroup => ({ name: "room-1", path, task: null, agents: [] });
const ROOM = roomAt("C:\\Project\\.ac\\room-1");
const OTHER = roomAt("C:\\Project\\.ac\\room-2");

const toastTexts = () => toastStore.items.map((toast) => toast.message);

/** An opener that stays pending until the test ends it. */
function pendingOpener() {
  const ends: (() => void)[] = [];
  const open = vi.fn(() => new Promise<void>((resolve) => { ends.push(resolve); }));
  return { open, endAll: () => ends.forEach((end) => end()) };
}

describe("room opener", () => {
  const removers: (() => void)[] = [];
  const register = (...args: Parameters<typeof registerRoomOpener>) => {
    const remove = registerRoomOpener(...args);
    removers.push(remove);
    return remove;
  };

  beforeEach(() => {
    vi.spyOn(console, "error").mockImplementation(() => {});
    toastStore.clear();
  });
  afterEach(() => {
    removers.splice(0).forEach((remove) => remove());
    toastStore.clear();
    vi.restoreAllMocks();
  });

  it("uses the opener of the requested kind", async () => {
    const project = vi.fn(async () => {});
    const temporary = vi.fn(async () => {});
    register("project", project);
    register("temporary", temporary);
    await openRoom("temporary", ROOM);
    expect(temporary).toHaveBeenCalledExactlyOnceWith(ROOM);
    expect(project).not.toHaveBeenCalled();
  });

  it("ignores a second request while the same room is opening", async () => {
    const { open, endAll } = pendingOpener();
    register("project", open);
    const first = openRoom("project", ROOM);
    // The same folder, written another way.
    await openRoom("project", roomAt("C:/Project/.ac/room-1/"));
    expect(open).toHaveBeenCalledTimes(1);
    endAll();
    await first;
    const again = openRoom("project", ROOM);
    expect(open).toHaveBeenCalledTimes(2);
    endAll();
    await again;
  });

  it("says which rooms are opening, and lets two different rooms overlap", async () => {
    const { open, endAll } = pendingOpener();
    register("project", open);
    expect(openingRoom()).toEqual([]);
    const both = [openRoom("project", ROOM), openRoom("project", OTHER)];
    expect(open).toHaveBeenCalledTimes(2);
    expect(openingRoom()).toEqual(["c:/project/.ac/room-1", "c:/project/.ac/room-2"]);
    endAll();
    await Promise.all(both);
    expect(openingRoom()).toEqual([]);
  });

  it("shows a toast when opening fails, and allows another try", async () => {
    const open = vi.fn(async () => { throw new Error("no PTY left"); });
    register("project", open);
    await openRoom("project", ROOM);
    expect(toastTexts()).toEqual(["no PTY left"]);
    expect(openingRoom()).toEqual([]);
    await openRoom("project", ROOM);
    expect(open).toHaveBeenCalledTimes(2);
  });

  it("shows a toast once the opener is removed", async () => {
    const open = vi.fn(async () => {});
    register("project", open)();
    await openRoom("project", ROOM);
    expect(open).not.toHaveBeenCalled();
    expect(toastTexts()).toEqual(["Cannot open room-1: its list is not loaded."]);
  });

  it("keeps the newer opener when an older one is removed", async () => {
    const removeOlder = register("project", async () => {});
    const newer = vi.fn(async () => {});
    register("project", newer);
    removeOlder();
    await openRoom("project", ROOM);
    expect(newer).toHaveBeenCalledTimes(1);
  });
});

describe("room menu", () => {
  const FOO = "C:/Foo";
  const BAR = "C:/Bar";
  const event = {} as MouseEvent;
  const removers: (() => void)[] = [];
  const register = (projectPath: string) => {
    const open = vi.fn();
    const remove = registerRoomMenu(projectPath, open);
    removers.push(remove);
    return { open, remove };
  };
  afterEach(() => removers.splice(0).forEach((remove) => remove()));

  it("opens the menu of the requested project, before it returns", () => {
    const foo = register(FOO);
    const bar = register(BAR);
    openRoomMenu(BAR, event, ROOM);
    expect(bar.open).toHaveBeenCalledExactlyOnceWith(event, ROOM);
    expect(foo.open).not.toHaveBeenCalled();
  });

  it("does nothing without a registered menu", () => {
    const foo = register(FOO);
    openRoomMenu(BAR, event, ROOM);
    foo.remove();
    openRoomMenu(FOO, event, ROOM);
    expect(foo.open).not.toHaveBeenCalled();
  });

  it("keeps the newer menu when an older one is removed", () => {
    const older = register(FOO);
    const newer = register(FOO);
    older.remove();
    openRoomMenu(FOO, event, ROOM);
    expect(newer.open).toHaveBeenCalledTimes(1);
    expect(older.open).not.toHaveBeenCalled();
  });
});
