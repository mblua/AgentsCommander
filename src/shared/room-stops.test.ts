import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import "./testing/closed-websocket";
import { __setTransportForTests } from "./ipc";
import { RoomStopsAPI, type RoomStopsContent } from "./room-stops";
import { FakeTransport } from "./testing/fake-transport";

const CONTENT: RoomStopsContent = {
  revision: 7,
  rooms: [{ path: "/p/.ac/room-1", working: true, markedAt: 1_000, entry: null }],
};

describe("RoomStopsAPI", () => {
  let fake: FakeTransport;
  let restore: () => void;
  beforeEach(() => {
    fake = new FakeTransport();
    restore = __setTransportForTests(fake);
  });
  afterEach(() => restore());

  it("sends each command with the argument names of the backend", async () => {
    for (const cmd of ["room_stops_list", "room_stops_mark", "room_stops_settle"]) {
      fake.resolve(cmd, CONTENT);
    }
    expect(await RoomStopsAPI.list()).toEqual(CONTENT);
    expect(await RoomStopsAPI.mark("/p/.ac/room-1", "dismissed")).toEqual(CONTENT);
    expect(await RoomStopsAPI.settle("/p/.ac/room-1", 1_000, true)).toEqual(CONTENT);
    expect(fake.calls).toEqual([
      { cmd: "room_stops_list", args: {} },
      { cmd: "room_stops_mark", args: { path: "/p/.ac/room-1", mark: "dismissed" } },
      {
        cmd: "room_stops_settle",
        args: { path: "/p/.ac/room-1", markedAt: 1_000, viewed: true },
      },
    ]);
  });

  it("delivers the event until it is told to stop", async () => {
    const callback = vi.fn();
    const off = await RoomStopsAPI.onChanged(callback);
    fake.emitFromBackend("room_stops_changed", CONTENT);
    off();
    fake.emitFromBackend("room_stops_changed", { ...CONTENT, revision: 8 });
    expect(callback.mock.calls).toEqual([[CONTENT]]);
  });
});
