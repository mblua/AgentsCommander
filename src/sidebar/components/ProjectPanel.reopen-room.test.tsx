// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { wireCentralViewListeners } from "../../main/listeners-central-view";
import { centralViewStore, __resetCentralViewStoreForTests } from "../../main/stores/centralView";
import { settingsStore } from "../../shared/stores/settings";
import { toastStore } from "../../shared/stores/toasts";
import type { TempRoomInfo } from "../../shared/temp-rooms";
import { FakeTransport } from "../../shared/testing/fake-transport";
import { resolveReplicaPickerCommands } from "../../shared/testing/replica-picker-fixture";
import {
  baseSettings, click, discovery, renderWithFakeTransport, session, waitFor,
} from "../../shared/testing/ui-harness";
import type { AcAgentReplica, AgentConfig, Session, TaskSnapshot } from "../../shared/types";
import { openingRoom, openRoom } from "../room-opener";
import { projectStore } from "../stores/project";
import { sessionsStore } from "../stores/sessions";
import { tempRoomsStore, tempRoomWorkgroup } from "../stores/temp-rooms";
import ProjectPanel from "./ProjectPanel";
import { installProjectPanelHooks } from "./ProjectPanel.testkit";
import TemporaryRoomsPanel from "./TemporaryRoomsPanel";

const host = vi.hoisted(() => ({ detached: [] as string[] }));
vi.mock("../../shared/platform", () => ({
  isTauri: true, isBrowser: false, isWindows: false, isQuestionsPage: false,
}));
vi.mock("@tauri-apps/api/webviewWindow", () => ({
  WebviewWindow: {
    getByLabel: async (label: string) => (host.detached.includes(label) ? { label } : null),
  },
}));

const PROJECT = "C:\\Project";
const ROOM_PATH = `${PROJECT}\\.ac\\room-1`;
const COORD_PATH = `${ROOM_PATH}\\__agent_lead`;
const COORD_SESSION = "room-1/lead";
const TEMP: TempRoomInfo = {
  name: "temp-room-tr01", path: "/cfg/temp-room-tr01", unleashed: false,
};
const PICKER = '[data-ac-testid="agentPicker.modal"]';

const agent = (id: string): AgentConfig => ({
  id, label: id, command: id, color: "#d97706", envs: [], isolatedHome: false,
});
const coordSession = (status: Session["status"]): Session =>
  session({ id: "s-1", name: COORD_SESSION, workingDirectory: COORD_PATH, status });
const tempSession = (status: Session["status"]): Session =>
  session({ id: "t-1", name: TEMP.name, workingDirectory: TEMP.path, status });
const switchedTo = (fake: FakeTransport) => fake.callsFor("switch_session").map((c) => c.args.id);
const picker = () => document.body.querySelector(PICKER);
const toastTexts = () => toastStore.items.map((toast) => toast.message);

describe("opening a room from outside its row", () => {
  installProjectPanelHooks();
  let fake: FakeTransport;
  const cleanups: (() => void)[] = [];

  beforeEach(() => {
    vi.spyOn(console, "error").mockImplementation(() => {});
    host.detached = [];
    __resetCentralViewStoreForTests();
    tempRoomsStore.resetForTests();
    fake = new FakeTransport();
    fake.resolve("new_project", { path: PROJECT, registered: true, created: false });
    fake.resolve("list_temp_rooms", [TEMP]);
    fake.resolve("list_unresolved_loop_targets", []);
    fake.resolve("task_get_snapshot_at", {
      workgroupRoot: ROOM_PATH, task: null, taskTitle: null, description: "", status: null,
      revision: "topic:0", statusRecord: null, tailIncomplete: false,
    } satisfies TaskSnapshot);
    fake.resolve("focus_main_window", null);
    fake.resolve("switch_session", null);
    fake.resolve("create_session", session({ id: "created" }));
    // The backend may answer with another id than the one it was asked for.
    fake.resolve("restart_session", session({ id: "woken" }));
    resolveReplicaPickerCommands(fake, COORD_PATH);
  });
  afterEach(() => {
    cleanups.splice(0).forEach((cleanup) => cleanup());
    __resetCentralViewStoreForTests();
    tempRoomsStore.resetForTests();
    vi.restoreAllMocks();
  });

  async function mount(
    opts: { coord?: Partial<AcAgentReplica>; sessions?: Session[]; tempAgent?: string } = {}
  ) {
    const helper = {
      name: "dev", path: `${ROOM_PATH}\\__agent_dev`, repoPaths: [], isCoordinator: false,
      currentCodingAgentId: "codex",
    };
    const lead = { name: "lead", path: COORD_PATH, repoPaths: [], isCoordinator: true };
    fake.resolve("discover_project", discovery({
      workgroups: [{
        name: "room-1", path: ROOM_PATH, task: null, agents: [helper, { ...lead, ...opts.coord }],
      }],
    }));
    const settings = baseSettings({ agents: [agent("claude"), agent("codex")] });
    fake.resolve("get_settings", {
      ...settings,
      tempRoomAgent: opts.tempAgent && { agentId: opts.tempAgent, requestedProfile: "B" },
    });
    sessionsStore.setSessions(opts.sessions ?? []);
    const rendered = renderWithFakeTransport(
      () => [<TemporaryRoomsPanel />, <ProjectPanel />], fake
    );
    cleanups.push(rendered.cleanup);
    await settingsStore.load();
    await projectStore.createAndLoad(PROJECT);
    await waitFor(() => {
      expect(rendered.root.textContent).toContain("lead");
      expect(tempRoomsStore.rooms()).toHaveLength(1);
    });
    return rendered;
  }
  const openProjectRoom = () => openRoom("project", projectStore.projects[0].workgroups[0]);
  const openTemporaryRoom = () => openRoom("temporary", tempRoomWorkgroup(TEMP));

  it("shows the terminal of a live room and starts nothing", async () => {
    await mount({ sessions: [coordSession("idle")] });
    await openProjectRoom();
    expect(switchedTo(fake)).toEqual(["s-1"]);
    expect(fake.callsFor("focus_main_window")).toHaveLength(1);
    expect(fake.callsFor("create_session")).toHaveLength(0);
    expect(fake.callsFor("restart_session")).toHaveLength(0);
  });

  it("restarts a sleeping room, resuming it, and shows the session it got back", async () => {
    await mount({ sessions: [coordSession({ exited: 0 })] });
    await openProjectRoom();
    expect(fake.callsFor("restart_session")).toHaveLength(1);
    expect(fake.lastCall("restart_session")!.args).toMatchObject({
      id: "s-1", agentId: null, skipAutoResume: false,
    });
    expect(switchedTo(fake)).toEqual(["woken"]);
    expect(fake.callsFor("create_session")).toHaveLength(0);
  });

  it.each([
    ["current", { currentCodingAgentId: "codex", preferredAgentId: "claude" }, "codex"],
    ["preferred", { preferredAgentId: "codex" }, "codex"],
  ])("starts a closed room with its %s agent and profile, without a picker", async (
    _name, saved, agentId
  ) => {
    await mount({
      coord: { ...saved, currentProfile: "C", manuallyClosedAt: "2026-12-01T00:00:00.000Z" },
    });
    await openProjectRoom();
    expect(fake.callsFor("create_session")).toHaveLength(1);
    expect(fake.lastCall("create_session")!.args).toMatchObject({
      cwd: COORD_PATH, sessionName: COORD_SESSION, agentId, requestedProfile: "C",
      gitRepos: [], skipAutoResume: false,
    });
    expect(switchedTo(fake)).toEqual(["created"]);
    expect(picker()).toBeNull();
  });

  it("does not ask to resume a room that was never closed", async () => {
    await mount({ coord: { currentCodingAgentId: "codex" } });
    await openProjectRoom();
    expect(fake.lastCall("create_session")!.args.skipAutoResume).toBeNull();
  });

  it("shows the picker for a closed room without a saved agent", async () => {
    await mount();
    await openProjectRoom();
    await waitFor(() => expect(picker()).not.toBeNull());
    expect(fake.callsFor("create_session")).toHaveLength(0);
    expect(openingRoom()).toEqual([]);
  });

  it("shows the picker when the saved agent was deleted after the discovery", async () => {
    await mount({ coord: { currentCodingAgentId: "codex" } });
    fake.resolve("get_settings", baseSettings({ agents: [agent("claude")] }));
    await openProjectRoom();
    await waitFor(() => expect(picker()).not.toBeNull());
    expect(fake.callsFor("create_session")).toHaveLength(0);
  });

  it("shows the session that opened while the settings were read", async () => {
    await mount({ coord: { currentCodingAgentId: "codex" } });
    fake.onInvoke("get_settings", () => {
      sessionsStore.setSessions([coordSession("idle")]);
      return baseSettings({ agents: [agent("codex")] });
    });
    await openProjectRoom();
    expect(switchedTo(fake)).toEqual(["s-1"]);
    expect(fake.callsFor("create_session")).toHaveLength(0);
  });

  it("creates one session for two requests in a row", async () => {
    await mount({ coord: { currentCodingAgentId: "codex" } });
    await Promise.all([openProjectRoom(), openProjectRoom()]);
    expect(fake.callsFor("create_session")).toHaveLength(1);
  });

  it.each([
    ["live", "switch_session", { sessions: [coordSession("idle")] }],
    ["sleeping", "restart_session", { sessions: [coordSession({ exited: 0 })] }],
    ["closed", "create_session", { coord: { currentCodingAgentId: "codex" } }],
  ])("shows one toast when a %s room fails to open, and allows another try", async (
    _name, command, opts
  ) => {
    await mount(opts);
    fake.reject(command, "it broke");
    await openProjectRoom();
    expect(toastTexts()).toEqual(["it broke"]);
    expect(openingRoom()).toEqual([]);
    await openProjectRoom();
    expect(fake.callsFor(command)).toHaveLength(2);
  });

  it("brings the terminal forward when the session was already the active one", async () => {
    await mount({ sessions: [coordSession("active")] });
    // The backend answers a switch to the active session with this event only.
    fake.onInvoke("switch_session", ({ id }) => {
      fake.emitFromBackend("session_view_requested", { id });
      return null;
    });
    cleanups.push(...(await wireCentralViewListeners()));
    centralViewStore.showBrowser();
    await openProjectRoom();
    expect(switchedTo(fake)).toEqual(["s-1"]);
    expect(centralViewStore.view).toBe("terminal");
  });

  it("asks for a detached terminal window and leaves the central view alone", async () => {
    host.detached = ["terminal-s1"];
    await mount({ sessions: [coordSession("idle")] });
    cleanups.push(...(await wireCentralViewListeners()));
    centralViewStore.showBrowser();
    await openProjectRoom();
    // The backend focuses the detached window when it gets this switch.
    expect(switchedTo(fake)).toEqual(["s-1"]);
    expect(fake.callsFor("focus_main_window")).toHaveLength(0);
    expect(centralViewStore.view).toBe("browser");
  });

  it("keeps the picker for a click on the row of a room without a session", async () => {
    const { root } = await mount({ coord: { currentCodingAgentId: "codex" } });
    const row = [...root.querySelectorAll(".replica-item")]
      .find((item) => item.textContent?.includes("lead"));
    click(row!);
    await waitFor(() => expect(picker()).not.toBeNull());
    expect(fake.callsFor("create_session")).toHaveLength(0);
  });

  describe("temporary rooms", () => {
    it("shows a live one", async () => {
      await mount({ sessions: [tempSession("idle")] });
      await openTemporaryRoom();
      expect(switchedTo(fake)).toEqual(["t-1"]);
      expect(fake.callsFor("restart_session")).toHaveLength(0);
    });

    it("restarts a sleeping one", async () => {
      await mount({ sessions: [tempSession({ exited: 0 })] });
      await openTemporaryRoom();
      expect(fake.lastCall("restart_session")!.args.id).toBe("t-1");
      expect(switchedTo(fake)).toEqual(["woken"]);
    });

    it("starts a closed one with the saved agent and profile", async () => {
      await mount({ tempAgent: "codex" });
      await openTemporaryRoom();
      expect(fake.lastCall("create_session")!.args).toMatchObject({
        cwd: TEMP.path, sessionName: TEMP.name, agentId: "codex", requestedProfile: "B",
      });
      expect(picker()).toBeNull();
    });

    it("shows a toast when a live one cannot be shown", async () => {
      await mount({ sessions: [tempSession("idle")] });
      fake.reject("switch_session", "it broke");
      await openTemporaryRoom();
      expect(toastTexts()).toEqual(["it broke"]);
    });

    it("stops opening when the panel goes away with the picker unanswered", async () => {
      const { cleanup } = await mount();
      const opening = openTemporaryRoom();
      await waitFor(() => expect(picker()).not.toBeNull());
      expect(openingRoom()).toEqual([TEMP.path]);
      cleanups.splice(0);
      cleanup();
      await opening;
      expect(openingRoom()).toEqual([]);
    });
  });
});
