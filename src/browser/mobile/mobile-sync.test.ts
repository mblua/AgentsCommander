// @vitest-environment jsdom
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import { __disposeSettingsSubscriptionsForTests } from "../../shared/stores/settings";
import { FakeTransport } from "../../shared/testing/fake-transport";
import {
  baseSettings,
  bridge,
  discovery,
  renderWithFakeTransport,
  resetUiStoresForTests,
  session,
  waitFor,
} from "../../shared/testing/ui-harness";
import type { TaskSnapshot } from "../../shared/types";
import { bridgesStore } from "../../sidebar/stores/bridges";
import { projectStore } from "../../sidebar/stores/project";
import { roomStopsStore } from "../../sidebar/stores/room-stops";
import { sessionsStore } from "../../sidebar/stores/sessions";
import { tempRoomsStore } from "../../sidebar/stores/temp-rooms";
import { useMobileSync, type MobileSyncHandle } from "./mobile-sync";

const PROJECT_PATH = "/home/user/repo-alpha";
const ROOM_PATH = `${PROJECT_PATH}/.ac/room-1-dev`;
const COORD_PATH = `${ROOM_PATH}/__agent_lead`;

function makeLiveSession(overrides: Parameters<typeof session>[0] = {}) {
  return session({
    id: "sess-live",
    name: "room-1-dev/lead",
    workingDirectory: COORD_PATH,
    status: "running",
    agentId: "agent-codex",
    agentLabel: "Codex",
    lastPrompt: "Initial prompt",
    isCoordinator: true,
    ...overrides,
  });
}

function makeExitedSession() {
  return session({
    id: "sess-exited",
    name: "room-1-dev/worker",
    workingDirectory: `${ROOM_PATH}/__agent_worker`,
    status: { exited: 0 },
    agentId: "agent-codex",
    lastPrompt: "Old prompt",
  });
}

function makeTaskSnapshot(status: string, taskTitle = "Mobile sync"): TaskSnapshot {
  return {
    workgroupRoot: ROOM_PATH,
    task: `${taskTitle}\nbody`,
    taskTitle,
    description: "",
    status,
    revision: "rev-1",
    statusRecord: {
      schemaVersion: 1,
      kind: "status",
      topicId: "topic-1",
      sequence: 1,
      requestId: null,
      baseRevision: null,
      recordedAt: "2026-12-28T18:00:00.000Z",
      author: "lead",
      status,
    },
    tailIncomplete: false,
  };
}

function setupMobileTransport(fake: FakeTransport): void {
  fake.resolve(
    "get_settings",
    baseSettings({ projectPaths: [PROJECT_PATH], projectPath: PROJECT_PATH }),
  );
  fake.resolve("open_project", { path: PROJECT_PATH, registered: true, created: false });
  fake.resolve(
    "discover_project",
    discovery({
      workgroups: [
        {
          name: "room-1-dev",
          path: ROOM_PATH,
          task: "Initial task",
          taskTitle: "Mobile sync",
          agents: [
            { name: "lead", path: COORD_PATH, repoPaths: [], isCoordinator: true },
          ],
        },
      ],
    }),
  );
  fake.resolve("list_temp_rooms", [
    {
      name: "temp-room-tr1",
      path: "/home/user/.ac/temp/temp-room-tr1",
      unleashed: false,
      taskTitle: "Quick check",
    },
  ]);
  fake.resolve("list_sessions", [makeLiveSession(), makeExitedSession()]);
  fake.onInvoke("get_session_context", ({ sessionId }) =>
    sessionId === "sess-live" ? 42 : null,
  );
  fake.resolve("telegram_list_bridges", [
    bridge({ sessionId: "sess-live", botLabel: "OpsBot" }),
  ]);
  fake.resolve("get_project_color", "indigo");
  fake.resolve("task_get_snapshot_at", makeTaskSnapshot("Ready for review"));
  fake.resolve("room_stops_list", {
    revision: 1,
    rooms: [
      {
        path: ROOM_PATH,
        working: false,
        markedAt: 1_766_944_000_000,
        entry: {
          stoppedAt: 1_766_944_000_000,
          opened: false,
          dismissed: false,
          closedWhileWorking: false,
        },
      },
    ],
  });
}

function mountMobileSync(fake: FakeTransport) {
  let handle!: MobileSyncHandle;
  const rendered = renderWithFakeTransport(() => {
    handle = useMobileSync();
    return document.createElement("div");
  }, fake);
  return { ...rendered, handle };
}

describe("useMobileSync", () => {
  beforeAll(() => {
    class NoopWebSocket {
      static readonly CONNECTING = 0;
      static readonly OPEN = 1;
      static readonly CLOSING = 2;
      static readonly CLOSED = 3;
      readyState = NoopWebSocket.CLOSED;
      send(): void {}
      close(): void {}
      addEventListener(): void {}
      removeEventListener(): void {}
    }
    vi.stubGlobal("WebSocket", NoopWebSocket);
  });

  beforeEach(() => {
    resetUiStoresForTests();
    roomStopsStore.resetForTests();
    tempRoomsStore.resetForTests();
    __disposeSettingsSubscriptionsForTests();
  });

  afterEach(() => {
    resetUiStoresForTests();
    roomStopsStore.resetForTests();
    tempRoomsStore.resetForTests();
    __disposeSettingsSubscriptionsForTests();
    document.body.replaceChildren();
    vi.restoreAllMocks();
  });

  it("hydrates on already-connected FakeTransport without switch_session", async () => {
    const fake = new FakeTransport();
    setupMobileTransport(fake);

    // FakeTransport starts connected at generation 0; emit NO connection event!
    const { cleanup, handle } = mountMobileSync(fake);
    try {
      await waitFor(() => {
        expect(handle.ready()).toBe(true);
        expect(roomStopsStore.status()).toBe("ready");
      });

      // Positive non-vacuous command proofs
      expect(fake.callsFor("room_stops_list").length).toBeGreaterThanOrEqual(1);
      expect(fake.callsFor("list_sessions").length).toBeGreaterThanOrEqual(1);
      expect(fake.callsFor("list_temp_rooms").length).toBeGreaterThanOrEqual(1);
      expect(fake.callsFor("telegram_list_bridges").length).toBeGreaterThanOrEqual(1);
      expect(fake.callsFor("get_project_color").length).toBeGreaterThanOrEqual(1);
      expect(fake.callsFor("task_get_snapshot_at").length).toBeGreaterThanOrEqual(1);
      // Only live session with agentId queries context (exited session skipped).
      expect(fake.callsFor("get_session_context")).toEqual([
        { cmd: "get_session_context", args: { sessionId: "sess-live" } },
      ]);

      // Negative proofs: NEVER mutates desktop selection or settles room stops.
      expect(fake.callsFor("switch_session")).toEqual([]);
      expect(fake.callsFor("get_active_session")).toEqual([]);
      expect(fake.callsFor("room_stops_settle")).toEqual([]);

      // Hydrated store state
      expect(projectStore.projects).toHaveLength(1);
      expect(tempRoomsStore.rooms()).toHaveLength(1);
      expect(sessionsStore.sessions).toHaveLength(2);
      expect(sessionsStore.contextPercentBySessionId["sess-live"]).toBe(42);
      expect(bridgesStore.getBridge("sess-live")?.botLabel).toBe("OpsBot");
      expect(projectStore.taskSnapshot(ROOM_PATH)?.status).toBe("Ready for review");
      expect(handle.projectColors().get(PROJECT_PATH)).toBe("indigo");
      expect(handle.lastPrompts().get("sess-live")).toBe("Initial prompt");
    } finally {
      cleanup();
    }
  });

  it("applies live session, context, bridge, task, color, and destroy events", async () => {
    const fake = new FakeTransport();
    setupMobileTransport(fake);
    const { cleanup, handle } = mountMobileSync(fake);

    try {
      await waitFor(() => expect(handle.ready()).toBe(true));

      fake.emitFromBackend("session_context", { sessionId: "sess-live", percent: 79 });
      expect(sessionsStore.contextPercentBySessionId["sess-live"]).toBe(79);

      fake.emitFromBackend("session_idle", { id: "sess-live", comanaged: true });
      expect(sessionsStore.sessions.find((s) => s.id === "sess-live")?.waitingForInput).toBe(
        true,
      );
      expect(sessionsStore.comanagedBySessionId["sess-live"]).toBe(true);

      fake.emitFromBackend("session_comanaged_state", {
        id: "sess-live",
        active: false,
        reason: "done",
      });
      expect(sessionsStore.comanagedBySessionId["sess-live"]).toBeUndefined();

      fake.emitFromBackend("session_busy", { id: "sess-live" });
      expect(sessionsStore.sessions.find((s) => s.id === "sess-live")?.waitingForInput).toBe(
        false,
      );

      fake.emitFromBackend("session_renamed", { id: "sess-live", name: "room-1-dev/renamed" });
      expect(sessionsStore.sessions.find((s) => s.id === "sess-live")?.name).toBe(
        "room-1-dev/renamed",
      );

      fake.emitFromBackend("session_communication_changed", {
        sessionId: "sess-live",
        communication: {
          kind: "blockedMenu",
          visible: true,
          updatedAt: "2026-12-28T18:05:00.000Z",
          message: "Pick option",
        },
      });
      expect(
        sessionsStore.sessions.find((s) => s.id === "sess-live")?.communication?.kind,
      ).toBe("blockedMenu");

      fake.emitFromBackend("last_prompt", { sessionId: "sess-live", text: "Run tests now" });
      expect(handle.lastPrompts().get("sess-live")).toBe("Run tests now");

      fake.resolve("get_project_color", "teal");
      fake.emitFromBackend("project_color_updated", {
        projectPath: PROJECT_PATH,
        color: "teal",
      });
      await waitFor(() => expect(handle.projectColors().get(PROJECT_PATH)).toBe("teal"));

      fake.emitFromBackend("telegram_bridge_detached", { sessionId: "sess-live" });
      expect(bridgesStore.getBridge("sess-live")).toBeUndefined();

      fake.emitFromBackend(
        "telegram_bridge_attached",
        bridge({ sessionId: "sess-live", botLabel: "AlertBot" }),
      );
      expect(bridgesStore.getBridge("sess-live")?.botLabel).toBe("AlertBot");

      fake.resolve("task_get_snapshot_at", makeTaskSnapshot("Updated status", "New Title"));
      fake.emitFromBackend("workgroup_task_updated", {
        source: "manual",
        workgroupRoot: ROOM_PATH,
        task: "# New Title\nDetails",
        taskTitle: "New Title",
      });
      await waitFor(() => {
        expect(projectStore.projects[0]?.workgroups[0]?.taskTitle).toBe("New Title");
        expect(projectStore.taskSnapshot(ROOM_PATH)?.status).toBe("Updated status");
      });

      // Refresh request triggers discover_project on the already-loaded project.
      fake.clearCalls();
      fake.emitFromBackend("ac_project_refresh_requested", {
        id: "req-live",
        projectPath: PROJECT_PATH,
        reason: "workgroupCreated",
      });
      await waitFor(() => {
        expect(fake.callsFor("discover_project")).toContainEqual({
          cmd: "discover_project",
          args: { path: PROJECT_PATH },
        });
      });

      // Archive change removes archived project from projectStore.projects.
      fake.emitFromBackend("project_archive_changed", {
        path: PROJECT_PATH,
        folderName: "repo-alpha",
        archived: true,
        reason: "archive",
      });
      await waitFor(() => expect(projectStore.projects).toHaveLength(0));

      // Defensively clears bridge on session_destroyed even without telegram_bridge_detached.
      fake.emitFromBackend("session_destroyed", { id: "sess-live" });
      expect(sessionsStore.sessions.find((s) => s.id === "sess-live")).toBeUndefined();
      expect(bridgesStore.getBridge("sess-live")).toBeUndefined();
      expect(handle.lastPrompts().has("sess-live")).toBe(false);
    } finally {
      cleanup();
    }
  });

  it("reloads loaded projects and task snapshots on reconnect and ignores stale gens", async () => {
    const fake = new FakeTransport();
    setupMobileTransport(fake);
    const { cleanup, handle } = mountMobileSync(fake);

    try {
      await waitFor(() => {
        expect(handle.ready()).toBe(true);
        expect(projectStore.projects).toHaveLength(1);
      });

      fake.clearCalls();
      fake.resolve(
        "discover_project",
        discovery({
          workgroups: [
            {
              name: "room-1-dev",
              path: ROOM_PATH,
              task: "Post-reconnect",
              taskTitle: "Reconnected Room",
              agents: [
                { name: "lead", path: COORD_PATH, repoPaths: [], isCoordinator: true },
              ],
            },
          ],
        }),
      );
      fake.resolve("task_get_snapshot_at", makeTaskSnapshot("Fresh after reconnect"));

      fake.setConnectionState({ state: "disconnected", generation: 0 });
      fake.setConnectionState({ state: "connected", generation: 1 });

      await waitFor(() => {
        expect(fake.callsFor("discover_project")).toContainEqual({
          cmd: "discover_project",
          args: { path: PROJECT_PATH },
        });
        expect(fake.callsFor("task_get_snapshot_at").length).toBeGreaterThanOrEqual(1);
        expect(fake.callsFor("room_stops_list").length).toBeGreaterThanOrEqual(1);
        expect(projectStore.projects[0]?.workgroups[0]?.taskTitle).toBe("Reconnected Room");
        expect(projectStore.taskSnapshot(ROOM_PATH)?.status).toBe("Fresh after reconnect");
      });

      // Stale generation (0 < 1) must be ignored.
      fake.clearCalls();
      fake.setConnectionState({ state: "connected", generation: 0 });
      await new Promise((resolve) => setTimeout(resolve, 20));
      expect(fake.callsFor("discover_project")).toEqual([]);
      expect(fake.callsFor("switch_session")).toEqual([]);
      expect(fake.callsFor("room_stops_settle")).toEqual([]);
    } finally {
      cleanup();
    }
  });

  it("continues hydrating remaining stores when one fetch fails", async () => {
    const warnSpy = vi.spyOn(console, "warn").mockImplementation(() => {});
    const fake = new FakeTransport();
    setupMobileTransport(fake);
    fake.reject("telegram_list_bridges", "telegram offline");
    fake.reject("get_project_color", "color lookup failed");

    const { cleanup, handle } = mountMobileSync(fake);
    try {
      await waitFor(() => expect(handle.ready()).toBe(true));
      expect(sessionsStore.sessions).toHaveLength(2);
      expect(projectStore.projects).toHaveLength(1);
      expect(warnSpy).toHaveBeenCalled();
    } finally {
      cleanup();
    }
  });

  it("cleans up all listeners on unmount so subsequent events produce zero mutations", async () => {
    const fake = new FakeTransport();
    setupMobileTransport(fake);
    const { cleanup, handle } = mountMobileSync(fake);

    await waitFor(() => expect(handle.ready()).toBe(true));
    cleanup();
    fake.clearCalls();

    const countBefore = sessionsStore.sessions.length;
    fake.emitFromBackend(
      "session_created",
      session({ id: "sess-after-unmount", name: "room-9/lead" }),
    );
    fake.emitFromBackend("session_context", { sessionId: "sess-live", percent: 99 });
    fake.emitFromBackend("telegram_bridge_attached", bridge({ sessionId: "sess-ghost" }));
    fake.emitFromBackend("last_prompt", { sessionId: "sess-live", text: "Ghost prompt" });
    fake.emitFromBackend("ac_project_refresh_requested", {
      id: "req-1",
      projectPath: PROJECT_PATH,
      reason: "workgroupCreated",
    });
    fake.setConnectionState({ state: "disconnected", generation: 0 });
    fake.setConnectionState({ state: "connected", generation: 2 });
    await new Promise((resolve) => setTimeout(resolve, 20));

    expect(sessionsStore.sessions).toHaveLength(countBefore);
    expect(sessionsStore.contextPercentBySessionId["sess-live"]).toBe(42);
    expect(bridgesStore.getBridge("sess-ghost")).toBeUndefined();
    expect(handle.lastPrompts().get("sess-live")).toBe("Initial prompt");
    expect(fake.calls).toEqual([]);
  });
});
