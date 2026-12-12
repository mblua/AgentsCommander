// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import ProjectPanel from "./ProjectPanel";
import { FakeTransport } from "../../shared/testing/fake-transport";
import { resolveReplicaPickerCommands } from "../../shared/testing/replica-picker-fixture";
import * as ui from "../../shared/testing/ui-harness";
import { settingsStore } from "../../shared/stores/settings";
import { toastStore, type ToastKind } from "../../shared/stores/toasts";
import type { AcAgentReplica, AgentConfig, Session } from "../../shared/types";
import { projectStore } from "../stores/project";
import { sessionsStore } from "../stores/sessions";
import { automationIdPart } from "./replica-repo-badges";

// Unleash and Leash in the menu of a replica without a session.

const { click, waitFor } = ui;
const projectPath = String.raw`C:\Project`;
const roomName = "wg-1-dev-team";
const roomPath = String.raw`${projectPath}\.ac\wg-1-dev-team`;
const name = "dev-rust";
const path = String.raw`${roomPath}\__agent_dev-rust`;
const siblingPath = String.raw`${roomPath}\__agent_dev-web`;
const rowId = `replica.row.workgroups.${automationIdPart(path)}`;
const itemId = `replica.inactive.${automationIdPart(path)}.menu.unleash`;

const APPLY = "apply_coding_agent_profile_selection";
const LIST = "list_sessions";
const SET = "set_replica_unleashed";
const CREATE = "create_session";
const SWITCH = "switch_session";
const RESTART = "restart_session";

const NO_CHANGE = "This action did not change Unleash or create a session.";
const E1 = `${name} is no longer available. ${NO_CHANGE}`;
const E2 = `Could not check whether ${name} already has a session: boom. ${NO_CHANGE}`;
const E3 =
  `A session was found for ${name}. ${NO_CHANGE} Use that session's menu instead.`;
const E4 =
  `Another Unleash or Leash action is in progress for ${name}. ${NO_CHANGE} ` +
  "Try again when it finishes.";
const E5 =
  `Could not confirm that Unleash was turned on for ${name}: boom. ` +
  "This action did not create a session.";
const E6 =
  `Unleash was turned on for ${name}, but its sessions could not be checked: boom. ` +
  "This action did not create a session.";
const E7 =
  `${name} is no longer available. Unleash was turned on earlier, ` +
  "but this action did not create a session.";
const E8 =
  `Unleash was turned on for ${name}, but a session was then found. ` +
  "This action did not create another one. If the row still shows the Unleash halo, " +
  "use Restart Session to apply Unleash.";
const E9 = `Unleash was turned on for ${name}, but starting it returned an error: boom`;
const E10 = `${name} was started, but its terminal could not be shown: boom`;
const E11 =
  `Could not check whether ${name} has a session: boom. This action did not change Unleash.`;
const E12 =
  `A session was found in ${name}'s folder. This action did not change Unleash. ` +
  "If the row's menu offers Restart Session and Leash, choose Leash there; " +
  "it also restarts the session. Otherwise, close that session and try again.";
const E13 = `Could not confirm that Leash was saved for ${name}: boom`;

type Step = () => unknown;
interface Deferred {
  step: Step;
  resolve: (value?: unknown) => void;
  reject: (reason: string) => void;
}

const boom: Step = () => {
  throw "boom";
};
const flush = () => new Promise((resolve) => setTimeout(resolve, 0));
async function settle() {
  for (let i = 0; i < 5; i += 1) await flush();
}
const q = <T extends HTMLElement = HTMLElement>(id: string) =>
  document.querySelector<T>(`[data-ac-testid="${id}"]`);
const picker = () => q("agentPicker.modal");
const dialog = () => q("unleashConfirm.modal");
const toasts = () => toastStore.items.map((toast) => toast.message);
const KIND = new Map<string, ToastKind>([
  [E1, "warning"], [E2, "error"], [E3, "warning"], [E4, "warning"],
  [E5, "error"], [E6, "error"], [E7, "warning"], [E8, "warning"],
  [E9, "error"], [E10, "error"], [E11, "error"], [E12, "warning"],
  [E13, "error"],
]);
const expectToasts = (...expected: string[]) =>
  waitFor(() =>
    expect(toastStore.items.map((t) => [t.kind, t.message])).toEqual(
      expected.map((m) => [KIND.get(m), m])
    )
  );

const target = (overrides: Partial<Session> = {}) =>
  ui.session({
    id: "target-session",
    name: `${roomName}/${name}`,
    workingDirectory: path,
    ...overrides,
  });
const sibling = () =>
  target({ id: "sibling", name: `${roomName}/dev-web`, workingDirectory: siblingPath });
const exited = () => target({ status: { exited: 0 } });
const renamed = () => target({ name: "renamed" });
const verbatim = () => target({ workingDirectory: `\\\\?\\${path}` });

const claude: AgentConfig = {
  id: "claude",
  label: "Claude Code",
  command: "claude",
  color: "#d97706",
  envs: [],
  isolatedHome: false,
};

describe("ProjectPanel Unleash without a session", () => {
  let cleanupDom: () => void;
  let rendered: ReturnType<typeof ui.renderWithFakeTransport> | null = null;
  let fake: FakeTransport;
  let replica: AcAgentReplica | null;
  let steps: Map<string, Step[]>;

  beforeEach(() => {
    cleanupDom = ui.installBrowserDomStubs();
    ui.resetUiStoresForTests();
    steps = new Map();
  });

  afterEach(() => {
    rendered?.cleanup();
    rendered = null;
    cleanupDom();
    ui.resetUiStoresForTests();
    document.body.replaceChildren();
  });

  /** Queues replies; a step that gives undefined falls back to the default reply. */
  function queue(cmd: string, ...added: Step[]) {
    steps.set(cmd, [...(steps.get(cmd) ?? []), ...added]);
  }

  function pause(cmd: string): Deferred {
    let resolve!: Deferred["resolve"];
    let reject!: Deferred["reject"];
    const promise = new Promise<unknown>((res, rej) => {
      resolve = res;
      reject = rej;
    });
    const deferred = { step: () => promise, resolve, reject };
    queue(cmd, deferred.step);
    return deferred;
  }

  function discovered() {
    const other: AcAgentReplica = {
      name: "dev-web",
      path: siblingPath,
      repoPaths: [],
      isCoordinator: false,
    };
    return ui.discovery({
      workgroups: [
        {
          name: roomName,
          path: roomPath,
          task: null,
          taskTitle: "Clean",
          agents: replica ? [replica, other] : [other],
        },
      ],
    });
  }

  async function setup(overrides: Partial<AcAgentReplica> = {}, agent = claude) {
    replica = {
      name,
      path,
      repoPaths: [],
      isCoordinator: false,
      currentCodingAgentId: agent.id,
      currentProfile: "A",
      savedPair: null,
      selectionState: "unlocked",
      ...overrides,
    };
    const defaults = new FakeTransport();
    resolveReplicaPickerCommands(defaults, path);
    defaults.resolve(LIST, []);
    defaults.resolve(SET, undefined);
    defaults.resolve(SWITCH, null);
    defaults.resolve(CREATE, target({ id: "created" }));

    fake = new FakeTransport();
    resolveReplicaPickerCommands(fake, path);
    fake.resolve("new_project", { path: projectPath, registered: true, created: false });
    fake.onInvoke("discover_project", discovered);
    fake.onInvoke("task_get_snapshot_at", (args) => ({
      workgroupRoot: String(args.workgroupRoot),
      task: null,
      taskTitle: "Clean",
      description: "",
      status: null,
      revision: "topic:0",
      statusRecord: null,
      tailIncomplete: false,
    }));
    const cell = { enabled: true, command: "", env: {}, notes: "" };
    fake.resolve(
      "get_settings",
      ui.baseSettings({
        agents: [agent],
        codingAgentProfiles: {
          schemaVersion: 2,
          profileSlots: { A: { label: "" }, B: { label: "" } },
          defaultProfileByAgent: {},
          profilesByAgent: { [agent.id]: { B: cell } },
          profileLabelsByAgent: {},
        },
      })
    );
    for (const cmd of [APPLY, LIST, SET, CREATE, SWITCH]) {
      fake.onInvoke(cmd, async (args) => {
        const reply = await steps.get(cmd)?.shift()?.();
        return reply === undefined ? defaults.invoke(cmd, args) : reply;
      });
    }
    rendered = ui.renderWithFakeTransport(() => <ProjectPanel />, fake);
    await settingsStore.load();
    await projectStore.createAndLoad(projectPath);
    await waitFor(() => expect(q(rowId)).not.toBeNull());
  }

  async function refresh(changes: Partial<AcAgentReplica> | null) {
    replica = changes && replica ? { ...replica, ...changes } : null;
    await projectStore.reloadProject(projectPath);
    await flush();
  }

  const count = (cmd: string) => fake.callsFor(cmd).length;
  const stored = () => fake.callsFor(SET).map((call) => call.args.unleashed);
  const called = (cmd: string, times = 1) =>
    waitFor(() => expect(count(cmd)).toBe(times));
  const order = (...cmds: string[]) =>
    fake.calls.map((call) => call.cmd).filter((cmd) => cmds.includes(cmd));

  function reset() {
    fake.clearCalls();
    toastStore.clear();
  }

  async function openItem(label: "Unleash" | "Leash") {
    ui.contextMenu(q(rowId)!);
    await waitFor(() => expect(q(itemId)).not.toBeNull());
    await flush();
    const item = q<HTMLButtonElement>(itemId)!;
    expect(item.textContent!.trim().split(/\s+/).at(-1)).toBe(label);
    return item;
  }

  const chooseLeash = async () => click(await openItem("Leash"));

  async function openDialog() {
    click(await openItem("Unleash"));
    await waitFor(() => expect(dialog()).not.toBeNull());
  }

  async function confirmDialog() {
    click(q("unleashConfirm.confirm")!);
    await waitFor(() => {
      expect(dialog()).toBeNull();
      expect(q<HTMLButtonElement>("agentPicker.apply")?.disabled).toBe(false);
    });
  }

  async function openPicker() {
    await openDialog();
    await confirmDialog();
  }

  const apply = () => click(q("agentPicker.apply")!);

  async function start() {
    await openPicker();
    apply();
  }

  const escapePicker = () =>
    q("agentPicker.overlay")!.dispatchEvent(
      new KeyboardEvent("keydown", { key: "Escape", bubbles: true })
    );

  function expectNothingStarted() {
    expect(stored()).toEqual([]);
    expect(count(CREATE)).toBe(0);
  }

  /** Leash with an empty list must store false, so the guard is free. */
  async function expectLeashWorks() {
    reset();
    await chooseLeash();
    await waitFor(() => expect(stored()).toEqual([false]));
    await settle();
    expect(order(LIST, SET, CREATE, RESTART)).toEqual([LIST, SET]);
    expect(toasts()).toEqual([]);
  }

  /** A whole new start must work, so the guard is free. */
  async function expectStartWorks() {
    reset();
    await start();
    await called(SWITCH);
    expect(stored()).toEqual([true]);
    expect(count(CREATE)).toBe(1);
    expect(toasts()).toEqual([]);
  }

  describe("1. menu item", () => {
    const container: AgentConfig = { ...claude, backend: { kind: "containerTransport" } };

    it.each([
      ["Unleash", false, claude],
      ["Leash", true, claude],
      ["Unleash", false, container],
      ["Leash", true, container],
    ] as const)("is enabled and last: %s (unleashed=%s)", async (label, unleashed, agent) => {
      await setup({ unleashed }, agent);
      const item = await openItem(label);
      expect(item.disabled).toBe(false);
      expect(item.getAttribute("data-ac-state")).toBe(unleashed ? "unleashed" : "leashed");
      const buttons = document.querySelectorAll(".session-context-menu button");
      expect(Array.from(buttons).at(-1)).toBe(item);
    });

    it("Leash lists, stores false and does nothing else", async () => {
      await setup({ unleashed: true });
      await expectLeashWorks();
      expect(fake.lastCall(SET)!.args).toEqual({ replicaPath: path, unleashed: false });
      expect(dialog()).toBeNull();
      await openItem("Unleash");
    });
  });

  it("2. opens the dialog, then the target's picker with Apply enabled", async () => {
    await setup();
    await openDialog();
    expect(dialog()!.textContent).toContain(`Unleash ${name}?`);
    expect(picker()).toBeNull();
    await confirmDialog();
    const previews = fake.callsFor("preview_coding_agent_profile_selection");
    expect(previews.length).toBeGreaterThan(0);
    for (const call of previews) {
      expect(call.args.request).toMatchObject({ targetReplicaPath: path });
    }
  });

  it.each([{}, { autoClosedAt: "2026-06-24T00:00:00.000Z" }])(
    "3. checks, stores, checks, creates and shows: %j",
    async (overrides) => {
      await setup(overrides);
      await openPicker();
      click(q("agentPicker.profile.B")!);
      await waitFor(() =>
        expect(q<HTMLButtonElement>("agentPicker.apply")!.disabled).toBe(false)
      );
      apply();
      await called(SWITCH);
      await settle();
      expect(order(APPLY, LIST, SET, CREATE, SWITCH)).toEqual([
        APPLY, LIST, SET, LIST, CREATE, SWITCH,
      ]);
      expect(fake.lastCall(SET)!.args).toEqual({ replicaPath: path, unleashed: true });
      expect(fake.lastCall(CREATE)!.args).toMatchObject({
        cwd: path,
        sessionName: `${roomName}/${name}`,
        agentId: "claude",
        requestedProfile: "B",
        gitRepos: [],
        skipAutoResume: null,
      });
      expect(fake.lastCall(SWITCH)!.args).toEqual({ id: "created" });
      expect(picker()).toBeNull();
      expect(toasts()).toEqual([]);
    }
  );

  it.each(["dialog", "picker Cancel", "picker Escape"])(
    "4. cancelling does nothing: %s",
    async (where) => {
      await setup();
      await openDialog();
      if (where === "dialog") {
        click(q("unleashConfirm.cancel")!);
      } else {
        await confirmDialog();
        if (where === "picker Escape") escapePicker();
        else click(q("agentPicker.cancel")!);
      }
      await settle();
      expect(dialog()).toBeNull();
      expect(picker()).toBeNull();
      expect(order(APPLY, LIST, SET, CREATE)).toEqual([]);
      expect(toasts()).toEqual([]);
    }
  );

  describe("5. check 1", () => {
    it.each<[string, Step, string]>([
      ["running", () => [target()], E3],
      ["exited", () => [exited()], E3],
      ["verbatim path", () => [verbatim()], E3],
      ["rejected", boom, E2],
    ])("stops before storing: %s", async (_label, reply, message) => {
      await setup();
      queue(LIST, reply);
      await start();
      await expectToasts(message);
      await settle();
      expect(picker()).toBeNull();
      expect(count(LIST)).toBe(1);
      expectNothingStarted();
    });

    it.each<[string, () => Session]>([
      ["a sibling's session", sibling],
      ["a renamed session in the folder", renamed],
    ])("continues with %s in both lists", async (_label, make) => {
      await setup();
      queue(LIST, () => [make()], () => [make()]);
      await start();
      await called(SWITCH);
      expect(stored()).toEqual([true]);
      expect(count(LIST)).toBe(2);
      expect(count(CREATE)).toBe(1);
      expect(toasts()).toEqual([]);
    });
  });

  it.each<[string, Step, string]>([
    ["running", () => [target()], E8],
    ["exited", () => [exited()], E8],
    ["rejected", boom, E6],
  ])("6. check 2 keeps the flag and releases the guard: %s", async (_label, reply, message) => {
    await setup();
    queue(LIST, () => [], reply);
    await start();
    await expectToasts(message);
    await settle();
    expect(stored()).toEqual([true]);
    expect(count(CREATE)).toBe(0);
    await expectLeashWorks();
  });

  describe("7. Escape", () => {
    it.each([
      ["picker apply", APPLY, "resolve"],
      ["check 1", LIST, "resolve"],
      ["check 1", LIST, "reject"],
    ] as const)("stops the start during %s (%s, %s)", async (_label, cmd, outcome) => {
      await setup();
      const pending = pause(cmd);
      await start();
      await called(cmd);
      escapePicker();
      expect(picker()).toBeNull();
      if (outcome === "resolve") pending.resolve();
      else pending.reject("boom");
      await settle();
      expect(count(LIST)).toBe(cmd === LIST ? 1 : 0);
      expectNothingStarted();
      expect(toasts()).toEqual([]);
    });

    it.each<[string, (pending: Deferred) => void]>([
      ["empty", (pending) => pending.resolve([])],
      ["with a session", (pending) => pending.resolve([target()])],
      ["rejected", (pending) => pending.reject("boom")],
    ])("an old check never acts for a reopened picker: %s", async (_label, finish) => {
      await setup();
      const pending = pause(LIST);
      await start();
      await called(LIST);
      escapePicker();
      await openPicker();
      const reopened = picker();
      finish(pending);
      await settle();
      expect(picker()).toBe(reopened);
      expectNothingStarted();
      expect(toasts()).toEqual([]);
    });
  });

  describe("8. refresh", () => {
    const fresh = { repoPaths: [String.raw`C:\repos\repo-fresh`] };

    async function expectFreshCreate() {
      await called(SWITCH);
      expect(count(CREATE)).toBe(1);
      expect(fake.lastCall(CREATE)!.args).toMatchObject({
        cwd: path,
        gitRepos: [{ label: "fresh", sourcePath: fresh.repoPaths[0] }],
      });
      expect(toasts()).toEqual([]);
    }

    it("keeps the dialog open", async () => {
      await setup();
      await openDialog();
      const before = dialog();
      await refresh(fresh);
      expect(dialog()).toBe(before);
      await confirmDialog();
      apply();
      await expectFreshCreate();
    });

    it("keeps the picker mounted", async () => {
      await setup();
      await openPicker();
      const before = picker();
      await refresh(fresh);
      expect(picker()).toBe(before);
      apply();
      await expectFreshCreate();
    });

    it.each([
      ["check 1", LIST, 0],
      ["storing", SET, 0],
      ["check 2", LIST, 1],
    ] as const)("uses the new data after %s", async (_label, cmd, earlier) => {
      await setup();
      if (earlier) queue(cmd, () => []);
      const pending = pause(cmd);
      await start();
      await called(cmd, earlier + 1);
      await refresh(fresh);
      pending.resolve();
      await expectFreshCreate();
    });
  });

  describe("9. removed replica", () => {
    it.each(["dialog", "picker", "check 1"])("closes with one E1: %s", async (stage) => {
      await setup();
      await openDialog();
      const pending = stage === "check 1" ? pause(LIST) : null;
      if (stage !== "dialog") await confirmDialog();
      if (pending) {
        apply();
        await called(LIST);
      }
      await refresh(null);
      await expectToasts(E1);
      expect(dialog()).toBeNull();
      expect(picker()).toBeNull();
      pending?.resolve();
      await settle();
      expect(toasts()).toEqual([E1]);
      expectNothingStarted();
    });

    it.each([
      ["storing", SET, 0],
      ["check 2", LIST, 1],
    ] as const)("stops with E7 during %s", async (_label, cmd, earlier) => {
      await setup();
      if (earlier) queue(cmd, () => []);
      const pending = pause(cmd);
      await start();
      await called(cmd, earlier + 1);
      await refresh(null);
      pending.resolve();
      await expectToasts(E7);
      await settle();
      expect(stored()).toEqual([true]);
      expect(count(CREATE)).toBe(0);
    });
  });

  describe("10. failures", () => {
    it("a failed store stops the start and releases the guard (E5)", async () => {
      await setup();
      queue(SET, boom);
      await start();
      await expectToasts(E5);
      await settle();
      expect(count(LIST)).toBe(1);
      expect(count(CREATE)).toBe(0);
      await expectStartWorks();
    });

    // This proves only that the guard was released, not that no process is left.
    it("a failed create keeps the flag and releases the guard (E9)", async () => {
      await setup();
      queue(CREATE, boom);
      await start();
      await expectToasts(E9);
      await settle();
      expect(count(CREATE)).toBe(1);
      expect(count(SWITCH)).toBe(0);
      expect(stored()).toEqual([true]);
      await expectLeashWorks();
      await expectStartWorks();
    });

    it("a failed switch never creates again (E10)", async () => {
      await setup();
      queue(SWITCH, boom);
      await start();
      await expectToasts(E10);
      await settle();
      expect(count(CREATE)).toBe(1);
    });

    it("a pending switch does not hold the guard", async () => {
      await setup();
      const pending = pause(SWITCH);
      await start();
      await called(SWITCH);
      reset();
      queue(LIST, () => [target({ id: "created" })]);
      await chooseLeash();
      await expectToasts(E12);
      expect(count(LIST)).toBe(1);
      expect(stored()).toEqual([]);
      pending.resolve();
      await settle();
      expect(toasts()).toEqual([E12]);
    });
  });

  describe("11. repeated starts", () => {
    it("a double click on Apply starts once", async () => {
      await setup();
      await openPicker();
      const button = q("agentPicker.apply")!;
      click(button);
      click(button);
      await called(SWITCH);
      await settle();
      expect(count(APPLY)).toBe(1);
      expect(stored()).toEqual([true]);
      expect(count(CREATE)).toBe(1);
    });

    it("a second picker gets E4 until the first create settles", async () => {
      await setup();
      const store = pause(SET);
      const create = pause(CREATE);
      await start();
      await called(SET);
      await openPicker();
      store.resolve();
      await called(CREATE);
      expect(count(LIST)).toBe(2);
      apply();
      await expectToasts(E4);
      expect(count(APPLY)).toBe(2);
      expect(stored()).toEqual([true]);
      expect(count(CREATE)).toBe(1);
      create.resolve();
      await called(SWITCH);
      reset();
      await chooseLeash();
      await waitFor(() => expect(stored()).toEqual([false]));
      await settle();
      await start();
      await called(SWITCH);
      expect(stored()).toEqual([false, true]);
      expect(count(CREATE)).toBe(1);
      expect(toasts()).toEqual([]);
    });
  });

  describe("12. wider scope with restart", () => {
    async function applyToKind() {
      await openPicker();
      click(q("agentPicker.scope.kind")!);
      await waitFor(() =>
        expect(q<HTMLInputElement>("agentPicker.armToggle")?.disabled).toBe(false)
      );
      q("agentPicker.restartToggle")!.click();
      // The toggle refreshes the previews, which disarms the picker.
      await waitFor(() =>
        expect(q<HTMLInputElement>("agentPicker.armToggle")?.disabled).toBe(false)
      );
      q("agentPicker.armToggle")!.click();
      await waitFor(() =>
        expect(q<HTMLButtonElement>("agentPicker.apply")!.disabled).toBe(false)
      );
      apply();
      await called(APPLY);
      expect(fake.lastCall(APPLY)!.args.request).toMatchObject({
        targetReplicaPath: path,
        scope: "kind",
        restartSessions: true,
      });
    }

    it("stores and creates only for the target", async () => {
      await setup();
      await applyToKind();
      await called(SWITCH);
      expect(fake.callsFor(SET).map((call) => call.args)).toEqual([
        { replicaPath: path, unleashed: true },
      ]);
      expect(fake.callsFor(CREATE).map((call) => call.args.cwd)).toEqual([path]);
    });

    it("stops with E3 if check 1 lists a target session", async () => {
      await setup();
      queue(LIST, () => [target()]);
      await applyToKind();
      await expectToasts(E3);
      expectNothingStarted();
    });
  });

  it.each([
    ["storing", SET, 0],
    ["check 2", LIST, 1],
    ["create", CREATE, 0],
  ] as const)("13. Leash gets E4 during %s", async (_label, cmd, earlier) => {
    await setup();
    if (earlier) queue(cmd, () => []);
    const pending = pause(cmd);
    await start();
    await called(cmd, earlier + 1);
    if (cmd === SET) await refresh({ unleashed: true });
    const lists = count(LIST);
    await chooseLeash();
    await expectToasts(E4);
    await settle();
    expect(count(LIST)).toBe(lists);
    expect(stored()).toEqual([true]);
    pending.resolve();
    await called(SWITCH);
    await settle();
    await expectLeashWorks();
  });

  it.each([
    ["list", LIST],
    ["store", SET],
  ] as const)("14. a start gets E4 while Leash waits for its %s", async (_label, cmd) => {
    await setup({ unleashed: false });
    await openPicker();
    await refresh({ unleashed: true });
    const pending = pause(cmd);
    await chooseLeash();
    await called(cmd);
    const lists = count(LIST);
    const stores = stored();
    apply();
    await expectToasts(E4);
    await settle();
    expect(count(APPLY)).toBe(1);
    expect(count(LIST)).toBe(lists + 1);
    expect(stored()).toEqual(stores);
    expect(stored()).not.toContain(true);
    expect(count(CREATE)).toBe(0);
    pending.resolve();
    await waitFor(() => expect(stored()).toEqual([false]));
    await settle();
    await refresh({ unleashed: false });
    await expectStartWorks();
  });

  it("15. Leash in an already open menu finds a session that just appeared", async () => {
    await setup({ unleashed: true });
    const item = await openItem("Leash");
    sessionsStore.setSessions([target()]);
    queue(LIST, () => [target()]);
    await flush();
    expect(q(itemId)).toBe(item);
    click(item);
    await expectToasts(E12);
    await settle();
    expect(order(SET, RESTART, CREATE)).toEqual([]);
    expect(q(rowId)!.classList.contains("unleashed")).toBe(true);
  });

  describe("16. Leash's fresh check", () => {
    it.each<[string, Step, string]>([
      ["running", () => [target()], E12],
      ["exited", () => [exited()], E12],
      ["renamed", () => [renamed()], E12],
      ["verbatim path", () => [verbatim()], E12],
      ["rejected", boom, E11],
    ])("keeps the flag: %s", async (_label, reply, message) => {
      await setup({ unleashed: true });
      queue(LIST, reply);
      await chooseLeash();
      await expectToasts(message);
      await settle();
      expect(order(SET, RESTART, CREATE)).toEqual([]);
      await openItem("Leash");
    });

    it("ignores a sibling's session", async () => {
      await setup({ unleashed: true });
      queue(LIST, () => [sibling()]);
      await expectLeashWorks();
    });

    it("ignores a session that is only in the sidebar store", async () => {
      await setup({ unleashed: true });
      const item = await openItem("Leash");
      sessionsStore.setSessions([target()]);
      await flush();
      expect(q(itemId)).toBe(item);
      click(item);
      await waitFor(() => expect(stored()).toEqual([false]));
      await settle();
      expect(count(LIST)).toBe(1);
      expect(toasts()).toEqual([]);
    });
  });

  describe("17. Leash's guard", () => {
    it.each([
      ["list", LIST],
      ["store", SET],
    ] as const)("a second click gets E4 with a pending %s", async (_label, cmd) => {
      await setup({ unleashed: true });
      const pending = pause(cmd);
      await chooseLeash();
      await called(cmd);
      const before = order(LIST, SET);
      await chooseLeash();
      await expectToasts(E4);
      await settle();
      expect(order(LIST, SET)).toEqual(before);
      pending.resolve();
      await waitFor(() => expect(stored()).toEqual([false]));
      await settle();
      await expectStartWorks();
    });

    it.each<[string, string, Step, string]>([
      ["E11", LIST, boom, E11],
      ["E12", LIST, () => [target()], E12],
      ["E13", SET, boom, E13],
    ])("is released after %s, and the label stays", async (_label, cmd, reply, message) => {
      await setup({ unleashed: true });
      queue(cmd, reply);
      await chooseLeash();
      await expectToasts(message);
      await settle();
      await expectLeashWorks();
    });
  });

  it("18. a normal click still creates without the new calls", async () => {
    await setup();
    click(q(rowId)!);
    await waitFor(() =>
      expect(q<HTMLButtonElement>("agentPicker.apply")?.disabled).toBe(false)
    );
    apply();
    await called(SWITCH);
    expect(count(CREATE)).toBe(1);
    expect(order(LIST, SET)).toEqual([]);
  });
});
