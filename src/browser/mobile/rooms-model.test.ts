// @vitest-environment jsdom
import { afterEach, describe, expect, it } from "vitest";
import { TEMP_ROOMS_GROUPS_KEY, type TempRoomInfo } from "../../shared/temp-rooms";
import { session } from "../../shared/testing/ui-harness";
import type { AcWorkgroup, BridgeInfo, TaskSnapshot } from "../../shared/types";
import { roomKey } from "../../sidebar/components/ReplicaBadges";
import type { ProjectState } from "../../sidebar/stores/project-merge";
import { replicaVolatileStore } from "../../sidebar/stores/replica-volatile";
import {
  buildMobileRoomRows,
  countHiddenExitedRooms,
  DEFAULT_MOBILE_ROOMS_FILTER,
  EXITED_PREVIEW_TEXT,
  filterMobileRoomRows,
  formatMobileRoomTime,
  ROOT_AGENT_ROW_KEY,
  roomAvatarLabel,
  roomShortTag,
  withHideExited,
  type BuildMobileRoomRowsInput,
  type MobileRoomQuestionSummary,
} from "./rooms-model";

const PROJ_A = "/home/user/repo-alpha";
const PROJ_B = "/home/user/repo-beta";

function makeRoom(
  projectPath: string,
  name: string,
  overrides: Partial<AcWorkgroup> = {},
): AcWorkgroup {
  const roomPath = `${projectPath}/.ac/${name}`;
  return {
    name,
    path: roomPath,
    task: null,
    taskTitle: null,
    agents: [
      {
        name: "lead",
        path: `${roomPath}/__agent_lead`,
        repoPaths: [],
        isCoordinator: true,
      },
    ],
    ...overrides,
  };
}

function makeProject(
  path: string,
  folderName: string,
  workgroups: AcWorkgroup[],
): ProjectState {
  return {
    path,
    folderName,
    workgroups,
    agents: [],
    teams: [],
    loops: [],
    contextTemplateUpdates: [],
  };
}

function makeSnapshot(
  workgroupRoot: string,
  overrides: Partial<TaskSnapshot> = {},
): TaskSnapshot {
  return {
    workgroupRoot,
    task: null,
    taskTitle: null,
    description: "",
    status: null,
    revision: "1",
    statusRecord: null,
    tailIncomplete: false,
    ...overrides,
  };
}

afterEach(() => {
  replicaVolatileStore.clearAll();
});

describe("rooms-model", () => {
  it("classifies all 4 statuses with mutual exclusivity and worker-running promotion", () => {
    const needsRoom = makeRoom(PROJ_A, "room-1-needs", { taskTitle: "Needs answer" });
    const runRoom = makeRoom(PROJ_A, "room-2-run", {
      taskTitle: "Worker active",
      agents: [
        {
          name: "lead",
          path: `${PROJ_A}/.ac/room-2-run/__agent_lead`,
          repoPaths: [],
          isCoordinator: true,
        },
        {
          name: "worker-ui",
          path: `${PROJ_A}/.ac/room-2-run/__agent_worker-ui`,
          repoPaths: [],
          isCoordinator: false,
        },
      ],
    });
    const waitRoom = makeRoom(PROJ_A, "room-3-wait", { taskTitle: "Idle room" });
    const exitRoom = makeRoom(PROJ_A, "room-4-exit", { taskTitle: "Closed room" });

    const needsKey = roomKey(needsRoom.agents[0]!.path)!;
    expect(needsKey).toBeTruthy();

    const rows = buildMobileRoomRows({
      projects: [makeProject(PROJ_A, "Alpha", [needsRoom, runRoom, waitRoom, exitRoom])],
      sessions: [
        session({
          id: "s-needs",
          name: "room-1-needs/lead",
          workingDirectory: needsRoom.agents[0]!.path,
          status: "running",
          isCoordinator: true,
        }),
        session({
          id: "s-run-lead",
          name: "room-2-run/lead",
          workingDirectory: runRoom.agents[0]!.path,
          status: "running",
          waitingForInput: true,
          isCoordinator: true,
        }),
        session({
          id: "s-run-worker",
          name: "room-2-run/worker-ui",
          workingDirectory: runRoom.agents[1]!.path,
          status: "running",
          waitingForInput: false,
        }),
        session({
          id: "s-wait",
          name: "room-3-wait/lead",
          workingDirectory: waitRoom.agents[0]!.path,
          status: "running",
          waitingForInput: true,
          isCoordinator: true,
        }),
        session({
          id: "s-exit",
          name: "room-4-exit/lead",
          workingDirectory: exitRoom.agents[0]!.path,
          status: { exited: 0 },
          isCoordinator: true,
        }),
      ],
      questionsByRoomKey: new Map<string, MobileRoomQuestionSummary>([
        [
          needsKey,
          { roomKey: needsKey, count: 2, blocking: true, question: "Ship P05 now?" },
        ],
      ]),
    });

    const byName = new Map(rows.map((row) => [row.roomName, row]));
    expect(byName.get("room-1-needs")?.status).toBe("needs-you");
    expect(byName.get("room-1-needs")?.pendingQuestions).toBe(2);
    expect(byName.get("room-2-run")?.status).toBe("running");
    expect(byName.get("room-2-run")?.activeWorkers).toEqual(["worker-ui"]);
    expect(byName.get("room-3-wait")?.status).toBe("waiting");
    expect(byName.get("room-4-exit")?.status).toBe("exited");
    // Priority order: needs-you -> running -> waiting -> exited
    expect(rows.slice(0, 3).map((r) => r.status)).toEqual([
      "needs-you",
      "running",
      "waiting",
    ]);
  });

  it("classifies blockedMenu, raiseHand, pendingReview, and comanaged accurately", () => {
    const blockedRoom = makeRoom(PROJ_A, "room-10-menu", { taskTitle: "Menu" });
    const handRoom = makeRoom(PROJ_A, "room-11-hand", { taskTitle: "Hand" });
    const reviewRoom = makeRoom(PROJ_A, "room-12-review", { taskTitle: "Review" });
    const comanagedRoom = makeRoom(PROJ_A, "room-13-comanaged", { taskTitle: "Co" });

    const rows = buildMobileRoomRows({
      projects: [
        makeProject(PROJ_A, "Alpha", [blockedRoom, handRoom, reviewRoom, comanagedRoom]),
      ],
      sessions: [
        session({
          id: "s-menu",
          name: "room-10-menu/lead",
          workingDirectory: blockedRoom.agents[0]!.path,
          status: "running",
          waitingForInput: true,
          communication: {
            kind: "blockedMenu",
            visible: true,
            updatedAt: "2026-12-28T10:00:00.000Z",
            message: "Choose deployment target",
          },
        }),
        session({
          id: "s-hand",
          name: "room-11-hand/lead",
          workingDirectory: handRoom.agents[0]!.path,
          status: "running",
          waitingForInput: true,
          isCoordinator: true,
          communication: {
            kind: "raiseHand",
            visible: true,
            updatedAt: "2026-12-28T10:01:00.000Z",
          },
        }),
        session({
          id: "s-review",
          name: "room-12-review/lead",
          workingDirectory: reviewRoom.agents[0]!.path,
          status: "running",
          waitingForInput: true,
          pendingReview: true,
        }),
        session({
          id: "s-co",
          name: "room-13-comanaged/lead",
          workingDirectory: comanagedRoom.agents[0]!.path,
          status: "running",
          waitingForInput: true,
        }),
      ],
      comanagedBySessionId: { "s-co": true },
    });

    const byName = new Map(rows.map((r) => [r.roomName, r]));
    expect(byName.get("room-10-menu")?.status).toBe("needs-you");
    expect(byName.get("room-10-menu")?.preview).toBe("Choose deployment target");
    expect(byName.get("room-11-hand")?.status).toBe("needs-you");
    expect(byName.get("room-12-review")?.status).toBe("needs-you");
    expect(byName.get("room-13-comanaged")?.status).toBe("running");
  });

  it("always synthesizes dormant Root Agent without project chip and filters by hideExited", () => {
    const liveRoom = makeRoom(PROJ_A, "room-1-dev", { taskTitle: "Active room" });
    const rows = buildMobileRoomRows({
      projects: [makeProject(PROJ_A, "Alpha", [liveRoom])],
      tempRooms: [{ name: "temp-room-tr1", path: "/tmp/temp-room-tr1", unleashed: false }],
      sessions: [
        session({
          id: "s-live",
          name: "room-1-dev/lead",
          workingDirectory: liveRoom.agents[0]!.path,
          status: "running",
        }),
      ],
    });

    const rootRow = rows.find((r) => r.key === ROOT_AGENT_ROW_KEY);
    expect(rootRow).toBeDefined();
    expect(rootRow).toMatchObject({
      key: "__root__",
      isRootAgent: true,
      title: "Root Agent",
      roomName: "Root Agent",
      projectKey: null,
      projectName: null,
      projectColor: null,
      status: "exited",
      session: null,
      activityAtMs: null,
      preview: EXITED_PREVIEW_TEXT,
    });

    // Hidden while hideExited is true (default)
    const defaultFiltered = filterMobileRoomRows(rows, DEFAULT_MOBILE_ROOMS_FILTER);
    expect(defaultFiltered.some((r) => r.isRootAgent)).toBe(false);
    expect(countHiddenExitedRooms(rows, DEFAULT_MOBILE_ROOMS_FILTER)).toBe(2);

    // Visible when hideExited is false under All projects
    const withExited = filterMobileRoomRows(rows, {
      ...DEFAULT_MOBILE_ROOMS_FILTER,
      hideExited: false,
    });
    expect(withExited.some((r) => r.isRootAgent)).toBe(true);

    // Excluded when a specific project or Temp Rooms is selected
    const projectOnly = filterMobileRoomRows(rows, {
      ...DEFAULT_MOBILE_ROOMS_FILTER,
      hideExited: false,
      projectKey: PROJ_A,
    });
    expect(projectOnly.some((r) => r.isRootAgent)).toBe(false);
    const tempOnly = filterMobileRoomRows(rows, {
      ...DEFAULT_MOBILE_ROOMS_FILTER,
      hideExited: false,
      projectKey: TEMP_ROOMS_GROUPS_KEY,
    });
    expect(tempOnly.some((r) => r.isRootAgent)).toBe(false);
    expect(tempOnly.map((r) => r.roomName)).toEqual(["temp-room-tr1"]);
  });

  it("prefers live over exited session when both overlap during restart", () => {
    const room = makeRoom(PROJ_A, "room-5-restart", { taskTitle: "Restarting" });
    const tempRoom: TempRoomInfo = {
      name: "temp-room-tr2",
      path: "/home/user/.ac/temp/temp-room-tr2",
      unleashed: false,
      taskTitle: "Scratch",
    };

    // Put EXITED sessions FIRST so naive `.find()` would pick exited.
    const rows = buildMobileRoomRows({
      projects: [makeProject(PROJ_A, "Alpha", [room])],
      tempRooms: [tempRoom],
      sessions: [
        session({
          id: "root-old",
          name: "Root Agent",
          isRootAgent: true,
          status: { exited: 0 },
        }),
        session({
          id: "root-new",
          name: "Root Agent",
          isRootAgent: true,
          status: "running",
          waitingForInput: false,
        }),
        session({
          id: "room-old",
          name: "room-5-restart/lead",
          workingDirectory: room.agents[0]!.path,
          status: { exited: 1 },
        }),
        session({
          id: "room-new",
          name: "room-5-restart/lead",
          workingDirectory: room.agents[0]!.path,
          status: "running",
          waitingForInput: false,
        }),
        session({
          id: "temp-old",
          name: "temp-room-tr2",
          workingDirectory: tempRoom.path,
          status: { exited: 0 },
        }),
        session({
          id: "temp-new",
          name: "temp-room-tr2",
          workingDirectory: tempRoom.path,
          status: "running",
          waitingForInput: true,
        }),
      ],
    });

    const byKey = new Map(rows.map((r) => [r.key, r]));
    expect(byKey.get(ROOT_AGENT_ROW_KEY)?.sessionId).toBe("root-new");
    expect(byKey.get(ROOT_AGENT_ROW_KEY)?.status).toBe("running");
    expect(byKey.get(room.path)?.sessionId).toBe("room-new");
    expect(byKey.get(room.path)?.status).toBe("running");
    expect(byKey.get(tempRoom.path)?.sessionId).toBe("temp-new");
    expect(byKey.get(tempRoom.path)?.status).toBe("waiting");
  });

  it("enforces combinable filters and clears exited status when hideExited turns ON", () => {
    const toggled = withHideExited(
      { hideExited: false, statuses: ["running", "exited"], projectKey: PROJ_A, query: "x" },
      true,
    );
    expect(toggled).toEqual({
      hideExited: true,
      statuses: ["running"],
      projectKey: PROJ_A,
      query: "x",
    });

    const roomA = makeRoom(PROJ_A, "room-1-api", { taskTitle: "API work" });
    const roomB = makeRoom(PROJ_B, "room-2-ui", { taskTitle: "UI polish" });
    const rows = buildMobileRoomRows({
      projects: [
        makeProject(PROJ_A, "Alpha", [roomA]),
        makeProject(PROJ_B, "Beta", [roomB]),
      ],
      sessions: [
        session({
          id: "s-a",
          name: "room-1-api/lead",
          workingDirectory: roomA.agents[0]!.path,
          status: "running",
          agentLabel: "Codex",
        }),
        session({
          id: "s-b",
          name: "room-2-ui/lead",
          workingDirectory: roomB.agents[0]!.path,
          status: "running",
          waitingForInput: true,
          pendingReview: true,
          agentLabel: "Claude",
        }),
      ],
    });

    const combined = filterMobileRoomRows(rows, {
      hideExited: true,
      statuses: ["running", "needs-you"],
      projectKey: PROJ_B,
      query: "polish",
    });
    expect(combined.map((r) => r.roomName)).toEqual(["room-2-ui"]);

    // Even if a caller passes statuses: ["exited"] while hideExited: true, exited stays hidden.
    const defensive = filterMobileRoomRows(rows, {
      hideExited: true,
      statuses: ["exited"],
      projectKey: "",
      query: "",
    });
    expect(defensive.every((r) => r.status !== "exited")).toBe(true);
  });

  it("formats roomShortTag and roomAvatarLabel with real room-N naming and zero WG-", () => {
    expect(roomShortTag("room-12-dev-team")).toBe("room-12");
    expect(roomShortTag("room-5")).toBe("room-5");
    expect(roomShortTag("temp-room-tr7")).toBe("temp-room-tr7");
    expect(roomShortTag("wg-3-legacy-team")).toBe("room-3");
    expect(roomShortTag("wg-custom")).toBe("room-custom");
    expect(roomShortTag("alpha-squad")).toBe("alpha-squad");
    expect(roomShortTag("Root Agent")).toBe("Root Agent");

    expect(
      roomAvatarLabel({
        isRootAgent: true,
        isTempRoom: false,
        roomName: "Root Agent",
        title: "Root Agent",
      }),
    ).toBe("RA");
    expect(
      roomAvatarLabel({
        isRootAgent: false,
        isTempRoom: false,
        roomName: "room-9-core",
        title: "Core",
      }),
    ).toBe("R9");
    expect(
      roomAvatarLabel({
        isRootAgent: false,
        isTempRoom: false,
        roomName: "wg-4-legacy",
        title: "Legacy",
      }),
    ).toBe("R4");
    expect(
      roomAvatarLabel({
        isRootAgent: false,
        isTempRoom: true,
        roomName: "temp-room-tr3",
        title: "Scratch",
      }),
    ).toBe("T3");
    expect(
      roomAvatarLabel({
        isRootAgent: false,
        isTempRoom: false,
        roomName: "alpha-squad",
        title: "Alpha Squad",
      }),
    ).toBe("AS");
  });

  it("computes wall-clock activityAtMs across all 7 sources, formats .mr-time, sorts desc", () => {
    const base = Date.parse("2026-12-28T12:00:00.000Z");
    expect(formatMobileRoomTime(null, base)).toBe("");
    expect(formatMobileRoomTime(base - 15_000, base)).toBe("now");
    expect(formatMobileRoomTime(base + 5_000, base)).toBe("now");
    expect(formatMobileRoomTime(base - 4 * 60_000, base)).toBe("4m");
    expect(formatMobileRoomTime(base - 2 * 3_600_000, base)).toBe("2h");
    expect(formatMobileRoomTime(base - 3 * 86_400_000, base)).toBe("3d");

    const rStop = makeRoom(PROJ_A, "room-1-stop", { taskTitle: "Stop winner" });
    const rUser = makeRoom(PROJ_A, "room-2-user", { taskTitle: "User msg winner" });
    const rComm = makeRoom(PROJ_A, "room-2b-comm", { taskTitle: "Comm winner" });
    const rTask = makeRoom(PROJ_A, "room-3-task", { taskTitle: "Task winner" });
    const rAuto = makeRoom(PROJ_A, "room-3b-auto", { taskTitle: "Auto closed" });
    const rClosed = makeRoom(PROJ_A, "room-4-closed", { taskTitle: "Closed winner" });
    const rCreated = makeRoom(PROJ_A, "room-5-created", { taskTitle: "Created winner" });
    const rNone = makeRoom(PROJ_A, "room-6-none", { taskTitle: "No timestamps" });

    replicaVolatileStore.setLastUserMessageAt(
      rUser.agents[0]!.path,
      "2026-12-28T11:55:00.000Z",
    );
    replicaVolatileStore.setAutoClosedAt(
      rAuto.agents[0]!.path,
      "2026-12-28T11:45:00.000Z",
    );
    replicaVolatileStore.setManuallyClosedAt(
      rClosed.agents[0]!.path,
      "2026-12-28T11:50:00.000Z",
    );
    replicaVolatileStore.setAutoClosedAt(
      rClosed.agents[0]!.path,
      "2026-12-28T11:40:00.000Z",
    );

    const stopMs = Date.parse("2026-12-28T11:58:00.000Z");
    const commUpdatedAt = "2026-12-28T11:54:00.000Z";
    const taskRecordedAt = "2026-12-28T11:52:00.000Z";
    const createdAt = "2026-12-28T11:30:00.000Z";

    const rows = buildMobileRoomRows({
      projects: [
        makeProject(PROJ_A, "Alpha", [
          rStop,
          rUser,
          rComm,
          rTask,
          rAuto,
          rClosed,
          rCreated,
          rNone,
        ]),
      ],
      sessions: [
        session({
          id: "s-stop",
          name: "room-1-stop/lead",
          workingDirectory: rStop.agents[0]!.path,
          status: "running",
          waitingForInput: true,
          createdAt,
        }),
        session({
          id: "s-user",
          name: "room-2-user/lead",
          workingDirectory: rUser.agents[0]!.path,
          status: "running",
          waitingForInput: true,
          createdAt,
        }),
        session({
          id: "s-comm",
          name: "room-2b-comm/lead",
          workingDirectory: rComm.agents[0]!.path,
          status: "running",
          waitingForInput: true,
          createdAt,
          communication: {
            kind: "raiseHand",
            visible: false,
            updatedAt: commUpdatedAt,
          },
        }),
        session({
          id: "s-task",
          name: "room-3-task/lead",
          workingDirectory: rTask.agents[0]!.path,
          status: "running",
          waitingForInput: true,
          createdAt,
        }),
        session({
          id: "s-created",
          name: "room-5-created/lead",
          workingDirectory: rCreated.agents[0]!.path,
          status: "running",
          waitingForInput: true,
          createdAt,
        }),
      ],
      roomStops: [
        {
          path: rStop.path,
          entry: {
            stoppedAt: stopMs,
            opened: false,
            dismissed: false,
            closedWhileWorking: false,
          },
        },
      ],
      taskSnapshot: (path) =>
        path === rTask.path
          ? makeSnapshot(rTask.path, {
              status: "Waiting on review",
              statusRecord: {
                schemaVersion: 1,
                kind: "status",
                topicId: "t1",
                sequence: 1,
                requestId: null,
                baseRevision: null,
                recordedAt: taskRecordedAt,
                author: "lead",
                status: "Waiting on review",
              },
            })
          : undefined,
    });

    const waitingRooms = rows.filter((r) => r.status === "waiting");
    // Descending by activityAtMs: stop > user > comm > task > created
    expect(waitingRooms.map((r) => r.roomName)).toEqual([
      "room-1-stop",
      "room-2-user",
      "room-2b-comm",
      "room-3-task",
      "room-5-created",
    ]);
    expect(waitingRooms[0]?.activityAtMs).toBe(stopMs);
    expect(waitingRooms[1]?.activityAtMs).toBe(Date.parse("2026-12-28T11:55:00.000Z"));
    expect(waitingRooms[2]?.activityAtMs).toBe(Date.parse(commUpdatedAt));
    expect(waitingRooms[3]?.activityAtMs).toBe(Date.parse(taskRecordedAt));
    expect(waitingRooms[4]?.activityAtMs).toBe(Date.parse(createdAt));

    const closedRow = rows.find((r) => r.roomName === "room-4-closed");
    const autoRow = rows.find((r) => r.roomName === "room-3b-auto");
    const noneRow = rows.find((r) => r.roomName === "room-6-none");
    expect(closedRow?.activityAtMs).toBe(Date.parse("2026-12-28T11:50:00.000Z"));
    expect(autoRow?.activityAtMs).toBe(Date.parse("2026-12-28T11:45:00.000Z"));
    expect(noneRow?.activityAtMs).toBeNull();
  });

  it("resolves preview fallback chain, context percent, and workers/agent/Telegram pills", () => {
    const rStatus = makeRoom(PROJ_A, "room-1-status", {
      taskTitle: "Status room",
      agents: [
        {
          name: "lead",
          path: `${PROJ_A}/.ac/room-1-status/__agent_lead`,
          repoPaths: [],
          isCoordinator: true,
        },
        {
          name: "dev-ui",
          path: `${PROJ_A}/.ac/room-1-status/__agent_dev-ui`,
          repoPaths: [],
          isCoordinator: false,
        },
        {
          name: "dev-rust",
          path: `${PROJ_A}/.ac/room-1-status/__agent_dev-rust`,
          repoPaths: [],
          isCoordinator: false,
        },
      ],
    });
    const rPrompt = makeRoom(PROJ_A, "room-2-prompt", { taskTitle: "Prompt room" });
    const rReady = makeRoom(PROJ_A, "room-3-ready", { taskTitle: "Ready room" });

    const bridges: BridgeInfo[] = [
      {
        sessionId: "s-status",
        botId: "bot-1",
        botLabel: "MobileOps",
        status: "active",
        color: "#22c55e",
      },
    ];

    const input: BuildMobileRoomRowsInput = {
      projects: [makeProject(PROJ_A, "Alpha", [rStatus, rPrompt, rReady])],
      projectColors: new Map([[PROJ_A, "indigo"]]),
      sessions: [
        session({
          id: "s-status",
          name: "room-1-status/lead",
          workingDirectory: rStatus.agents[0]!.path,
          status: "running",
          agentLabel: "Codex",
          requestedProfile: "B",
          effectiveProfile: "A",
          profileFallbackApplied: true,
        }),
        session({
          id: "s-worker-live",
          name: "room-1-status/dev-ui",
          workingDirectory: rStatus.agents[1]!.path,
          status: "running",
        }),
        session({
          id: "s-worker-dead",
          name: "room-1-status/dev-rust",
          workingDirectory: rStatus.agents[2]!.path,
          status: { exited: 0 },
        }),
        session({
          id: "s-prompt",
          name: "room-2-prompt/lead",
          workingDirectory: rPrompt.agents[0]!.path,
          status: "running",
          waitingForInput: true,
          lastPrompt: "Stale prompt",
        }),
        session({
          id: "s-ready",
          name: "room-3-ready/lead",
          workingDirectory: rReady.agents[0]!.path,
          status: "running",
          waitingForInput: true,
        }),
      ],
      bridges,
      contextPercentBySessionId: { "s-status": 82, "s-prompt": null },
      lastPrompts: new Map([["s-prompt", "Live prompt override"]]),
      taskSnapshot: (path) =>
        path === rStatus.path
          ? makeSnapshot(rStatus.path, { status: "\n  First status line  \nSecond line" })
          : undefined,
    };

    const rows = buildMobileRoomRows(input);
    const byName = new Map(rows.map((r) => [r.roomName, r]));

    expect(byName.get("room-1-status")).toMatchObject({
      projectColor: "indigo",
      contextPercent: 82,
      preview: "First status line",
      activeWorkers: ["dev-ui"],
      agentLabel: "Codex",
      profileBadge: "B->A",
      telegramBotLabel: "MobileOps",
    });
    expect(byName.get("room-2-prompt")?.contextPercent).toBeNull();
    expect(byName.get("room-2-prompt")?.preview).toBe("Live prompt override");
    expect(byName.get("room-3-ready")?.preview).toBe("Ready");
  });
});
