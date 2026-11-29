// @vitest-environment jsdom
import { describe, expect, it, vi } from "vitest";
import {
  baseSettings,
  click,
  contextMenu,
  discovery,
  renderWithFakeTransport,
  session,
  waitFor,
} from "../../shared/testing/ui-harness";
import type { Session } from "../../shared/types";
import { toastStore } from "../../shared/stores/toasts";
import { automationIdPart } from "./replica-repo-badges";
import {
  projectPath,
  workgroupPath,
  memberPath,
  memberMatrixPath,
  originAgentPath,
  memberRowTestId,
  projectDiscovery,
  coordSession,
  memberSession,
  replicaMenu,
  LIVE_CODING_AGENT,
  INACTIVE_CODING_AGENT,
  expectCodingAgentTestId,
  expectClickOpensPicker,
  findBroom,
  findReplicaFolderAction,
  findRow,
  findAgentRow,
  findAgentsHeader,
  findExactMenuButton,
  registerTaskPanelFixture,
  assertBroomState,
} from "../testing/project-panel-context-menu";

describe("ProjectPanel replica context menu — gray/red", () => {
  let rendered: ReturnType<typeof renderWithFakeTransport> | null = null;

  const setupPanel = registerTaskPanelFixture({ onRendered: next => { rendered = next; } });

  it("keeps the AGENTS header menu category-only", async () => {
    await setupPanel(
      [],
      discovery({
        agents: [
          {
            name: "dev-docs",
            path: originAgentPath,
            roleExists: true,
          },
        ],
      }),
      "dev-docs"
    );

    contextMenu(findAgentsHeader(rendered!.root));

    await waitFor(() => {
      const menu = replicaMenu();
      expect(menu).not.toBeNull();
      expect(menu!.textContent).toContain("New Agent");
      expect(findExactMenuButton(menu!, "Delete")).toBeNull();
      expect(menu!.textContent).not.toContain("Delete Agent");
    });
  });

  it("shows a trash Delete action on an offline origin agent row", async () => {
    await setupPanel(
      [],
      discovery({
        agents: [
          {
            name: "dev-docs",
            path: originAgentPath,
            roleExists: true,
          },
        ],
      }),
      "dev-docs"
    );

    contextMenu(findAgentRow(rendered!.root, "dev-docs"));

    await waitFor(() => {
      const menu = replicaMenu();
      expect(menu).not.toBeNull();
      const action = findExactMenuButton(menu!, "Delete");
      expect(action).not.toBeNull();
      expect(action!.querySelector(".session-context-trash-icon")).not.toBeNull();
      expect(action!.getAttribute("data-ac-role")).toBe("menuitem");
      expect(action!.getAttribute("data-ac-testid")).toBe(
        `agent.action.delete.${automationIdPart(originAgentPath)}`
      );
      expect(menu!.textContent).not.toContain("Delete Agent");
    });
  });

  it("opens and cancels the offline origin agent delete modal without invoking delete", async () => {
    const fake = await setupPanel(
      [],
      discovery({
        agents: [
          {
            name: "dev-docs",
            path: originAgentPath,
            roleExists: true,
          },
        ],
      }),
      "dev-docs"
    );

    contextMenu(findAgentRow(rendered!.root, "dev-docs"));
    await waitFor(() => expect(replicaMenu()).not.toBeNull());
    click(findExactMenuButton(replicaMenu()!, "Delete")!);

    const dialogId = `agent.delete.dialog.${automationIdPart(originAgentPath)}`;
    const cancelId = `agent.delete.cancel.${automationIdPart(originAgentPath)}`;
    await waitFor(() => expect(document.querySelector(`[data-ac-testid="${dialogId}"]`)).not.toBeNull());
    expect(document.body.textContent).toContain("room replicas");

    click(document.querySelector(`[data-ac-testid="${cancelId}"]`)!);

    await waitFor(() => expect(document.querySelector(`[data-ac-testid="${dialogId}"]`)).toBeNull());
    expect(fake.callsFor("delete_agent_matrix")).toHaveLength(0);
  });

  it("confirms offline origin agent delete with an agentPath payload and reloads the project", async () => {
    const fake = await setupPanel(
      [],
      discovery({
        agents: [
          {
            name: "dev-docs",
            path: originAgentPath,
            roleExists: true,
          },
        ],
      }),
      "dev-docs"
    );
    fake.resolve("delete_agent_matrix", null);
    const initialDiscoveryCalls = fake.callsFor("discover_project").length;

    contextMenu(findAgentRow(rendered!.root, "dev-docs"));
    await waitFor(() => expect(replicaMenu()).not.toBeNull());
    click(findExactMenuButton(replicaMenu()!, "Delete")!);

    const confirmId = `agent.delete.confirm.${automationIdPart(originAgentPath)}`;
    await waitFor(() => expect(document.querySelector(`[data-ac-testid="${confirmId}"]`)).not.toBeNull());
    click(document.querySelector(`[data-ac-testid="${confirmId}"]`)!);

    await waitFor(() => expect(fake.callsFor("delete_agent_matrix")).toHaveLength(1));
    expect(fake.callsFor("delete_agent_matrix")[0].args).toEqual({
      projectPath,
      agentPath: originAgentPath,
    });
    await waitFor(() => expect(fake.callsFor("discover_project").length).toBeGreaterThan(initialDiscoveryCalls));
  });

  it("refreshes and shows a cleanup note when offline origin agent delete partially succeeds", async () => {
    const fake = await setupPanel(
      [],
      discovery({
        agents: [
          {
            name: "dev-docs",
            path: originAgentPath,
            roleExists: true,
          },
        ],
      }),
      "dev-docs"
    );
    fake.onInvoke("delete_agent_matrix", () => {
      throw new Error(
        `Agent was removed, but hidden cleanup dir(s) remain: ${originAgentPath}\\.ac-delete-cleanup`
      );
    });
    const initialDiscoveryCalls = fake.callsFor("discover_project").length;

    contextMenu(findAgentRow(rendered!.root, "dev-docs"));
    await waitFor(() => expect(replicaMenu()).not.toBeNull());
    click(findExactMenuButton(replicaMenu()!, "Delete")!);

    const dialogId = `agent.delete.dialog.${automationIdPart(originAgentPath)}`;
    const confirmId = `agent.delete.confirm.${automationIdPart(originAgentPath)}`;
    await waitFor(() => expect(document.querySelector(`[data-ac-testid="${confirmId}"]`)).not.toBeNull());
    click(document.querySelector(`[data-ac-testid="${confirmId}"]`)!);

    await waitFor(() => expect(fake.callsFor("delete_agent_matrix")).toHaveLength(1));
    await waitFor(() => expect(fake.callsFor("discover_project").length).toBeGreaterThan(initialDiscoveryCalls));
    await waitFor(() => {
      const toast = toastStore.items.find(
        (item) => item.kind === "info" && item.message.includes("Agent was removed")
      );
      expect(toast).toBeTruthy();
      expect(toast!.message).toContain("hidden cleanup folder remains");
      expect(toast!.message).toContain(".ac-delete-cleanup");
    });
    await waitFor(() => expect(document.querySelector(`[data-ac-testid="${dialogId}"]`)).toBeNull());
  });

  it("keeps the modal error path and skips refresh when offline origin agent delete fails normally", async () => {
    const fake = await setupPanel(
      [],
      discovery({
        agents: [
          {
            name: "dev-docs",
            path: originAgentPath,
            roleExists: true,
          },
        ],
      }),
      "dev-docs"
    );
    fake.onInvoke("delete_agent_matrix", () => {
      throw new Error("Agent has a live session. Stop it before deleting.");
    });
    const initialDiscoveryCalls = fake.callsFor("discover_project").length;

    contextMenu(findAgentRow(rendered!.root, "dev-docs"));
    await waitFor(() => expect(replicaMenu()).not.toBeNull());
    click(findExactMenuButton(replicaMenu()!, "Delete")!);

    const confirmId = `agent.delete.confirm.${automationIdPart(originAgentPath)}`;
    const errorId = `agent.delete.error.${automationIdPart(originAgentPath)}`;
    await waitFor(() => expect(document.querySelector(`[data-ac-testid="${confirmId}"]`)).not.toBeNull());
    click(document.querySelector(`[data-ac-testid="${confirmId}"]`)!);

    await waitFor(() => {
      const error = document.querySelector<HTMLElement>(`[data-ac-testid="${errorId}"]`);
      expect(error).not.toBeNull();
      expect(error!.textContent).toContain("Agent has a live session");
    });
    expect(fake.callsFor("discover_project")).toHaveLength(initialDiscoveryCalls);
    expect(toastStore.items.some((item) => item.message.includes("Agent was removed"))).toBe(false);
    expect((document.querySelector(`[data-ac-testid="${confirmId}"]`) as HTMLButtonElement).disabled).toBe(false);
  });

  it("surfaces parsed BLOCKERS details when offline origin agent delete is blocked", async () => {
    const fake = await setupPanel(
      [],
      discovery({
        agents: [
          {
            name: "dev-docs",
            path: originAgentPath,
            roleExists: true,
          },
        ],
      }),
      "dev-docs"
    );
    fake.onInvoke("delete_agent_matrix", () => {
      throw `BLOCKERS:${JSON.stringify({
        workgroup: "agent dev-docs",
        platform: "windows",
        diagnosticAvailable: true,
        rawOsError: "sharing violation",
        sessions: [],
        processes: [],
        liveSessions: [
          {
            sessionId: "agent-session",
            agentName: "dev-docs",
            cwd: originAgentPath,
          },
        ],
        externalProcesses: [
          {
            pid: 42,
            name: "Code.exe",
            cwd: projectPath,
            files: [originAgentPath],
          },
        ],
      })}`;
    });

    contextMenu(findAgentRow(rendered!.root, "dev-docs"));
    await waitFor(() => expect(replicaMenu()).not.toBeNull());
    click(findExactMenuButton(replicaMenu()!, "Delete")!);

    const confirmId = `agent.delete.confirm.${automationIdPart(originAgentPath)}`;
    const errorId = `agent.delete.error.${automationIdPart(originAgentPath)}`;
    await waitFor(() => expect(document.querySelector(`[data-ac-testid="${confirmId}"]`)).not.toBeNull());
    click(document.querySelector(`[data-ac-testid="${confirmId}"]`)!);

    await waitFor(() => {
      const error = document.querySelector<HTMLElement>(`[data-ac-testid="${errorId}"]`);
      expect(error).not.toBeNull();
      expect(error!.textContent).toContain("Live AC sessions");
      expect(error!.textContent).toContain("dev-docs");
      expect(error!.textContent).toContain("External processes");
      expect(error!.textContent).toContain("Code.exe");
    });
    expect((document.querySelector(`[data-ac-testid="${confirmId}"]`) as HTMLButtonElement).disabled).toBe(false);
  });

  it("exposes trash Delete on an active AGENTS row through SessionItem", async () => {
    await setupPanel(
      [
        session({
          id: "agent-session",
          name: "dev-docs",
          workingDirectory: originAgentPath,
          status: "running",
        }),
      ],
      discovery({
        agents: [
          {
            name: "dev-docs",
            path: originAgentPath,
            roleExists: true,
          },
        ],
      }),
      "dev-docs"
    );

    contextMenu(document.querySelector('[data-ac-testid="session.agent-session"]')!);

    await waitFor(() => {
      const menu = document.querySelector<HTMLElement>('[data-ac-testid="session.agent-session.menu"]');
      expect(menu).not.toBeNull();
      const action = findExactMenuButton(menu!, "Delete");
      expect(action).not.toBeNull();
      expect(action!.querySelector(".session-context-trash-icon")).not.toBeNull();
      expect(action!.getAttribute("data-ac-testid")).toBe(
        `agent.action.delete.${automationIdPart(originAgentPath)}`
      );
    });

    click(findExactMenuButton(document.querySelector<HTMLElement>('[data-ac-testid="session.agent-session.menu"]')!, "Delete")!);

    await waitFor(() =>
      expect(document.querySelector(`[data-ac-testid="agent.delete.dialog.${automationIdPart(originAgentPath)}"]`)).not.toBeNull()
    );
  });

  it("opens the full menu PLUS broom on a red (exited) replica", async () => {
    await setupPanel([coordSession(), memberSession({ status: { exited: 0 } })]);

    contextMenu(findRow(rendered!.root, memberRowTestId));

    await waitFor(() => {
      const menu = replicaMenu();
      expect(menu).not.toBeNull();
      // Red keeps the full active-replica menu...
      expect(menu!.textContent).toContain("Restart Session");
      expect(menu!.textContent).toContain("Coding Agent");
      expect(menu!.textContent).toContain("Open Replica's Folder");
      expect(menu!.textContent).toContain("Detach session");
      // ...and gains the broom.
      expect(menu!.textContent).toContain("Clear task title");
    });
    // Red uses the live menu, so the testid carries the sessionId.
    expectCodingAgentTestId(replicaMenu()!, LIVE_CODING_AGENT, INACTIVE_CODING_AGENT);
  });

  it("opens the workgroup replica folder from a red (exited) workgroup replica", async () => {
    const fake = await setupPanel([
      coordSession(),
      memberSession({ status: { exited: 0 } }),
    ]);

    contextMenu(findRow(rendered!.root, memberRowTestId));

    let action: HTMLButtonElement | null = null;
    await waitFor(() => {
      const menu = replicaMenu();
      expect(menu).not.toBeNull();
      action = findReplicaFolderAction(menu!);
      expect(action).not.toBeNull();
    });

    click(action!);

    await waitFor(() => {
      const call = fake.lastCall("open_in_explorer");
      expect(call).toBeDefined();
      expect(call!.args.path).toBe(memberPath);
    });
    expect(fake.lastCall("open_in_explorer")!.args.path).not.toBe(memberMatrixPath);
  });

  it("broom on a red replica clears the task", async () => {
    const fake = await setupPanel([
      coordSession(),
      memberSession({ status: { exited: 0 } }),
    ]);

    contextMenu(findRow(rendered!.root, memberRowTestId));

    let broom: HTMLButtonElement | null = null;
    await waitFor(() => {
      const menu = replicaMenu();
      expect(menu).not.toBeNull();
      broom =
        Array.from(menu!.querySelectorAll("button")).find((b) =>
          b.textContent?.includes("Clear task title")
        ) ?? null;
      expect(broom).not.toBeNull();
      expect(broom!.disabled).toBe(false);
    });

    click(broom!);

    await waitFor(() => {
      const call = fake.lastCall("task_clean");
      expect(call).toBeDefined();
      // task_clean resolves the workgroup TASK.md from any session cwd under the
      // wg-* root; resolveWorkgroupSessionId returns the first non-placeholder
      // session (the coordinator) for the shared workgroup task.
      expect(call!.args.sessionId).toBe("coord-session");
    });
  });

  it("keeps the full menu PLUS broom on a green (running) replica", async () => {
    const fake = await setupPanel([coordSession(), memberSession()]);
    fake.resolve("get_settings", baseSettings());

    contextMenu(findRow(rendered!.root, memberRowTestId));

    await waitFor(() => {
      const menu = replicaMenu();
      expect(menu).not.toBeNull();
      expect(menu!.textContent).toContain("Restart Session");
    });
    const menu = replicaMenu()!;
    expect(menu.textContent).toContain("Coding Agent");
    expect(menu.textContent).toContain("Open Replica's Folder");
    expect(menu.textContent).toContain("Detach session");
    // The broom now renders in EVERY dot state, including green.
    expect(menu.textContent).toContain("Clear task title");
    // Live Coding Agent testid; clicking it swaps the menu for the picker.
    await expectClickOpensPicker(expectCodingAgentTestId(menu, LIVE_CODING_AGENT, INACTIVE_CODING_AGENT));
  });

  it("removes duplicate ProjectPanel live replica controls while preserving active-recording cancellation", async () => {
    const { voiceRecorder } = await vi.importActual<
      typeof import("../../shared/voice-recorder")
    >("../../shared/voice-recorder");
    const recordingSessionIdSpy = vi
      .spyOn(voiceRecorder, "recordingSessionId")
      .mockReturnValue("member-session");
    const cancelSpy = vi.spyOn(voiceRecorder, "cancel").mockImplementation(() => {});

    try {
      await setupPanel([coordSession(), memberSession()]);

      const row = findRow(rendered!.root, memberRowTestId);
      const cancelButton = row.querySelector<HTMLButtonElement>(".session-item-mic-cancel");

      expect(row.querySelector(".session-item-explorer")).toBeNull();
      expect(cancelButton).not.toBeNull();
      expect(row.querySelector(".session-item-mic")).toBeNull();
      expect(row.querySelector(".session-item-detach")).toBeNull();
      expect(row.querySelector(".session-item-telegram")).toBeNull();
      expect(row.querySelector(".session-item-close")).toBeNull();

      click(cancelButton!);
      expect(cancelSpy).toHaveBeenCalledTimes(1);
    } finally {
      cancelSpy.mockRestore();
      recordingSessionIdSpy.mockRestore();
    }
  });

  it("broom on a gray replica clears the task via a sibling workgroup session", async () => {
    const fake = await setupPanel([coordSession()]);

    contextMenu(findRow(rendered!.root, memberRowTestId));

    let broom: HTMLButtonElement | null = null;
    await waitFor(() => {
      const menu = replicaMenu();
      expect(menu).not.toBeNull();
      broom =
        Array.from(menu!.querySelectorAll("button")).find((b) =>
          b.textContent?.includes("Clear task title")
        ) ?? null;
      expect(broom).not.toBeNull();
      // A live coordinator session exists in the workgroup, so the broom is actionable.
      expect(broom!.disabled).toBe(false);
    });

    click(broom!);

    await waitFor(() => {
      const call = fake.lastCall("task_clean");
      expect(call).toBeDefined();
      // task_clean resolves the workgroup TASK.md from any session cwd under the
      // wg-* root; the gray member reuses the coordinator's session id.
      expect(call!.args.sessionId).toBe("coord-session");
    });
  });

  // ===== Broom-on-all-states + cold cleanAt fallback ===========

  // The broom now renders in every active (live) dot state, not just red/exited.
  // One representative each for running / idle / waiting; they share the
  // activeReplicaMenu code path and the default title is real, so it stays enabled.
  for (const variant of [
    { label: "running", overrides: {} as Partial<Session> },
    { label: "idle", overrides: { status: "idle" } as Partial<Session> },
    { label: "waiting", overrides: { waitingForInput: true } as Partial<Session> },
  ]) {
    it(`shows an enabled broom on a ${variant.label} replica`, async () => {
      await setupPanel([coordSession(), memberSession(variant.overrides)]);

      contextMenu(findRow(rendered!.root, memberRowTestId));

      let broom: HTMLButtonElement | null = null;
      await waitFor(() => {
        const menu = replicaMenu();
        expect(menu).not.toBeNull();
        broom = findBroom(menu!);
        expect(broom).not.toBeNull();
      });
      expect(broom!.disabled).toBe(false);
    });
  }

  it("disables the broom when the task title is the Clean sentinel (active menu)", async () => {
    await setupPanel([coordSession(), memberSession()], projectDiscovery("Clean"));

    await assertBroomState({ root: rendered!.root, disabled: true, title: "Nothing to clear" });
  });

  it("disables the broom when the task title is empty/missing (gray menu)", async () => {
    await setupPanel([coordSession()], projectDiscovery(null));

    await assertBroomState({ root: rendered!.root, disabled: true, title: "Nothing to clear" });
  });

  // A Clean title with a remaining description is actionable.
  it("enables the broom on a Clean title with a differing description", async () => {
    await setupPanel(
      [coordSession(), memberSession()],
      projectDiscovery("Clean", "Clean\n\nstale body text")
    );

    contextMenu(findRow(rendered!.root, memberRowTestId));

    let broom: HTMLButtonElement | null = null;
    await waitFor(() => {
      const menu = replicaMenu();
      expect(menu).not.toBeNull();
      broom = findBroom(menu!);
      expect(broom).not.toBeNull();
    });
    expect(broom!.disabled).toBe(false);
  });

  it("clears a cold workgroup via task_clean_at when no session resolves the root", async () => {
    const fake = await setupPanel([]);

    contextMenu(findRow(rendered!.root, memberRowTestId));

    let broom: HTMLButtonElement | null = null;
    await waitFor(() => {
      const menu = replicaMenu();
      expect(menu).not.toBeNull();
      broom = findBroom(menu!);
      expect(broom).not.toBeNull();
      // Real title, and the cold path no longer disables on "no session".
      expect(broom!.disabled).toBe(false);
    });

    click(broom!);

    await waitFor(() => {
      const call = fake.lastCall("task_clean_at");
      expect(call).toBeDefined();
      expect(call!.args.workgroupRoot).toBe(workgroupPath);
    });
    // The cold path must NOT fall back to the session-based command.
    expect(fake.lastCall("task_clean")).toBeUndefined();
  });

  // F3 (error path): a rejected task_clean_at must be swallowed by the catch in
  // clearReplicaTaskTitle. We assert the catch actually RAN by spying on
  // console.error — the "Failed to clear task title:" log only fires from inside
  // the catch, so removing the try/catch turns this test red. (A plain
  // not.toThrow() would pass regardless: the onClick wraps an async call, so the
  // rejection surfaces as an unhandled promise, never a synchronous throw.)
  it("swallows a task_clean_at rejection via the catch (F3)", async () => {
    const fake = await setupPanel([]);
    fake.reject("task_clean_at", "boom");
    const errorSpy = vi.spyOn(console, "error").mockImplementation(() => {});

    try {
      contextMenu(findRow(rendered!.root, memberRowTestId));

      let broom: HTMLButtonElement | null = null;
      await waitFor(() => {
        const menu = replicaMenu();
        expect(menu).not.toBeNull();
        broom = findBroom(menu!);
        expect(broom).not.toBeNull();
      });

      click(broom!);

      // The catch logs exactly this with the rejection reason; if the catch were
      // gone the rejection would go unhandled and the spy would never see it.
      await waitFor(() => {
        expect(
          errorSpy.mock.calls.some(
            (args) => args[0] === "Failed to clear task title:" && args[1] === "boom"
          )
        ).toBe(true);
      });
      expect(fake.lastCall("task_clean_at")).toBeDefined();
      // Menu still dismisses (synchronously, before the rejected await).
      expect(replicaMenu()).toBeNull();
    } finally {
      errorSpy.mockRestore();
    }
  });
});
