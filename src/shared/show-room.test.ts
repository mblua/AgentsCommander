import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { __setTransportForTests } from "./ipc";
import { onShowRoomRequested, requestShowRoom } from "./show-room";
import { FakeTransport } from "./testing/fake-transport";

const CWD = "C:/Project/.ac/room-1/__agent_dev";
let fake: FakeTransport;
let restore: () => void;

beforeEach(() => {
  fake = new FakeTransport();
  restore = __setTransportForTests(fake);
});
afterEach(() => restore());

describe("show room request", () => {
  it("stays in its own window when that window has the sidebar", async () => {
    const show = vi.fn();
    const stop = onShowRoomRequested(show);
    await requestShowRoom(CWD, false);
    expect(show.mock.calls).toEqual([[CWD]]);
    expect(fake.calls).toEqual([]);
    stop();
    await requestShowRoom(CWD, false);
    expect(show).toHaveBeenCalledTimes(1);
  });

  it("works in its own window even if it cannot listen to the others", async () => {
    const error = vi.spyOn(console, "error").mockImplementation(() => {});
    vi.spyOn(fake, "listen").mockRejectedValue("no events");
    const show = vi.fn();
    const stop = onShowRoomRequested(show);
    await vi.waitFor(() => expect(error).toHaveBeenCalledTimes(1));
    await requestShowRoom(CWD, false);
    expect(show.mock.calls).toEqual([[CWD]]);
    stop();
    error.mockRestore();
  });

  it("brings the main window forward, then asks it, from a detached window", async () => {
    fake.resolve("focus_main_window", null);
    await requestShowRoom(CWD, true);
    expect(fake.calls).toEqual([
      { cmd: "focus_main_window", args: {} },
      {
        cmd: "broadcast_event",
        args: { event: "show_room_requested", payload: { workingDirectory: CWD } },
      },
    ]);
  });

  it("passes on the folder another window asked for, and nothing malformed", async () => {
    const show = vi.fn();
    const stop = onShowRoomRequested(show);
    for (const payload of [null, {}, { workingDirectory: 7 }, { workingDirectory: CWD }]) {
      fake.emitFromBackend("show_room_requested", payload);
    }
    expect(show.mock.calls).toEqual([[CWD]]);
    stop();
    await Promise.resolve();
    fake.emitFromBackend("show_room_requested", { workingDirectory: CWD });
    expect(show).toHaveBeenCalledTimes(1);
  });
});
