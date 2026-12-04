// @vitest-environment jsdom
import { describe, expect, it, vi } from "vitest";
import { render } from "solid-js/web";
import CodingAgentQuickConfiguration from "./CodingAgentQuickConfiguration";
import { CodingAgentsAPI, onCodingAgentInstallFinished } from "../../shared/ipc";
import {
  byTestId,
  card,
  cardKeys,
  CODEX_CMD,
  commandText,
  confirmButton,
  copyButton,
  emitFinished,
  failedLine,
  focusables,
  installBaseHooks,
  installButton,
  installInstallHooks,
  installRow,
  installRows,
  MINE_CMD,
  modal,
  row,
  setCurrentSettings,
  settings,
  settle,
  statusAfterCodexInstall,
  stubClipboard,
  unlisten,
} from "./CodingAgentQuickConfiguration.testkit";

vi.mock("../../shared/ipc", async () => {
  const { defaultReport, settings } = await import("./CodingAgentQuickConfiguration.testkit");
  return {
    SettingsAPI: {
      get: vi.fn(() => Promise.resolve(settings())),
      update: vi.fn(() => Promise.resolve()),
    },
    // The install listener must resolve to a function.
    onCodingAgentInstallFinished: vi.fn(() => Promise.resolve(() => {})),
    CodingAgentsAPI: {
      install: vi.fn(() => Promise.resolve()),
      getCatalogReport: vi.fn(() => Promise.resolve(defaultReport())),
      listReseedableCommands: vi.fn(() => Promise.resolve([])),
      reseedDefault: vi.fn(() => Promise.resolve({ dest: "", backupPath: "" })),
      welcomeStatus: vi.fn(() => Promise.resolve([])),
    },
  };
});

vi.mock("../../shared/stores/settings", async () => {
  const { createTestSettingsStore } = await import("../../shared/testing/base-settings");
  return {
    settingsStore: createTestSettingsStore(vi.fn()),
  };
});

describe("CodingAgentQuickConfiguration", () => {
  installBaseHooks();

  describe("Welcome install actions", () => {
    installInstallHooks();

    function renderInstall(
      showInstallStatus: boolean | undefined,
      onCancel?: () => void,
    ): () => void {
      const root = document.createElement("div");
      document.body.append(root);
      return render(
        () =>
          CodingAgentQuickConfiguration({
            title: "Welcome",
            message: "Pick one.",
            onClose: vi.fn(),
            onCancel,
            showInstallStatus,
          }),
        root,
      );
    }

    /** Mount with the flag on, flush the listen promise, and prove the gate opened. */
    async function mountReady(onCancel?: () => void): Promise<() => void> {
      const dispose = renderInstall(true, onCancel);
      await settle();
      expect(installButton("codex")?.getAttribute("data-ac-state")).toBe("idle");
      return dispose;
    }

    it.each([
      ["not loaded", null],
      ["missing key", settings()],
      ["explicit false", settings({ codingAgentInstallEnabled: false })],
    ] as const)("installation actions stay off with %s settings", async (_label, current) => {
      setCurrentSettings(current);
      const dispose = renderInstall(true);
      await settle();

      expect(document.querySelector(".onboarding-card-install")).toBeNull();
      expect(card("codex")).not.toBeNull();
      expect(byTestId("onboarding.agentPreset.codex.status")?.textContent).toBe("Not installed");
      expect(byTestId("onboarding.agentPreset.codex.tested")?.textContent).toBe(
        "AC Support: Stable",
      );
      card("codex").click();
      await settle();
      expect(byTestId<HTMLButtonElement>("onboarding.confirm")?.disabled).toBe(false);
      expect(CodingAgentsAPI.install).not.toHaveBeenCalled();
      dispose();
    });

    it("disabling installation removes the row and blocks its retained click callback", async () => {
      const dispose = await mountReady();
      const button = installButton("codex")!;
      // Solid delegates clicks through document. Reattach the retained button
      // after removal so the stale click reaches its original handler.
      setCurrentSettings(settings({ codingAgentInstallEnabled: false }));
      await settle();
      expect(document.querySelector(".onboarding-card-install")).toBeNull();
      document.body.append(button);
      button.click();
      await settle();
      expect(CodingAgentsAPI.install).not.toHaveBeenCalled();
      expect(button.getAttribute("data-ac-state")).toBe("idle");
      button.remove();
      dispose();
    });

    it("install_2736_shows_command_copy_and_install_only_for_a_missing_agent_with_a_command", async () => {
      const dispose = await mountReady();

      expect(commandText("codex")?.textContent).toBe(CODEX_CMD);
      expect(copyButton("codex")).not.toBeNull();
      expect(installButton("codex")).not.toBeNull();
      for (const key of ["claude", "pi", "custom"]) {
        expect(commandText(key)).toBeNull();
        expect(copyButton(key)).toBeNull();
        expect(installButton(key)).toBeNull();
      }

      dispose();
    });

    it("install_2736_renders_nothing_new_when_the_flag_is_off", async () => {
      const dispose = renderInstall(undefined);
      await settle();

      expect(cardKeys()).toHaveLength(5);
      for (const key of ["codex", "claude", "pi", "mine", "custom"]) {
        expect(commandText(key)).toBeNull();
        expect(copyButton(key)).toBeNull();
        expect(installButton(key)).toBeNull();
      }
      expect(onCodingAgentInstallFinished).not.toHaveBeenCalled();

      dispose();
    });

    it("install_2736_copy_writes_the_exact_command_to_the_clipboard", async () => {
      const writeText = vi.fn(() => Promise.resolve());
      stubClipboard(writeText);
      const dispose = await mountReady();

      copyButton("codex")!.click();
      await settle();

      expect(writeText).toHaveBeenCalledTimes(1);
      expect(writeText).toHaveBeenCalledWith(CODEX_CMD);

      dispose();
    });

    it("install_2736_copy_survives_a_throwing_clipboard_accessor", async () => {
      const consoleError = vi.spyOn(console, "error").mockImplementation(() => {});
      Object.defineProperty(navigator, "clipboard", {
        configurable: true,
        get() {
          throw new Error("clipboard is not available in a non-secure context");
        },
      });
      const dispose = await mountReady();

      copyButton("codex")!.click();
      await settle();
      expect(consoleError).toHaveBeenCalledTimes(1);
      expect(modal()).not.toBeNull();
      expect(copyButton("codex")).not.toBeNull();

      // The weaker case: the accessor works and writeText rejects.
      stubClipboard(() => Promise.reject(new Error("denied")));
      copyButton("codex")!.click();
      await settle();
      expect(consoleError).toHaveBeenCalledTimes(2);
      expect(modal()).not.toBeNull();

      consoleError.mockRestore();
      dispose();
    });

    it("install_2736_copy_does_not_change_the_card_selection", async () => {
      stubClipboard(() => Promise.resolve());
      const dispose = await mountReady();

      copyButton("codex")!.click();
      await settle();
      expect(card("codex").getAttribute("aria-pressed")).toBe("false");
      expect(confirmButton()?.disabled).toBe(true);

      card("codex").click();
      await settle();
      copyButton("codex")!.click();
      await settle();
      expect(card("codex").getAttribute("aria-pressed")).toBe("true");
      expect(confirmButton()?.disabled).toBe(false);

      dispose();
    });

    it("install_2736_install_click_invokes_the_backend_once_with_the_key", async () => {
      const dispose = await mountReady();

      installButton("codex")!.click();
      await settle();

      expect(CodingAgentsAPI.install).toHaveBeenCalledTimes(1);
      expect(CodingAgentsAPI.install).toHaveBeenCalledWith("codex");

      dispose();
    });

    it("install_2736_button_is_aria_disabled_and_labelled_installing_while_running", async () => {
      const dispose = await mountReady();

      installButton("codex")!.click();
      await settle();

      const button = installButton("codex")!;
      expect(button.getAttribute("aria-disabled")).toBe("true");
      expect(button.textContent).toBe("Installing...");
      expect(button.getAttribute("data-ac-state")).toBe("installing");
      expect(button.hasAttribute("disabled")).toBe(false);

      dispose();
    });

    it("install_2736_a_refused_invoke_re_enables_the_button_and_shows_the_failure_line", async () => {
      const consoleError = vi.spyOn(console, "error").mockImplementation(() => {});
      vi.mocked(CodingAgentsAPI.install).mockRejectedValue("already running");
      const dispose = await mountReady();

      installButton("codex")!.click();
      await settle();

      const button = installButton("codex")!;
      expect(button.getAttribute("aria-disabled")).toBe("false");
      expect(button.getAttribute("data-ac-state")).toBe("idle");
      expect(button.textContent).toBe("Install");
      expect(failedLine("codex")?.textContent).toBe("Install failed; see the app log.");
      expect(consoleError).toHaveBeenCalled();

      consoleError.mockRestore();
      dispose();
    });

    it("install_2736_ok_true_event_refetches_status_and_flips_the_row_to_installed", async () => {
      // The second response is a NEW array: the same reference would be a no-op write.
      vi.mocked(CodingAgentsAPI.welcomeStatus)
        .mockResolvedValueOnce(installRows())
        .mockResolvedValueOnce(statusAfterCodexInstall());
      const dispose = await mountReady();
      expect(CodingAgentsAPI.welcomeStatus).toHaveBeenCalledTimes(1);

      installButton("codex")!.click();
      await settle();
      await emitFinished({
        key: "codex",
        command: CODEX_CMD,
        ok: true,
        detail: "ok",
        exitCode: 0,
        stdout: "",
        stderr: "",
      });

      expect(CodingAgentsAPI.welcomeStatus).toHaveBeenCalledTimes(2);
      expect(byTestId("onboarding.agentPreset.codex.status")?.textContent).toBe("Installed");
      expect(installRow("codex")).toBeNull();
      expect(failedLine("codex")).toBeNull();

      dispose();
    });

    it("install_2736_ok_true_event_re_sorts_the_list", async () => {
      vi.mocked(CodingAgentsAPI.welcomeStatus)
        .mockResolvedValueOnce(installRows())
        .mockResolvedValueOnce([
          row("codex", false, CODEX_CMD, "high"),
          row("claude", true, "npm install -g claude", "medium"),
          row("pi", false, null, "low"),
          row("mine", true, MINE_CMD),
        ]);
      const dispose = await mountReady();
      const before = cardKeys();
      expect(before.indexOf("mine")).toBeGreaterThan(before.indexOf("codex"));

      installButton("mine")!.click();
      await settle();
      await emitFinished({
        key: "mine",
        command: MINE_CMD,
        ok: true,
        detail: "ok",
        exitCode: 0,
        stdout: "",
        stderr: "",
      });

      const after = cardKeys();
      expect(after).not.toEqual(before);
      expect(after.indexOf("mine")).toBeLessThan(after.indexOf("codex"));
      expect(after.indexOf("mine")).toBeLessThan(after.indexOf("pi"));

      dispose();
    });

    it("install_2736_ok_false_event_keeps_the_row_missing_and_shows_the_failure_line", async () => {
      const dispose = await mountReady();

      installButton("codex")!.click();
      await settle();
      await emitFinished({
        key: "codex",
        command: CODEX_CMD,
        ok: false,
        detail: "exit code 1",
        exitCode: 1,
        stdout: "",
        stderr: "",
      });

      expect(byTestId("onboarding.agentPreset.codex.status")?.textContent).toBe("Not installed");
      // P6 supersedes the P5 text: an event-driven failure has output.
      expect(failedLine("codex")?.textContent).toBe("Install failed.");
      const button = installButton("codex")!;
      expect(button.getAttribute("aria-disabled")).toBe("false");
      expect(button.getAttribute("data-ac-state")).toBe("idle");

      dispose();
    });

    it("install_2736_event_for_another_key_does_not_touch_this_row", async () => {
      const dispose = await mountReady();

      installButton("codex")!.click();
      await settle();
      await emitFinished({
        key: "mine",
        command: MINE_CMD,
        ok: false,
        detail: "exit code 1",
        exitCode: 1,
        stdout: "",
        stderr: "",
      });

      expect(installButton("codex")?.getAttribute("data-ac-state")).toBe("installing");
      expect(installButton("codex")?.textContent).toBe("Installing...");
      expect(failedLine("codex")).toBeNull();

      dispose();
    });

    it("install_2736_retry_after_a_failure_is_allowed", async () => {
      const dispose = await mountReady();

      installButton("codex")!.click();
      await settle();
      await emitFinished({
        key: "codex",
        command: CODEX_CMD,
        ok: false,
        detail: "exit code 1",
        exitCode: 1,
        stdout: "",
        stderr: "",
      });
      expect(failedLine("codex")).not.toBeNull();

      installButton("codex")!.click();
      await settle();

      expect(CodingAgentsAPI.install).toHaveBeenCalledTimes(2);
      expect(failedLine("codex")).toBeNull();
      expect(installButton("codex")?.getAttribute("data-ac-state")).toBe("installing");

      dispose();
    });

    it("install_2736_installed_row_renders_no_install_row_even_if_a_command_exists", async () => {
      const dispose = await mountReady();

      expect(byTestId("onboarding.agentPreset.claude.status")?.textContent).toBe("Installed");
      expect(installRow("claude")).toBeNull();
      expect(commandText("claude")).toBeNull();

      dispose();
    });

    it("install_2736_listener_is_disposed_on_unmount", async () => {
      const dispose = await mountReady();
      const calls = vi.mocked(CodingAgentsAPI.welcomeStatus).mock.calls.length;

      dispose();
      expect(unlisten).toHaveBeenCalledTimes(1);
      await emitFinished({
        key: "codex",
        command: CODEX_CMD,
        ok: true,
        detail: "ok",
        exitCode: 0,
        stdout: "",
        stderr: "",
      });
      expect(CodingAgentsAPI.welcomeStatus).toHaveBeenCalledTimes(calls);

      // Late resolution: unmount while the listen promise is still pending.
      document.body.innerHTML = "";
      let resolveListen!: (fn: () => void) => void;
      vi.mocked(onCodingAgentInstallFinished).mockImplementationOnce(
        () =>
          new Promise((resolve) => {
            resolveListen = resolve;
          }),
      );
      const lateUnlisten = vi.fn();
      const disposeLate = renderInstall(true);
      await settle();
      disposeLate();
      expect(lateUnlisten).not.toHaveBeenCalled();
      resolveListen(lateUnlisten);
      await settle();
      expect(lateUnlisten).toHaveBeenCalledTimes(1);
    });

    it("install_2736_no_control_is_nested_inside_the_card_button", async () => {
      const dispose = await mountReady();

      const cards = Array.from(
        document.querySelectorAll<HTMLElement>('[data-ac-role="agent-preset"]'),
      );
      expect(cards).toHaveLength(5);
      for (const el of cards) {
        expect(el.querySelectorAll("button")).toHaveLength(0);
      }
      for (const key of ["codex", "mine"]) {
        expect(copyButton(key)!.closest("button")).toBe(copyButton(key));
        expect(installButton(key)!.closest("button")).toBe(installButton(key));
        expect(card(key).contains(copyButton(key))).toBe(false);
      }

      dispose();
    });

    it("install_2736_tab_order_is_card_then_copy_then_install", async () => {
      const dispose = await mountReady();

      const order = focusables();
      for (const key of ["codex", "mine"]) {
        const cardIndex = order.indexOf(card(key));
        expect(cardIndex).toBeGreaterThanOrEqual(0);
        expect(order[cardIndex + 1]).toBe(copyButton(key));
        expect(order[cardIndex + 2]).toBe(installButton(key));
        const nextRow = card(key).parentElement!.nextElementSibling;
        const nextCard = nextRow?.querySelector('[data-ac-role="agent-preset"]');
        expect(nextCard).toBeTruthy();
        expect(order[cardIndex + 3]).toBe(nextCard);
      }

      dispose();
    });

    it("install_2736_copy_and_install_are_keyboard_activatable", async () => {
      const writeText = vi.fn(() => Promise.resolve());
      stubClipboard(writeText);
      const dispose = await mountReady();

      for (const button of [copyButton("mine")!, installButton("mine")!]) {
        expect(button.tagName).toBe("BUTTON");
        expect(button.getAttribute("type")).toBe("button");
        button.focus();
        expect(document.activeElement).toBe(button);
        // A native button turns Enter/Space into this click; jsdom does not
        // synthesise it from a keydown.
        button.click();
        await settle();
      }

      expect(writeText).toHaveBeenCalledWith(MINE_CMD);
      expect(CodingAgentsAPI.install).toHaveBeenCalledWith("mine");

      dispose();
    });

    it("install_2736_both_controls_have_an_accessible_name_naming_the_agent", async () => {
      const dispose = await mountReady();

      expect(copyButton("codex")?.getAttribute("aria-label")).toBe(
        "Copy the install command for Codex",
      );
      expect(installButton("codex")?.getAttribute("aria-label")).toBe("Install Codex");
      expect(copyButton("mine")?.getAttribute("aria-label")).toBe(
        "Copy the install command for My Agent",
      );
      expect(installButton("mine")?.getAttribute("aria-label")).toBe("Install My Agent");
      expect(copyButton("codex")?.getAttribute("title")).toBe("Copy");

      dispose();
    });

    it("install_2736_the_flag_off_row_adds_no_focusable_element_and_no_aria", async () => {
      const dispose = renderInstall(undefined);
      await settle();

      const wrappers = Array.from(document.querySelectorAll<HTMLElement>(".onboarding-card-row"));
      expect(wrappers).toHaveLength(5);
      for (const wrapper of wrappers) {
        expect(Array.from(wrapper.attributes).map((attr) => attr.name)).toEqual(["class"]);
        const inner = focusables().filter((el) => wrapper.contains(el));
        expect(inner).toHaveLength(1);
        expect(inner[0].getAttribute("data-ac-role")).toBe("agent-preset");
      }
      expect(card("codex").getAttribute("aria-label")).toBe("Select Codex");
      const testIds = Array.from(
        document.querySelectorAll('[data-ac-testid^="onboarding.agentPreset."]'),
      ).map((el) => el.getAttribute("data-ac-testid"));
      expect(testIds).toEqual(cardKeys().map((key) => `onboarding.agentPreset.${key}`));

      dispose();
    });

    it("install_2736_focus_stays_in_the_modal_while_installing", async () => {
      const onCancel = vi.fn();
      const dispose = await mountReady(onCancel);

      const button = installButton("codex")!;
      button.focus();
      button.click();
      await settle();

      expect(document.activeElement).toBe(installButton("codex"));
      expect(modal().contains(document.activeElement)).toBe(true);
      expect(button.getAttribute("aria-disabled")).toBe("true");
      expect(button.hasAttribute("disabled")).toBe(false);
      button.click();
      await settle();
      expect(CodingAgentsAPI.install).toHaveBeenCalledTimes(1);

      document.activeElement!.dispatchEvent(
        new KeyboardEvent("keydown", { key: "Escape", bubbles: true }),
      );
      expect(onCancel).toHaveBeenCalledTimes(1);

      dispose();
    });

    it("install_2736_focus_moves_to_the_card_when_the_install_row_unmounts", async () => {
      vi.mocked(CodingAgentsAPI.welcomeStatus)
        .mockResolvedValueOnce(installRows())
        .mockResolvedValueOnce(statusAfterCodexInstall());
      const onCancel = vi.fn();
      const dispose = await mountReady(onCancel);

      installButton("codex")!.focus();
      installButton("codex")!.click();
      await settle();
      await emitFinished({
        key: "codex",
        command: CODEX_CMD,
        ok: true,
        detail: "ok",
        exitCode: 0,
        stdout: "",
        stderr: "",
      });

      expect(installRow("codex")).toBeNull();
      expect(document.activeElement).toBe(card("codex"));
      document.activeElement!.dispatchEvent(
        new KeyboardEvent("keydown", { key: "Escape", bubbles: true }),
      );
      expect(onCancel).toHaveBeenCalledTimes(1);

      dispose();
    });
  });
});
