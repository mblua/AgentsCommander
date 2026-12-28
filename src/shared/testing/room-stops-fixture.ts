import type {
  RoomStopEntry,
  RoomStopMark,
  RoomStopRecord,
  RoomStopsContent,
} from "../room-stops";
import type { FakeTransport } from "./fake-transport";

const MARK_PATCH: Record<RoomStopMark, Partial<RoomStopEntry>> = {
  opened: { opened: true },
  dismissed: { dismissed: true },
  restored: { dismissed: false },
};

export interface RoomStopsFixture {
  stops: Map<string, RoomStopRecord>;
  content: () => RoomStopsContent;
  stop: (path: string, minutesAgo: number, overrides?: Partial<RoomStopEntry>) => void;
  attach: (fake: FakeTransport) => void;
}

/** Pure stateful transport fixture for `room_stops_list` and `room_stops_mark`. */
export function createRoomStopsFixture(nowMs: () => number): RoomStopsFixture {
  const stops = new Map<string, RoomStopRecord>();
  let revision = 1;

  const content = (): RoomStopsContent => ({
    revision,
    rooms: [...stops.values()],
  });

  const stop = (
    path: string,
    minutesAgo: number,
    overrides: Partial<RoomStopEntry> = {},
  ): void => {
    const entry: RoomStopEntry = {
      stoppedAt: nowMs() - minutesAgo * 60_000,
      opened: false,
      dismissed: false,
      closedWhileWorking: false,
      ...overrides,
    };
    stops.set(path, { path, working: false, markedAt: 0, entry });
  };

  const attach = (fake: FakeTransport): void => {
    fake.onInvoke("room_stops_list", content);
    fake.onInvoke("room_stops_mark", ({ path, mark }) => {
      const record = stops.get(path as string);
      if (record?.entry) {
        const entry: RoomStopEntry = {
          ...record.entry,
          ...MARK_PATCH[mark as RoomStopMark],
        };
        stops.set(record.path, { ...record, entry });
        revision += 1;
      }
      return content();
    });
  };

  return { stops, content, stop, attach };
}
