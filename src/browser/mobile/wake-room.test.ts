// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { __setTransportForTests } from "../../shared/ipc";
import type { SettingsWithTempRoom, TempRoomInfo } from "../../shared/temp-rooms";
import { FakeTransport } from "../../shared/testing/fake-transport";
import {
  resetUiStoresForTests,
  session,
  settingsSnapshot,
} from "../../shared/testing/ui-harness";
import type { AcAgentReplica, AcWorkgroup, AgentConfig } from "../../shared/types";
import { wakeMobileTarget } from "./wake-room";

const AGENT_CODEX: AgentConfig = {
  id: "agent-codex",
  label: "Codex",
  command: "codex",
  color: "#00d4ff",
  isolatedHome: false,
  envs: [],
};

const AGENT_CLAUDE: AgentConfig = {
  id: "agent-claude",
  label: "Claude",
  command: "claude",
  color: "#f97316",
  isolatedHome: false,
  envs: [],
};

const WORKGROUP: AcWorkgroup = {
  name: "room-1-mobile",
  path: "/proj/.ac/room-1-mobile",
  task: "Build mobile UI",
  taskTitle: "Build mobile UI",
  agents: [],
};

function makeReplica(overrides: Partial<AcAgentReplica> = {}): AcAgentReplica {
  return {
    name: "lead",
    path: "/proj/.ac/room-1-mobile/__agent_lead",
    repoPaths: ["/proj/.ac/room-1-mobile/repo-app"],
    isCoordinator: true,
    currentCodingAgentId: AGENT_CODEX.id,
    currentProfile: "A",
    ...overrides,
  };
}

function makeTempRoom(overrides: Partial<TempRoomInfo> = {}): TempRoomInfo {
  return {
    name: "temp-room-tr07",
    path: "/cfg/temp-rooms/temp-room-tr07",
    unleashed: false,
    taskTitle: "Quick scratch",
    ...overrides,
  };
}

function makeSettings(
  agents: AgentConfig[],
  tempRoomAgent?: SettingsWithTempRoom["tempRoomAgent"],
): SettingsWithTempRoom {
  return {
    ...settingsSnapshot({ agents }),
    ...(tempRoomAgent ? { tempRoomAgent } : {}),
  };
}

describe("wakeMobileTarget (P06)", () => {
  let fake: FakeTransport;
  let restoreTransport: () => void;

  beforeEach(() => {
    resetUiStoresForTests();
    fake = new FakeTransport();
    restoreTransport = __setTransportForTests(fake);
  });

  afterEach(() => {
    restoreTransport();
    resetUiStoresForTests();
  });

  it("branch 1: wakes Root Agent with activateAfter false and zero switch_session", async () => {
    const created = session({
      id: "root-new",
      name: "Root Agent",
      isRootAgent: true,
      status: "running",
    });
    fake.resolve("create_root_agent_session", created);

    const result = await wakeMobileTarget({ isRootAgent: true });

    expect(result).toEqual(created);
    expect(fake.callsFor("create_root_agent_session")).toEqual([
      {
        cmd: "create_root_agent_session",
        args: {
          agentId: null,
          requestedProfile: null,
          activateAfter: false,
        },
      },
    ]);
    expect(fake.callsFor("switch_session")).toEqual([]);
  });

  it("branch 2: restarts exited session with skipAutoResume and activateAfter false", async () => {
    const restarted = session({ id: "sess-new", status: "running" });
    fake.resolve("restart_session", restarted);

    const result = await wakeMobileTarget({
      isRootAgent: false,
      existingSessionId: "sess-old",
    });

    expect(result).toEqual(restarted);
    expect(fake.callsFor("restart_session")).toEqual([
      {
        cmd: "restart_session",
        args: {
          id: "sess-old",
          agentId: null,
          requestedProfile: null,
          skipAutoResume: false,
          activateAfter: false,
        },
      },
    ]);
    expect(fake.callsFor("switch_session")).toEqual([]);
  });

  it("branch 3: wakes dormant replica via SettingsAPI.get and resumes closed", async () => {
    const created = session({ id: "replica-live", status: "running" });
    const replica = makeReplica({ autoClosedAt: "2026-12-28T10:00:00.000Z" });
    fake.resolve("get_settings", makeSettings([AGENT_CODEX]));
    fake.resolve("create_session", created);

    const result = await wakeMobileTarget({
      isRootAgent: false,
      isTempRoom: false,
      room: WORKGROUP,
      replica,
    });

    expect(result).toEqual(created);
    expect(fake.callsFor("get_settings")).toHaveLength(1);
    const call = fake.lastCall("create_session");
    expect(call?.args).toMatchObject({
      cwd: replica.path,
      sessionName: "room-1-mobile/lead",
      agentId: AGENT_CODEX.id,
      requestedProfile: "A",
      gitRepos: [{ label: "app", sourcePath: "/proj/.ac/room-1-mobile/repo-app" }],
      skipAutoResume: false,
      activateAfter: false,
    });
    expect(fake.callsFor("switch_session")).toEqual([]);
  });

  it("branch 3: uses preferredAgentId and leaves skipAutoResume null when fresh", async () => {
    const created = session({ id: "replica-fresh", status: "running" });
    const replica = makeReplica({
      currentCodingAgentId: undefined,
      preferredAgentId: AGENT_CLAUDE.id,
      currentProfile: undefined,
    });
    fake.resolve("get_settings", makeSettings([AGENT_CLAUDE]));
    fake.resolve("create_session", created);

    await wakeMobileTarget({ room: WORKGROUP, replica });

    expect(fake.lastCall("create_session")?.args).toMatchObject({
      agentId: AGENT_CLAUDE.id,
      requestedProfile: null,
      skipAutoResume: null,
      activateAfter: false,
    });
    expect(fake.callsFor("switch_session")).toEqual([]);
  });

  it("branch 4: creates dormant temp room from SettingsAPI.get tempRoomAgent", async () => {
    const tempRoom = makeTempRoom();
    const created = session({
      id: "temp-live",
      name: tempRoom.name,
      workingDirectory: tempRoom.path,
      status: "running",
    });
    fake.resolve(
      "get_settings",
      makeSettings([AGENT_CODEX], { agentId: AGENT_CODEX.id, requestedProfile: "B" }),
    );
    fake.resolve("create_session", created);

    const result = await wakeMobileTarget({
      isRootAgent: false,
      isTempRoom: true,
      tempRoom,
      room: { ...WORKGROUP, name: tempRoom.name, path: tempRoom.path },
      replica: makeReplica({ currentCodingAgentId: undefined }),
    });

    expect(result).toEqual(created);
    expect(fake.callsFor("get_settings")).toHaveLength(1);
    expect(fake.lastCall("create_session")?.args).toMatchObject({
      cwd: tempRoom.path,
      sessionName: tempRoom.name,
      agentId: AGENT_CODEX.id,
      requestedProfile: "B",
      activateAfter: false,
    });
    expect(fake.callsFor("switch_session")).toEqual([]);
  });

  it("throws a clear English error when a dormant replica has no configured agent", async () => {
    fake.resolve("get_settings", makeSettings([AGENT_CLAUDE]));
    const replica = makeReplica({ currentCodingAgentId: "removed-agent" });

    await expect(wakeMobileTarget({ room: WORKGROUP, replica })).rejects.toThrow(
      /No configured coding agent/i,
    );
    expect(fake.callsFor("create_session")).toEqual([]);
    expect(fake.callsFor("switch_session")).toEqual([]);
  });

  it("throws a clear English error when tempRoomAgent is missing or removed", async () => {
    fake.resolve("get_settings", makeSettings([AGENT_CODEX]));

    await expect(
      wakeMobileTarget({ isTempRoom: true, tempRoom: makeTempRoom() }),
    ).rejects.toThrow(/No configured coding agent/i);
    expect(fake.callsFor("create_session")).toEqual([]);
    expect(fake.callsFor("switch_session")).toEqual([]);
  });
});
