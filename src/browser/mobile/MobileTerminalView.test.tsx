// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { projectColorStyle } from "../../shared/project-color";
import { FakeTransport } from "../../shared/testing/fake-transport";
import {
  click,
  input,
  installBrowserDomStubs,
  renderWithFakeTransport,
  resetUiStoresForTests,
  session,
  waitFor,
} from "../../shared/testing/ui-harness";
import type { AcAgentReplica, AcWorkgroup, Session } from "../../shared/types";
import { roomKey } from "../../sidebar/components/ReplicaBadges";
import { sessionsStore } from "../../sidebar/stores/sessions";

vi.mock("@xterm/xterm", () => ({
  Terminal: class {
    cols = 80;
    rows = 24;
    open(): void {}
    resize(c: number, r: number): void { this.cols = c; this.rows = r; }
    reset(): void {}
    write(): void {}
    onData() { return { dispose: () => {} }; }
    dispose(): void {}
  },
}));

import MobileTerminalView, { type MobileTerminalTarget } from "./MobileTerminalView";

const ORCH_PATH = "/proj/alpha/.ac/room-1-dev/__agent_lead";
const SPEC_UI_PATH = "/proj/alpha/.ac/room-1-dev/__agent_dev-ui";
const SPEC_OFF_PATH = "/proj/alpha/.ac/room-1-dev/__agent_dev-rust";

const ORCH_REPLICA: AcAgentReplica = {
  name: "lead",
  path: ORCH_PATH,
  repoPaths: [],
  isCoordinator: true,
  currentCodingAgentId: "codex",
  currentProfile: "A",
};

const SPEC_UI_REPLICA: AcAgentReplica = {
  name: "dev-ui",
  path: SPEC_UI_PATH,
  repoPaths: [],
  isCoordinator: false,
  currentCodingAgentId: "claude",
};

const SPEC_OFF_REPLICA: AcAgentReplica = {
  name: "dev-rust",
  path: SPEC_OFF_PATH,
  repoPaths: [],
  isCoordinator: false,
  currentCodingAgentId: "codex",
};

const ROOM: AcWorkgroup = {
  name: "room-1-dev",
  path: "/proj/alpha/.ac/room-1-dev",
  task: "Ship P06",
  taskTitle: "Ship P06",
  agents: [ORCH_REPLICA, SPEC_UI_REPLICA, SPEC_OFF_REPLICA],
};

function makeTarget(overrides: Partial<MobileTerminalTarget> = {}): MobileTerminalTarget {
  return {
    title: "Ship P06",
    roomName: ROOM.name,
    isRootAgent: false,
    isTempRoom: false,
    projectPath: "/proj/alpha",
    projectName: "Alpha",
    projectColor: "indigo",
    room: ROOM,
    tempRoom: null,
    ...overrides,
  };
}

function makeRoomSession(
  id: string,
  replica: AcAgentReplica,
  overrides: Partial<Session> = {},
): Session {
  return session({
    id,
    name: `${ROOM.name}/${replica.name}`,
    workingDirectory: replica.path,
    status: "running",
    agentId: replica.currentCodingAgentId ?? "codex",
    agentLabel: replica.currentCodingAgentId === "claude" ? "Claude" : "Codex",
    effectiveProfile: replica.currentProfile ?? null,
    ...overrides,
  });
}

function setupBaseTransport(pendingCount = 0): FakeTransport {
  const fake = new FakeTransport();
  const key = roomKey(ORCH_PATH);
  fake.resolve("question_board_status", {
    openCount: pendingCount,
    hasBlocking: pendingCount > 0,
    rooms:
      pendingCount > 0 && key
        ? [{ roomKey: key, count: pendingCount, blocking: true, question: "Proceed?" }]
        : [],
  });
  fake.onInvoke("get_screen_snapshot", (args) => ({
    sessionId: String(args.sessionId),
    data: [79, 75],
    cols: 120,
    rows: 30,
    sequence: 1,
  }));
  fake.resolve("pty_write", undefined);
  fake.resolve("set_last_prompt", undefined);
  return fake;
}

describe("MobileTerminalView (P06)", () => {
  let activeCleanup: (() => void) | null = null;
  let restoreDom: (() => void) | null = null;

  beforeEach(() => {
    resetUiStoresForTests();
    restoreDom = installBrowserDomStubs();
  });

  afterEach(() => {
    activeCleanup?.();
    activeCleanup = null;
    restoreDom?.();
    restoreDom = null;
    resetUiStoresForTests();
  });

  it("renders header metadata with project color and omits Root Agent chips", async () => {
    const s1 = makeRoomSession("sess-orch", ORCH_REPLICA);
    sessionsStore.setSessions([s1]);
    sessionsStore.setSessionContext(s1.id, 64);

    const onBack = vi.fn();
    const fake = setupBaseTransport();
    const rendered = renderWithFakeTransport(
      () => (
        <MobileTerminalView
          target={makeTarget()}
          onBack={onBack}
          onOpenQuestions={vi.fn()}
        />
      ),
      fake,
    );
    activeCleanup = rendered.cleanup;

    const projectChip = rendered.root.querySelector<HTMLElement>(
      '[data-ac-testid="mobile.terminal.projectChip"]',
    );
    expect(projectChip?.textContent).toBe("Alpha");
    const expectedColor = projectColorStyle("indigo");
    expect(projectChip?.style.background).toBeTruthy();
    expect(expectedColor).toBeDefined();
    expect(
      rendered.root.querySelector('[data-ac-testid="mobile.terminal.roomChip"]')?.textContent,
    ).toBe("room-1");
    expect(
      rendered.root.querySelector('[data-ac-testid="mobile.terminal.ctx"]')?.textContent,
    ).toBe("CTX 64%");
    expect(
      rendered.root.querySelector('[data-ac-testid="mobile.terminal.agentBadge"]')?.textContent,
    ).toBe("Codex · A");

    const backBtn = rendered.root.querySelector<HTMLButtonElement>(
      '[data-ac-testid="mobile.terminal.back"]',
    )!;
    click(backBtn);
    expect(onBack).toHaveBeenCalledTimes(1);

    rendered.cleanup();
    activeCleanup = null;

    // Root Agent target omits project chip and room chip.
    const rootSess = session({
      id: "root-1",
      name: "Root Agent",
      isRootAgent: true,
      status: "running",
      agentLabel: "Claude",
    });
    sessionsStore.setSessions([rootSess]);
    const rootRendered = renderWithFakeTransport(
      () => (
        <MobileTerminalView
          target={makeTarget({
            title: "Root Agent",
            roomName: "Root Agent",
            isRootAgent: true,
            projectPath: null,
            projectName: null,
            projectColor: null,
            room: null,
          })}
          onBack={vi.fn()}
          onOpenQuestions={vi.fn()}
        />
      ),
      setupBaseTransport(),
    );
    activeCleanup = rootRendered.cleanup;

    expect(
      rootRendered.root.querySelector('[data-ac-testid="mobile.terminal.projectChip"]'),
    ).toBeNull();
    expect(
      rootRendered.root.querySelector('[data-ac-testid="mobile.terminal.roomChip"]'),
    ).toBeNull();
    expect(
      rootRendered.root.querySelector('[data-ac-testid="mobile.terminal.ctx"]')?.textContent,
    ).toBe("CTX --%");
  });

  it("switches specialists locally with 1 tap and zero switch_session or pty_resize", async () => {
    const orch = makeRoomSession("sess-orch", ORCH_REPLICA);
    const uiSpec = makeRoomSession("sess-ui", SPEC_UI_REPLICA);
    const offSpec = makeRoomSession("sess-off", SPEC_OFF_REPLICA, { status: { exited: 0 } });
    sessionsStore.setSessions([orch, uiSpec, offSpec]);
    sessionsStore.setSessionContext(orch.id, 30);
    sessionsStore.setSessionContext(uiSpec.id, 78);

    const fake = setupBaseTransport();
    const rendered = renderWithFakeTransport(
      () => (
        <MobileTerminalView
          target={makeTarget()}
          onBack={vi.fn()}
          onOpenQuestions={vi.fn()}
        />
      ),
      fake,
    );
    activeCleanup = rendered.cleanup;

    await waitFor(() => {
      expect(fake.callsFor("get_screen_snapshot")).toContainEqual({
        cmd: "get_screen_snapshot",
        args: { sessionId: "sess-orch" },
      });
    });

    // Orchestrator + live specialist shown; exited specialist omitted.
    expect(
      rendered.root.querySelector('[data-ac-testid="mobile.terminal.agent.lead"]'),
    ).not.toBeNull();
    expect(
      rendered.root.querySelector('[data-ac-testid="mobile.terminal.agent.dev-ui"]'),
    ).not.toBeNull();
    expect(
      rendered.root.querySelector('[data-ac-testid="mobile.terminal.agent.dev-rust"]'),
    ).toBeNull();

    const uiPill = rendered.root.querySelector<HTMLButtonElement>(
      '[data-ac-testid="mobile.terminal.agent.dev-ui"]',
    )!;
    click(uiPill);

    await waitFor(() => {
      expect(fake.callsFor("get_screen_snapshot")).toContainEqual({
        cmd: "get_screen_snapshot",
        args: { sessionId: "sess-ui" },
      });
    });

    expect(
      rendered.root.querySelector('[data-ac-testid="mobile.terminal.ctx"]')?.textContent,
    ).toBe("CTX 78%");
    expect(
      rendered.root.querySelector('[data-ac-testid="mobile.terminal.agentBadge"]')?.textContent,
    ).toBe("Claude");
    window.dispatchEvent(new Event("resize"));
    expect(fake.callsFor("switch_session")).toEqual([]);
    expect(fake.callsFor("pty_resize")).toEqual([]);
  });

  it("tracks desktop S1->S2 replacement with live-over-exited precedence and S2 exit", async () => {
    const s1 = makeRoomSession("sess-1", ORCH_REPLICA);
    sessionsStore.setSessions([s1]);

    const fake = setupBaseTransport();
    const rendered = renderWithFakeTransport(
      () => (
        <MobileTerminalView
          target={makeTarget()}
          onBack={vi.fn()}
          onOpenQuestions={vi.fn()}
        />
      ),
      fake,
    );
    activeCleanup = rendered.cleanup;

    await waitFor(() => {
      expect(fake.callsFor("get_screen_snapshot")).toContainEqual({
        cmd: "get_screen_snapshot",
        args: { sessionId: "sess-1" },
      });
    });

    // S1 becomes exited while staying EARLIER in sessionsStore; S2 live is appended at tail.
    const s1Exited = makeRoomSession("sess-1", ORCH_REPLICA, { status: { exited: 0 } });
    const s2Live = makeRoomSession("sess-2", ORCH_REPLICA, { status: "running" });
    sessionsStore.setSessions([s1Exited, s2Live]);

    await waitFor(() => {
      expect(fake.callsFor("get_screen_snapshot")).toContainEqual({
        cmd: "get_screen_snapshot",
        args: { sessionId: "sess-2" },
      });
    });
    expect(
      rendered.root.querySelector('[data-ac-testid="mobile.terminal.offline"]'),
    ).toBeNull();

    // When S2 exits too, switches cleanly to offline panel with zero auto-wake.
    sessionsStore.setSessions([
      s1Exited,
      makeRoomSession("sess-2", ORCH_REPLICA, { status: { exited: 0 } }),
    ]);
    await waitFor(() => {
      expect(
        rendered.root.querySelector('[data-ac-testid="mobile.terminal.offline"]'),
      ).not.toBeNull();
    });
    expect(fake.callsFor("restart_session")).toEqual([]);
  });

  it("sends exact quick-key bytes, composer prompt + CR, and invokes QB callback", async () => {
    const orch = makeRoomSession("sess-live", ORCH_REPLICA);
    sessionsStore.setSessions([orch]);

    const onOpenQuestions = vi.fn();
    const fake = setupBaseTransport(2);
    const rendered = renderWithFakeTransport(
      () => (
        <MobileTerminalView
          target={makeTarget()}
          onBack={vi.fn()}
          onOpenQuestions={onOpenQuestions}
        />
      ),
      fake,
    );
    activeCleanup = rendered.cleanup;

    await waitFor(() => {
      expect(
        rendered.root.querySelector('[data-ac-testid="mobile.terminal.qb"]')?.textContent,
      ).toBe("QB (2)");
    });

    const expectedKeys: Array<[string, number[]]> = [
      ["esc", [0x1b]],
      ["ctrl-c", [0x03]],
      ["shift-tab", [0x1b, 0x5b, 0x5a]],
      ["up", [0x1b, 0x5b, 0x41]],
      ["down", [0x1b, 0x5b, 0x42]],
    ];
    for (const [id] of expectedKeys) {
      const btn = rendered.root.querySelector<HTMLButtonElement>(
        `[data-ac-testid="mobile.terminal.key.${id}"]`,
      )!;
      click(btn);
    }

    const composer = rendered.root.querySelector<HTMLInputElement>(
      '[data-ac-testid="mobile.terminal.composer"]',
    )!;
    const sendBtn = rendered.root.querySelector<HTMLButtonElement>(
      '[data-ac-testid="mobile.terminal.send"]',
    )!;
    input(composer, "run checks");
    click(sendBtn);

    expect(composer.value).toBe("");
    const encodedPrompt = Array.from(new TextEncoder().encode("run checks\r"));
    await waitFor(() => {
      expect(fake.callsFor("pty_write")).toHaveLength(6);
      expect(fake.callsFor("set_last_prompt")).toHaveLength(1);
    });
    expect(fake.callsFor("pty_write").map((c) => c.args.data)).toEqual([
      ...expectedKeys.map(([, bytes]) => bytes),
      encodedPrompt,
    ]);
    expect(fake.lastCall("set_last_prompt")?.args).toEqual({
      id: "sess-live",
      text: "run checks",
    });

    click(rendered.root.querySelector('[data-ac-testid="mobile.terminal.qb"]')!);
    expect(onOpenQuestions).toHaveBeenCalledWith({
      project: "Alpha",
      room: "room-1-dev",
    });
    expect(fake.callsFor("switch_session")).toEqual([]);
    expect(fake.callsFor("pty_resize")).toEqual([]);
  });

  it("handles P3 offline wake, double-tap guard, new UUID transition, and errors", async () => {
    const sOld = makeRoomSession("sess-old", ORCH_REPLICA, { status: { exited: 0 } });
    sessionsStore.setSessions([sOld]);

    let resolveRestart!: (value: Session) => void;
    const fake = setupBaseTransport(1);
    fake.onInvoke(
      "restart_session",
      () => new Promise<Session>((res) => { resolveRestart = res; }),
    );

    const rendered = renderWithFakeTransport(
      () => (
        <MobileTerminalView
          target={makeTarget()}
          onBack={vi.fn()}
          onOpenQuestions={vi.fn()}
        />
      ),
      fake,
    );
    activeCleanup = rendered.cleanup;

    // Flush microtasks and verify P3: zero auto-wake on mount, QB still shown offline.
    await waitFor(() => {
      expect(
        rendered.root.querySelector('[data-ac-testid="mobile.terminal.qb"]')?.textContent,
      ).toBe("QB (1)");
    });
    expect(fake.callsFor("restart_session")).toEqual([]);
    expect(fake.callsFor("create_session")).toEqual([]);
    expect(fake.callsFor("create_root_agent_session")).toEqual([]);

    const wakeBtn = rendered.root.querySelector<HTMLButtonElement>(
      '[data-ac-testid="mobile.terminal.wake"]',
    )!;
    click(wakeBtn);
    expect(wakeBtn.disabled).toBe(true);
    expect(wakeBtn.textContent).toBe("Waking...");
    // Second tap while in flight is ignored.
    click(wakeBtn);
    expect(fake.callsFor("restart_session")).toHaveLength(1);
    expect(fake.lastCall("restart_session")?.args).toMatchObject({
      id: "sess-old",
      skipAutoResume: false,
      activateAfter: false,
    });

    // Resolve with new UUID WITHOUT emitting session_destroyed(sess-old).
    const sNew = makeRoomSession("sess-new-uuid", ORCH_REPLICA, { status: "running" });
    resolveRestart(sNew);

    await waitFor(() => {
      expect(
        rendered.root.querySelector('[data-ac-testid="mobile.terminal.offline"]'),
      ).toBeNull();
      expect(fake.callsFor("get_screen_snapshot")).toContainEqual({
        cmd: "get_screen_snapshot",
        args: { sessionId: "sess-new-uuid" },
      });
    });

    expect(sessionsStore.sessions.some((s) => s.id === "sess-old")).toBe(false);
    expect(sessionsStore.sessions.some((s) => s.id === "sess-new-uuid")).toBe(true);
    expect(fake.callsFor("switch_session")).toEqual([]);
    expect(fake.callsFor("pty_resize")).toEqual([]);

    // Inline error on wake failure.
    sessionsStore.setSessions([
      makeRoomSession("sess-fail", ORCH_REPLICA, { status: { exited: 1 } }),
    ]);
    fake.reject("restart_session", "PTY backend unavailable");

    await waitFor(() => {
      expect(
        rendered.root.querySelector('[data-ac-testid="mobile.terminal.wake"]'),
      ).not.toBeNull();
    });
    const retryBtn = rendered.root.querySelector<HTMLButtonElement>(
      '[data-ac-testid="mobile.terminal.wake"]',
    )!;
    click(retryBtn);

    await waitFor(() => {
      expect(
        rendered.root.querySelector('[data-ac-testid="mobile.terminal.wakeError"]')?.textContent,
      ).toContain("PTY backend unavailable");
    });
    expect(retryBtn.disabled).toBe(false);
    expect(retryBtn.textContent).toBe("Wake");
  });
});
