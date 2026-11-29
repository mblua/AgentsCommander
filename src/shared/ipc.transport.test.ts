// @vitest-environment jsdom
import { afterEach, describe, expect, it, vi } from "vitest";
import { FakeTransport } from "./testing/fake-transport";
import { baseSettings, settingsSnapshot } from "./testing/ui-harness";
import { liveSelection, SESSION_A } from "./testing/session-selection";

describe("shared ipc transport seam", () => {
  afterEach(() => {
    vi.unstubAllGlobals();
    vi.restoreAllMocks();
    vi.resetModules();
  });

  it("preserves room idle confirmation through actual get/saveDraft/update envelopes", async () => {
    const ipc = await import("./ipc");
    const fake = new FakeTransport();
    const snapshot = settingsSnapshot({ roomIdleConfirmationSeconds: 37 });
    fake.resolve("get_settings", snapshot);
    fake.resolve("save_settings_draft", undefined);
    fake.resolve("update_settings", undefined);
    const restore = ipc.__setTransportForTests(fake);
    try {
      const result = await ipc.SettingsAPI.get();
      expect(result.roomIdleConfirmationSeconds).toBe(37);
      expect(fake.lastCall("get_settings")?.args).toEqual({});
      await ipc.SettingsAPI.saveDraft(result);
      await ipc.SettingsAPI.update(result);
      expect(fake.lastCall("save_settings_draft")?.args).toMatchObject({ draft: { roomIdleConfirmationSeconds: 37 } });
      expect(fake.lastCall("update_settings")?.args).toMatchObject({ newSettings: { roomIdleConfirmationSeconds: 37 } });
    } finally { restore(); }
  });

  it("subscribes to the empty room invalidation and unlistens", async () => {
    const ipc = await import("./ipc");
    const fake = new FakeTransport();
    const restore = ipc.__setTransportForTests(fake);
    const callback = vi.fn();
    try {
      const off = await ipc.onRoomIdleConfirmationUpdated(callback);
      expect(fake.listensFor("room_idle_confirmation_updated")).toHaveLength(1);
      fake.emitFromBackend("room_idle_confirmation_updated", {});
      expect(callback).toHaveBeenCalledExactlyOnceWith();
      off();
      fake.emitFromBackend("room_idle_confirmation_updated", {});
      expect(callback).toHaveBeenCalledTimes(1);
    } finally { restore(); }
  });

  it("serializes the exact rail diagnostic envelope and propagates the transport result", async () => {
    const ipc = await import("./ipc");
    const fake = new FakeTransport();
    fake.resolve("append_rail_diagnostic", null);
    const restore = ipc.__setTransportForTests(fake);
    const record: import("./ipc").RailDiagnosticRecord = { version: 1, windowId: "13eac932-6f64-4a9b-8141-464899d6bc31", seq: 1, atMs: 0, surface: "sidebar", event: "click", trusted: false };
    try {
      await expect(ipc.DebugAPI.appendRailDiagnostic(record)).resolves.toBeNull();
      expect(fake.lastCall("append_rail_diagnostic")?.args).toEqual({ record });
      fake.reject("append_rail_diagnostic", "invalid rail diagnostic");
      await expect(ipc.DebugAPI.appendRailDiagnostic(record)).rejects.toBe("invalid rail diagnostic");
    } finally { restore(); }
  });

  it.each([undefined, "", "Explicit title"])("serializes optional room title %j as a string", async (taskTitle) => {
    const ipc = await import("./ipc");
    const fake = new FakeTransport();
    fake.resolve("create_workgroup", undefined);
    const restore = ipc.__setTransportForTests(fake);
    try {
      await ipc.EntityAPI.createWorkgroup("C:/Project", "dev-team", taskTitle);
      expect(fake.lastCall("create_workgroup")?.args).toEqual({
        projectPath: "C:/Project", teamName: "dev-team", taskTitle: taskTitle ?? "",
      });
    } finally {
      restore();
    }
  });

  it("does not construct WebSocket transport on jsdom import before fake install", async () => {
    vi.resetModules();
    const websocketCtor = vi.fn(() => {
      throw new Error("real WebSocket should not be constructed");
    });
    vi.stubGlobal("WebSocket", websocketCtor);
    const setTimeoutSpy = vi.spyOn(globalThis, "setTimeout");

    const ipc = await import("./ipc");

    expect(websocketCtor).not.toHaveBeenCalled();
    expect(setTimeoutSpy).not.toHaveBeenCalled();

    const fake = new FakeTransport();
    fake.resolve("get_settings", baseSettings());
    const restore = ipc.__setTransportForTests(fake);
    try {
      await expect(ipc.SettingsAPI.get()).resolves.toMatchObject({
        defaultShell: "pwsh",
      });
    } finally {
      restore();
    }

    expect(fake.lastCall("get_settings")?.args).toEqual({});
    expect(websocketCtor).not.toHaveBeenCalled();
    expect(setTimeoutSpy).not.toHaveBeenCalled();
  });

  it("returns the structured SettingsSnapshot from get_settings without text parsing", async () => {
    const ipc = await import("./ipc");
    const fake = new FakeTransport();
    const snapshot = settingsSnapshot(
      { projectPaths: ["C:\\bundle\\projects\\alpha"] },
      {
        activeRegistrationCount: 2,
        issues: [
          {
            kind: "conflict",
            id: "a".repeat(64),
            source: "projectPaths",
            index: 0,
            absoluteCandidate: "C:\\bundle\\projects\\alpha",
            instanceRelativeCandidate: "..\\projects\\beta",
            absoluteResolvedPath: "C:\\abs\\alpha",
            instanceRelativeResolvedPath: "C:\\rel\\beta",
            message: "backend message",
          },
        ],
      },
    );
    fake.resolve("get_settings", snapshot);
    const restore = ipc.__setTransportForTests(fake);
    try {
      const result = await ipc.SettingsAPI.get();
      // The structured report is returned verbatim: no error-string parsing, no
      // reshaping. AppSettings fields are flattened alongside it.
      expect(result.projectPaths).toEqual(["C:\\bundle\\projects\\alpha"]);
      expect(result.projectPathResolution.activeRegistrationCount).toBe(2);
      expect(result.projectPathResolution.issues).toHaveLength(1);
      expect(result.projectPathResolution.issues[0]).toMatchObject({
        kind: "conflict",
        source: "projectPaths",
        absoluteResolvedPath: "C:\\abs\\alpha",
        instanceRelativeResolvedPath: "C:\\rel\\beta",
      });
      expect(fake.lastCall("get_settings")?.args).toEqual({});
    } finally {
      restore();
    }
  });

  it("agentsLayerUnreadable and agentsFilePath survive the get_settings transport", async () => {
    const ipc = await import("./ipc");
    const fake = new FakeTransport();
    fake.resolve("get_settings", {
      ...settingsSnapshot(),
      agentsLayerUnreadable: true,
      agentsFilePath: "C:/cfg/agents.30.instance.no-git.json",
    });
    const restore = ipc.__setTransportForTests(fake);
    try {
      const result = await ipc.SettingsAPI.get();
      expect(result.agentsLayerUnreadable).toBe(true);
      expect(result.agentsFilePath).toBe("C:/cfg/agents.30.instance.no-git.json");
    } finally {
      restore();
    }
  });

  it("overlayOwnsAgents survives the get_settings transport", async () => {
    const ipc = await import("./ipc");
    const fake = new FakeTransport();
    fake.resolve("get_settings", { ...settingsSnapshot(), overlayOwnsAgents: true });
    const restore = ipc.__setTransportForTests(fake);
    try {
      const result = await ipc.SettingsAPI.get();
      expect(result.overlayOwnsAgents).toBe(true);
    } finally {
      restore();
    }
  });

  it("moveCodingAgent invokes the narrow command with the exact payload", async () => {
    const ipc = await import("./ipc");
    const fake = new FakeTransport();
    fake.resolve("move_coding_agent", ["claude", "codex"]);
    const restore = ipc.__setTransportForTests(fake);
    try {
      await expect(
        ipc.SettingsAPI.moveCodingAgent({ id: "codex", neighborId: "claude", direction: "up" }),
      ).resolves.toEqual(["claude", "codex"]);
      // The invoke name and camelCase keys are the P2 contract; nothing else
      // travels with the move and the result is the authoritative id order.
      expect(fake.lastCall("move_coding_agent")?.args).toEqual({
        id: "codex",
        neighborId: "claude",
        direction: "up",
      });
    } finally {
      restore();
    }
  });

  it("reorderCodingAgent invokes reorder_coding_agent with the exact payload", async () => {
    const ipc = await import("./ipc");
    const fake = new FakeTransport();
    fake.resolve("reorder_coding_agent", ["codex", "claude", "gemini"]);
    const restore = ipc.__setTransportForTests(fake);
    try {
      await expect(
        ipc.SettingsAPI.reorderCodingAgent({
          id: "codex",
          expectedIds: ["claude", "gemini", "codex"],
          targetIndex: 0,
        }),
      ).resolves.toEqual(["codex", "claude", "gemini"]);
      expect(fake.lastCall("reorder_coding_agent")?.args).toEqual({
        id: "codex",
        expectedIds: ["claude", "gemini", "codex"],
        targetIndex: 0,
      });
    } finally {
      restore();
    }
  });

  it("derives and enforces the exact requested adjacent move order", async () => {
    const ipc = await import("./ipc");
    expect(ipc.expectedCodingAgentMoveOrder(["a", "b", "c", "d", "e"], "c", "up")).toEqual([
      "a",
      "c",
      "b",
      "d",
      "e",
    ]);
    expect(ipc.expectedCodingAgentMoveOrder(["a", "b", "c", "d", "e"], "c", "down")).toEqual([
      "a",
      "b",
      "d",
      "c",
      "e",
    ]);
    // A boundary or unknown id leaves the vector untouched for the caller's guard.
    expect(ipc.expectedCodingAgentMoveOrder(["a", "b"], "a", "up")).toEqual(["a", "b"]);
    // Same length and same ids is not enough: only the exact swap is accepted.
    expect(() =>
      ipc.assertCodingAgentMoveOrder(["a", "b", "c", "d", "e"], ["a", "c", "b", "d", "e"]),
    ).toThrow("unexpected agent order");
    expect(() =>
      ipc.assertCodingAgentMoveOrder(["a", "c", "b", "d", "e"], ["a", "c", "b", "d", "e"]),
    ).not.toThrow();
  });

  it("decodes selection hydration and events before invoking consumers", async () => {
    vi.resetModules();
    const ipc = await import("./ipc");
    const fake = new FakeTransport();
    const raw = liveSelection(SESSION_A);
    fake.resolve("get_active_session", raw);
    fake.setConnectionState({ state: "connected", generation: 3 });
    const restore = ipc.__setTransportForTests(fake);
    const callback = vi.fn();
    const errorSpy = vi.spyOn(console, "error").mockImplementation(() => undefined);
    try {
      const decoded = await ipc.SessionAPI.getSelection();
      expect(decoded).toEqual(raw);
      expect(decoded).not.toBe(raw);

      const unlisten = await ipc.onSessionSwitched(callback);
      fake.emitFromBackend("session_switched", { ...raw, displayable: false });
      expect(callback).not.toHaveBeenCalled();
      fake.emitFromBackend("session_switched", raw);
      expect(callback).toHaveBeenCalledWith(expect.objectContaining({ id: SESSION_A }), 3);
      unlisten();
    } finally {
      restore();
      errorSpy.mockRestore();
    }
  });

  // Boundary pin: this is the only test that loads the real ipc module
  // for the new event. The listener suites swap `../shared/ipc` for a mocked
  // factory that never sees an event string, so F-T1..F-T4 stay green even if
  // this literal is misspelled here.
  it("binds onSessionViewRequested to the exact session_view_requested event name", async () => {
    const ipc = await import("./ipc");
    const fake = new FakeTransport();
    const restore = ipc.__setTransportForTests(fake);
    try {
      const viewRequested = vi.fn();
      const unlisten = await ipc.onSessionViewRequested(viewRequested);
      expect(fake.listensFor("session_view_requested")).toHaveLength(1);

      fake.emitFromBackend("session_view_requested", { id: SESSION_A });
      expect(viewRequested).toHaveBeenCalledTimes(1);
      expect(viewRequested).toHaveBeenCalledWith({ id: SESSION_A });

      unlisten();
      fake.emitFromBackend("session_view_requested", { id: SESSION_A });
      expect(viewRequested).toHaveBeenCalledTimes(1);
    } finally {
      restore();
    }
  });

  it("rejects malformed hydration and exposes local connection snapshots", async () => {
    vi.resetModules();
    const ipc = await import("./ipc");
    const fake = new FakeTransport();
    fake.resolve("get_active_session", { id: SESSION_A });
    const restore = ipc.__setTransportForTests(fake);
    const states: unknown[] = [];
    try {
      await expect(ipc.SessionAPI.getSelection()).rejects.toThrow(/Invalid session selection/);
      expect(ipc.getTransportConnectionState()).toEqual({ state: "connected", generation: 0 });
      const unlisten = await ipc.onTransportConnectionState((state) => states.push(state));
      fake.setConnectionState({ state: "disconnected", generation: 2 });
      expect(states).toEqual([{ state: "disconnected", generation: 2 }]);
      unlisten();
    } finally {
      restore();
    }
  });

  it("classifies only the exact coordinator busy string", async () => {
    const ipc = await import("./ipc");
    expect(ipc.isSelectionCoordinatorBusyError("selectionCoordinatorBusy")).toBe(true);
    for (const error of [
      "selectionCoordinatorUnavailable",
      "selectionCoordinatorBusy ",
      { message: "selectionCoordinatorBusy" },
      new Error("selectionCoordinatorBusy"),
      null,
    ]) {
      expect(ipc.isSelectionCoordinatorBusyError(error)).toBe(false);
    }
  });

  it("sends exact create and update team objects, including explicit empty arrays", async () => {
    const ipc = await import("./ipc");
    const fake = new FakeTransport();
    fake.resolve("create_team", undefined);
    fake.resolve("update_team", undefined);
    const restore = ipc.__setTransportForTests(fake);
    try {
      await ipc.EntityAPI.createTeam(
        "C:\\Project",
        "dev-team",
        ["_agent_one"],
        "_agent_one",
        [{ url: "https://example.test/repo.git", agents: ["_agent_one"] }],
        [],
      );
      await ipc.EntityAPI.createTeam(
        "C:\\Project",
        "ops-team",
        ["_agent_two"],
        "_agent_two",
        [],
        [50, 75, 90],
      );
      await ipc.EntityAPI.updateTeam(
        "C:\\Project",
        "dev-team",
        ["_agent_one"],
        "_agent_one",
        [],
        [25],
      );
      await ipc.EntityAPI.updateTeam(
        "C:\\Project",
        "dev-team",
        ["_agent_one"],
        "_agent_one",
        [],
        [],
      );
    } finally {
      restore();
    }

    expect(fake.callsFor("create_team")).toEqual([
      {
        cmd: "create_team",
        args: {
          projectPath: "C:\\Project",
          name: "dev-team",
          agents: ["_agent_one"],
          coordinator: "_agent_one",
          repos: [{ url: "https://example.test/repo.git", agents: ["_agent_one"] }],
          contextAlertPercentages: [],
        },
      },
      {
        cmd: "create_team",
        args: {
          projectPath: "C:\\Project",
          name: "ops-team",
          agents: ["_agent_two"],
          coordinator: "_agent_two",
          repos: [],
          contextAlertPercentages: [50, 75, 90],
        },
      },
    ]);
    expect(fake.callsFor("update_team")).toEqual([
      {
        cmd: "update_team",
        args: {
          projectPath: "C:\\Project",
          teamName: "dev-team",
          agents: ["_agent_one"],
          coordinator: "_agent_one",
          repos: [],
          contextAlertPercentages: [25],
        },
      },
      {
        cmd: "update_team",
        args: {
          projectPath: "C:\\Project",
          teamName: "dev-team",
          agents: ["_agent_one"],
          coordinator: "_agent_one",
          repos: [],
          contextAlertPercentages: [],
        },
      },
    ]);
  });

  it("preserves optional cross-project identity in camelCase envelopes", async () => {
    const ipc = await import("./ipc");
    const fake = new FakeTransport();
    const agents = [{ name: "Role name", description: "", path: "D:/Source/.ac/_agent_one",
      projectName: "Source", projectPath: "D:/Source", isLocal: false }];
    fake.resolve("list_all_agents", agents);
    fake.resolve("create_team", undefined);
    const restore = ipc.__setTransportForTests(fake);
    try {
      expect(await ipc.EntityAPI.listAllAgents(["D:/Source"], "C:/Destination")).toEqual(agents);
      expect(fake.lastCall("list_all_agents")?.args).toEqual({
        projectPaths: ["D:/Source"], destinationProjectPath: "C:/Destination",
      });
      await ipc.EntityAPI.listAllAgents(["D:/Source"]);
      expect(fake.lastCall("list_all_agents")?.args).toEqual({ projectPaths: ["D:/Source"] });
      const sources = [{ agentRef: "_agent_one", sourceProjectPath: "D:/Source" }];
      await ipc.EntityAPI.createTeam("C:/Destination", "imported", ["_agent_one"], "_agent_one", [], [], sources);
      expect(fake.lastCall("create_team")?.args).toEqual({
        projectPath: "C:/Destination", name: "imported", agents: ["_agent_one"],
        coordinator: "_agent_one", repos: [], contextAlertPercentages: [], agentSources: sources,
      });
      await ipc.EntityAPI.createTeam("C:/Destination", "empty", [], "", [], [], []);
      expect(fake.lastCall("create_team")?.args.agentSources).toEqual([]);
    } finally {
      restore();
    }
  });

  it("adapts only missing or undefined alert fields to fresh empty arrays", async () => {
    const ipc = await import("./ipc");
    const fake = new FakeTransport();
    const legacy = { agents: ["_agent_one"], coordinator: "_agent_one", repos: [] };
    fake.resolve("get_team_config", legacy);
    const restore = ipc.__setTransportForTests(fake);
    try {
      const first = await ipc.EntityAPI.getTeamConfig("C:\\Project", "dev-team");
      const second = await ipc.EntityAPI.getTeamConfig("C:\\Project", "dev-team");
      expect(first.contextAlertPercentages).toEqual([]);
      expect(first.contextAlertPercentages).not.toBe(second.contextAlertPercentages);
      expect(Object.prototype.hasOwnProperty.call(legacy, "contextAlertPercentages")).toBe(false);

      const explicitUndefined = {
        ...legacy,
        contextAlertPercentages: undefined,
      };
      fake.resolve("get_team_config", explicitUndefined);
      const decoded = await ipc.EntityAPI.getTeamConfig("C:\\Project", "dev-team");
      expect(decoded.contextAlertPercentages).toEqual([]);
      expect(explicitUndefined.contextAlertPercentages).toBeUndefined();
    } finally {
      restore();
    }

    expect(fake.callsFor("get_team_config")[0]?.args).toEqual({
      projectPath: "C:\\Project",
      teamName: "dev-team",
    });
  });

  it("preserves product-invalid numeric rows in order and deep-clones valid transport data", async () => {
    const ipc = await import("./ipc");
    const fake = new FakeTransport();
    const raw = {
      agents: ["_agent_one"],
      coordinator: "_agent_one",
      repos: [{ url: "https://example.test/repo.git", agents: ["_agent_one"] }],
      contextAlertPercentages: [101, 50.5, 50.5, 25],
    };
    fake.resolve("get_team_config", raw);
    const restore = ipc.__setTransportForTests(fake);
    try {
      const decoded = await ipc.EntityAPI.getTeamConfig("C:\\Project", "dev-team");
      expect(decoded).toEqual(raw);
      expect(decoded).not.toBe(raw);
      expect(decoded.agents).not.toBe(raw.agents);
      expect(decoded.repos).not.toBe(raw.repos);
      expect(decoded.repos[0]).not.toBe(raw.repos[0]);
      expect(decoded.repos[0]?.agents).not.toBe(raw.repos[0]?.agents);
      expect(decoded.contextAlertPercentages).not.toBe(raw.contextAlertPercentages);

      decoded.agents.push("_agent_two");
      decoded.repos[0]?.agents.push("_agent_two");
      decoded.contextAlertPercentages.reverse();
      expect(raw.agents).toEqual(["_agent_one"]);
      expect(raw.repos[0]?.agents).toEqual(["_agent_one"]);
      expect(raw.contextAlertPercentages).toEqual([101, 50.5, 50.5, 25]);
    } finally {
      restore();
    }
  });

  it("rejects present unrepresentable alert data with the exact decoder error", async () => {
    const ipc = await import("./ipc");
    const fake = new FakeTransport();
    const restore = ipc.__setTransportForTests(fake);
    const message =
      "Invalid get_team_config response: contextAlertPercentages must be an array of finite numbers";
    try {
      for (const contextAlertPercentages of [
        null,
        {},
        "50",
        [50, "75"],
        [Number.NaN],
        [Number.POSITIVE_INFINITY],
      ]) {
        fake.resolve("get_team_config", {
          agents: [],
          coordinator: "_agent_one",
          repos: [],
          contextAlertPercentages,
        });
        await expect(
          ipc.EntityAPI.getTeamConfig("C:\\Project", "dev-team"),
        ).rejects.toThrow(message);
      }
    } finally {
      restore();
    }
  });

  it("rejects malformed roots and legacy fields with their exact boundary errors", async () => {
    const ipc = await import("./ipc");
    const fake = new FakeTransport();
    const restore = ipc.__setTransportForTests(fake);
    const cases: { response: unknown; message: string }[] = [
      {
        response: null,
        message: "Invalid get_team_config response: expected an object",
      },
      {
        response: [],
        message: "Invalid get_team_config response: expected an object",
      },
      {
        response: { agents: [1], coordinator: "_agent_one", repos: [] },
        message: "Invalid get_team_config response: agents must be an array of strings",
      },
      {
        response: { agents: [], coordinator: null, repos: [] },
        message: "Invalid get_team_config response: coordinator must be a string",
      },
      {
        response: { agents: [], coordinator: "_agent_one", repos: {} },
        message:
          "Invalid get_team_config response: repos must be an array of { url: string; agents: string[] }",
      },
      {
        response: {
          agents: [],
          coordinator: "_agent_one",
          repos: [{ url: 7, agents: [] }],
        },
        message:
          "Invalid get_team_config response: repos must be an array of { url: string; agents: string[] }",
      },
      {
        response: {
          agents: [],
          coordinator: "_agent_one",
          repos: [{ url: "https://example.test/repo.git", agents: [7] }],
        },
        message:
          "Invalid get_team_config response: repos must be an array of { url: string; agents: string[] }",
      },
    ];
    try {
      for (const testCase of cases) {
        fake.resolve("get_team_config", testCase.response);
        await expect(
          ipc.EntityAPI.getTeamConfig("C:\\Project", "dev-team"),
        ).rejects.toThrow(testCase.message);
      }
    } finally {
      restore();
    }
  });
});

describe("agent-update ipc contract", () => {
  afterEach(() => {
    vi.restoreAllMocks();
    vi.resetModules();
  });

  const NODE = {
    command: "codex",
    label: "Codex",
    updateCommands: ["codex update"],
    installBefore: { status: "installed", version: "1.0", path: "C:\\bin\\codex.cmd", seq: 0 },
  };

  it("AgentUpdateAPI.getOverview invokes get_agent_update_overview with no args", async () => {
    const ipc = await import("./ipc");
    const fake = new FakeTransport();
    const rows = [
      {
        key: "codex",
        label: "Codex",
        command: "codex",
        color: "#10b981",
        updateCommands: ["codex update"],
        install: { status: "checking", seq: 0 },
      },
    ];
    fake.resolve("get_agent_update_overview", rows);
    const restore = ipc.__setTransportForTests(fake);
    try {
      await expect(ipc.AgentUpdateAPI.getOverview()).resolves.toEqual(rows);
    } finally {
      restore();
    }
    expect(fake.callsFor("get_agent_update_overview")).toEqual([
      { cmd: "get_agent_update_overview", args: {} },
    ]);
  });

  it("the per-command, skip and install listeners subscribe to the exact event names and pass the payload through", async () => {
    const ipc = await import("./ipc");
    const fake = new FakeTransport();
    const restore = ipc.__setTransportForTests(fake);
    try {
      const started = vi.fn();
      const skipped = vi.fn();
      const finished = vi.fn();
      const install = vi.fn();
      const unlisteners = await Promise.all([
        ipc.onAgentUpdateCommandStarted(started),
        ipc.onAgentUpdateCommandSkipped(skipped),
        ipc.onAgentUpdateCommandFinished(finished),
        ipc.onAgentInstallStateChanged(install),
      ]);
      expect(fake.listensFor("agent_update_command_started")).toHaveLength(1);
      expect(fake.listensFor("agent_update_command_skipped")).toHaveLength(1);
      expect(fake.listensFor("agent_update_command_finished")).toHaveLength(1);
      expect(fake.listensFor("agent_install_state_changed")).toHaveLength(1);

      fake.emitFromBackend("agent_update_command_started", NODE);
      expect(started).toHaveBeenCalledTimes(1);
      expect(started).toHaveBeenCalledWith(NODE);

      fake.emitFromBackend("agent_update_command_skipped", { command: "pi", label: "Pi" });
      expect(skipped).toHaveBeenCalledWith({ command: "pi", label: "Pi" });

      const result = { command: "codex", label: "Codex", ok: false, error: "exit code 1" };
      fake.emitFromBackend("agent_update_command_finished", result);
      expect(finished).toHaveBeenCalledWith(result);

      const changed = { command: "codex", install: { status: "missing", detail: "'codex' was not found on PATH", seq: 3 } };
      fake.emitFromBackend("agent_install_state_changed", changed);
      expect(install).toHaveBeenCalledWith(changed);

      for (const unlisten of unlisteners) unlisten();
      fake.emitFromBackend("agent_update_command_started", NODE);
      expect(started).toHaveBeenCalledTimes(1);
    } finally {
      restore();
    }
  });

  it("onAgentUpdatePromptClosed and onAgentUpdatesStarted pass the payload through and map an absent payload to null", async () => {
    const ipc = await import("./ipc");
    const fake = new FakeTransport();
    const restore = ipc.__setTransportForTests(fake);
    try {
      const closed = vi.fn();
      const started = vi.fn();
      await ipc.onAgentUpdatePromptClosed(closed);
      await ipc.onAgentUpdatesStarted(started);
      expect(fake.listensFor("agent_update_prompt_closed")).toHaveLength(1);
      expect(fake.listensFor("agent_updates_started")).toHaveLength(1);

      fake.emitFromBackend("agent_update_prompt_closed", { command: "claude", label: "Claude" });
      expect(closed).toHaveBeenLastCalledWith({ command: "claude", label: "Claude" });
      fake.emitFromBackend("agent_update_prompt_closed", null);
      expect(closed).toHaveBeenLastCalledWith(null);
      fake.emitFromBackend("agent_update_prompt_closed", undefined);
      expect(closed).toHaveBeenLastCalledWith(null);

      fake.emitFromBackend("agent_updates_started", { nodes: [NODE] });
      expect(started).toHaveBeenLastCalledWith({ nodes: [NODE] });
      fake.emitFromBackend("agent_updates_started", null);
      expect(started).toHaveBeenLastCalledWith(null);
      fake.emitFromBackend("agent_updates_started", undefined);
      expect(started).toHaveBeenLastCalledWith(null);
    } finally {
      restore();
    }
  });
});
