// @vitest-environment jsdom
import { createSignal } from "solid-js";
import { render } from "solid-js/web";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { projectColorStyle } from "../../shared/project-color";
import { TEMP_ROOMS_GROUPS_KEY } from "../../shared/temp-rooms";
import { click, input } from "../../shared/testing/ui-harness";

const clockControl = vi.hoisted(() => ({
  setNow: (_ms: number): void => {},
  getNow: (): number => Date.now(),
}));

vi.mock("../../sidebar/stores/clock", async () => {
  const solid = await import("solid-js");
  const [now, setNow] = solid.createSignal(Date.now());
  clockControl.setNow = setNow;
  clockControl.getNow = now;
  return {
    clockStore: {
      get nowMs(): number {
        return now();
      },
    },
  };
});

import MobileRoomsView, { type MobileRoomsProjectOption } from "./MobileRoomsView";
import {
  DEFAULT_MOBILE_ROOMS_FILTER,
  EXITED_PREVIEW_TEXT,
  ROOT_AGENT_ROW_KEY,
  roomShortTag,
  type MobileRoomRow,
  type MobileRoomsFilterState,
} from "./rooms-model";

const PROJ_A = "/home/user/alpha";
const PROJ_B = "/home/user/beta";

const PROJECTS: MobileRoomsProjectOption[] = [
  { key: PROJ_A, name: "Alpha", color: "indigo" },
  { key: PROJ_B, name: "Beta", color: "teal" },
];

function makeRow(overrides: Partial<MobileRoomRow> = {}): MobileRoomRow {
  return {
    key: `${PROJ_A}/.ac/room-1-dev`,
    isRootAgent: false,
    isTempRoom: false,
    title: "Mobile Rooms UI",
    roomName: "room-1-dev",
    roomTag: roomShortTag("room-1-dev"),
    roomPath: `${PROJ_A}/.ac/room-1-dev`,
    orchestratorPath: `${PROJ_A}/.ac/room-1-dev/__agent_lead`,
    orchestratorName: "lead",
    projectKey: PROJ_A,
    projectName: "Alpha",
    projectColor: "indigo",
    status: "running",
    session: null,
    sessionId: "sess-1",
    activityAtMs: clockControl.getNow() - 120_000,
    contextPercent: 82,
    pendingQuestions: 0,
    hasBlockingQuestion: false,
    hasBlockedMenu: false,
    hasRaisedHand: false,
    preview: "Implementing P05",
    activeWorkers: ["dev-ui", "dev-rust"],
    agentLabel: "Codex",
    profileBadge: "A",
    telegramBotLabel: "OpsBot",
    telegramBotColor: "#22c55e",
    room: null,
    orchestratorReplica: null,
    ...overrides,
  };
}

function makeRootDormantRow(): MobileRoomRow {
  return makeRow({
    key: ROOT_AGENT_ROW_KEY,
    isRootAgent: true,
    title: "Root Agent",
    roomName: "Root Agent",
    roomTag: "Root Agent",
    roomPath: null,
    orchestratorPath: null,
    orchestratorName: "Root Agent",
    projectKey: null,
    projectName: null,
    projectColor: null,
    status: "exited",
    session: null,
    sessionId: null,
    activityAtMs: null,
    contextPercent: null,
    preview: EXITED_PREVIEW_TEXT,
    activeWorkers: [],
    agentLabel: null,
    profileBadge: null,
    telegramBotLabel: null,
    telegramBotColor: null,
  });
}

function mountView(opts: {
  rows: MobileRoomRow[];
  initialFilter?: MobileRoomsFilterState;
  projects?: MobileRoomsProjectOption[];
  hasTempRooms?: boolean;
  ready?: boolean;
  onOpenRoom?: (row: MobileRoomRow) => void;
}) {
  const root = document.createElement("div");
  document.body.appendChild(root);
  const onOpenRoom = opts.onOpenRoom ?? vi.fn();
  const [filter, setFilter] = createSignal<MobileRoomsFilterState>(
    opts.initialFilter ?? { ...DEFAULT_MOBILE_ROOMS_FILTER },
  );
  const dispose = render(
    () => (
      <MobileRoomsView
        rows={opts.rows}
        filter={filter()}
        onFilterChange={setFilter}
        projects={opts.projects ?? PROJECTS}
        hasTempRooms={opts.hasTempRooms ?? true}
        ready={opts.ready ?? true}
        onOpenRoom={onOpenRoom}
      />
    ),
    root,
  );
  return {
    root,
    filter,
    setFilter,
    onOpenRoom,
    cleanup: () => {
      dispose();
      root.remove();
    },
  };
}

describe("MobileRoomsView", () => {
  let activeCleanup: (() => void) | null = null;

  beforeEach(() => {
    activeCleanup = null;
    clockControl.setNow(Date.parse("2026-12-28T15:00:00.000Z"));
  });

  afterEach(() => {
    activeCleanup?.();
    activeCleanup = null;
    document.body.replaceChildren();
  });

  it("renders collapsed filter bar by default and expands to reveal full controls", () => {
    const liveRow = makeRow();
    const pendingRow = makeRow({
      key: `${PROJ_B}/.ac/wg-5-legacy`,
      title: "Needs review",
      roomName: "wg-5-legacy",
      roomTag: roomShortTag("wg-5-legacy"),
      projectKey: PROJ_B,
      projectName: "Beta",
      projectColor: "teal",
      status: "needs-you",
      contextPercent: null,
      pendingQuestions: 3,
      preview: "Approve schema?",
      activeWorkers: [],
      telegramBotLabel: null,
    });
    const dormantRoot = makeRootDormantRow();
    const exitedRoom = makeRow({
      key: `${PROJ_A}/.ac/room-9-done`,
      title: "Closed room",
      roomName: "room-9-done",
      roomTag: "room-9",
      status: "exited",
      sessionId: null,
      contextPercent: null,
      preview: EXITED_PREVIEW_TEXT,
    });

    const mounted = mountView({
      rows: [pendingRow, liveRow, dormantRoot, exitedRoom],
    });
    activeCleanup = mounted.cleanup;

    // Collapsed by default: active pills ("Hide exited") + Expand button; panel hidden.
    const toggle = mounted.root.querySelector(
      '[data-ac-testid="mobile.rooms.filtersToggle"]',
    ) as HTMLButtonElement;
    expect(toggle.textContent?.trim()).toBe("Expand");
    expect(toggle.getAttribute("aria-expanded")).toBe("false");
    expect(mounted.root.querySelector('[data-ac-testid="mobile.rooms.filtersPanel"]')).toBeNull();
    const pills = Array.from(mounted.root.querySelectorAll(".mr-filter-pill")).map((el) =>
      el.textContent?.trim(),
    );
    expect(pills).toContain("Hide exited");

    // Only 2 live rows visible while hideExited is ON; zero WG- text anywhere.
    expect(mounted.root.querySelectorAll("ul.mr-list > li > button.mr-row")).toHaveLength(2);
    expect(mounted.root.textContent ?? "").not.toMatch(/\bwg-/i);

    // High context chip + null context chip + metadata pills rendered accurately.
    const ctxChips = Array.from(mounted.root.querySelectorAll(".mr-chip-ctx"));
    expect(ctxChips[0]?.textContent?.trim()).toBe("CTX --%");
    expect(ctxChips[0]?.classList.contains("mr-chip-ctx-high")).toBe(false);
    expect(ctxChips[1]?.textContent?.trim()).toBe("CTX 82%");
    expect(ctxChips[1]?.classList.contains("mr-chip-ctx-high")).toBe(true);
    expect(mounted.root.querySelector(".mr-pending-badge")?.textContent?.trim()).toBe("3");
    expect(mounted.root.querySelector(".mr-pill-workers")?.textContent?.trim()).toBe(
      "Workers: dev-ui, dev-rust",
    );
    expect(mounted.root.querySelector(".mr-pill-agent")?.textContent?.trim()).toBe("Codex · A");
    expect(mounted.root.querySelector(".mr-pill-telegram")?.textContent?.trim()).toBe(
      "Telegram: OpsBot",
    );

    // Status dots reflect needs-you (pending), running, waiting, and exited accurately.
    expect(mounted.root.querySelector(".mr-dot-pending")).not.toBeNull();
    expect(mounted.root.querySelector(".mr-dot-running")).not.toBeNull();

    // Expand filter panel.
    click(toggle);
    expect(toggle.textContent?.trim()).toBe("Collapse");
    expect(toggle.getAttribute("aria-expanded")).toBe("true");
    const panel = mounted.root.querySelector('[data-ac-testid="mobile.rooms.filtersPanel"]');
    expect(panel).not.toBeNull();
    expect(panel?.textContent).toContain("Hide exited orchestrators (2 hidden)");

    // While hideExited is true: "Active" chip shown, "Exited" chip absent.
    const statusAll = mounted.root.querySelector(
      '[data-ac-testid="mobile.rooms.statusAll"]',
    ) as HTMLButtonElement;
    expect(statusAll.textContent?.trim()).toBe("Active");
    expect(mounted.root.querySelector('[data-ac-testid="mobile.rooms.status.exited"]')).toBeNull();

    // Colored project chips use real projectColorStyle + Temp Rooms chip present.
    const projectChips = Array.from(
      mounted.root.querySelectorAll('[data-ac-testid="mobile.rooms.projectChip"]'),
    ) as HTMLButtonElement[];
    expect(projectChips.map((el) => el.textContent?.trim())).toEqual(["Alpha", "Beta"]);
    const indigoStyle = projectColorStyle("indigo")!;
    expect(projectChips[0]!.style.background).toBeTruthy();
    expect(projectChips[0]!.style.color).toBe(
      indigoStyle.color === "#fff" ? "rgb(255, 255, 255)" : "rgb(0, 0, 0)",
    );
    expect(
      mounted.root.querySelector('[data-ac-testid="mobile.rooms.tempRoomsChip"]')?.textContent,
    ).toBe("Temp Rooms");

    // Uncheck hideExited: switches Active -> All, reveals Exited chip & dormant Root Agent.
    const hideToggle = mounted.root.querySelector(
      '[data-ac-testid="mobile.rooms.hideExitedToggle"]',
    ) as HTMLInputElement;
    hideToggle.checked = false;
    hideToggle.dispatchEvent(new Event("change", { bubbles: true }));

    expect(statusAll.textContent?.trim()).toBe("All");
    const exitedChip = mounted.root.querySelector(
      '[data-ac-testid="mobile.rooms.status.exited"]',
    ) as HTMLButtonElement;
    expect(exitedChip).not.toBeNull();
    expect(mounted.root.querySelectorAll(".mr-row")).toHaveLength(4);
    expect(mounted.root.querySelector(".mr-dot-exited")).not.toBeNull();

    // Dormant Root Agent omits project chip.
    const rootRowEl = mounted.root.querySelector(
      `[data-room-key="${ROOT_AGENT_ROW_KEY}"]`,
    ) as HTMLButtonElement;
    expect(rootRowEl).not.toBeNull();
    expect(rootRowEl.querySelector(".mr-chip-project")).toBeNull();
    expect(rootRowEl.querySelector(".mr-chip-room")).toBeNull();

    // Select Exited chip then re-enable hideExited -> strips "exited" from filter.statuses.
    click(exitedChip);
    expect(mounted.filter().statuses).toEqual(["exited"]);
    expect(mounted.root.querySelectorAll(".mr-row")).toHaveLength(2);
    hideToggle.checked = true;
    hideToggle.dispatchEvent(new Event("change", { bubbles: true }));
    expect(mounted.filter().hideExited).toBe(true);
    expect(mounted.filter().statuses).toEqual([]);
  });

  it("supports combinable search/project/status filters, Clear filters, and tapping rows", () => {
    const onOpenRoom = vi.fn();
    const liveRow = makeRow({ title: "Auth migration" });
    const tempRow = makeRow({
      key: "/tmp/temp-room-tr2",
      isTempRoom: true,
      title: "Quick spike",
      roomName: "temp-room-tr2",
      roomTag: "temp-room-tr2",
      projectKey: TEMP_ROOMS_GROUPS_KEY,
      projectName: "Temp Rooms",
      projectColor: null,
      status: "waiting",
      preview: "Waiting on user",
    });
    const dormantRoot = makeRootDormantRow();

    const mounted = mountView({
      rows: [liveRow, tempRow, dormantRoot],
      initialFilter: { ...DEFAULT_MOBILE_ROOMS_FILTER, hideExited: false },
      onOpenRoom,
    });
    activeCleanup = mounted.cleanup;

    expect(mounted.root.querySelector(".mr-dot-waiting")).not.toBeNull();

    // Tapping a live row and an exited row passes the exact MobileRoomRow object.
    const liveEl = mounted.root.querySelector(`[data-room-key="${liveRow.key}"]`)!;
    const rootEl = mounted.root.querySelector(`[data-room-key="${ROOT_AGENT_ROW_KEY}"]`)!;
    click(liveEl);
    click(rootEl);
    expect(onOpenRoom).toHaveBeenCalledTimes(2);
    expect(onOpenRoom).toHaveBeenNthCalledWith(1, liveRow);
    expect(onOpenRoom).toHaveBeenNthCalledWith(2, dormantRoot);

    // Expand and filter by Temp Rooms + search mismatch -> Clear filters recovers list.
    click(mounted.root.querySelector('[data-ac-testid="mobile.rooms.filtersToggle"]')!);
    click(mounted.root.querySelector('[data-ac-testid="mobile.rooms.tempRoomsChip"]')!);
    expect(mounted.root.querySelectorAll(".mr-row")).toHaveLength(1);
    expect(mounted.root.querySelector(".mr-title")?.textContent).toBe("Quick spike");

    const search = mounted.root.querySelector(
      '[data-ac-testid="mobile.rooms.search"]',
    ) as HTMLInputElement;
    input(search, "nonexistent-needle");
    expect(mounted.root.querySelectorAll(".mr-row")).toHaveLength(0);
    const clearBtn = mounted.root.querySelector(
      '[data-ac-testid="mobile.rooms.clearFilters"]',
    ) as HTMLButtonElement;
    expect(clearBtn).not.toBeNull();
    click(clearBtn);
    expect(mounted.root.querySelectorAll(".mr-row")).toHaveLength(2);
  });

  it("updates .mr-time reactively when clockStore.nowMs advances", () => {
    const startMs = Date.parse("2026-12-28T15:00:00.000Z");
    clockControl.setNow(startMs);
    const row = makeRow({ activityAtMs: startMs - 50_000 });
    const mounted = mountView({ rows: [row], hasTempRooms: false });
    activeCleanup = mounted.cleanup;

    const timeEl = () =>
      mounted.root.querySelector('[data-ac-testid="mobile.rooms.rowTime"]')?.textContent?.trim();
    expect(timeEl()).toBe("now");

    // Advance clockStore.nowMs without changing Date.now() or row props -> proves reactivity.
    clockControl.setNow(startMs + 30_000);
    expect(timeEl()).toBe("1m");

    clockControl.setNow(startMs + 2 * 3_600_000 + 50_000);
    expect(timeEl()).toBe("2h");

    clockControl.setNow(startMs + 3 * 86_400_000 + 50_000);
    expect(timeEl()).toBe("3d");
  });
});
