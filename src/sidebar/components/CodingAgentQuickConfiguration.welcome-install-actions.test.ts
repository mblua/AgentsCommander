// @vitest-environment jsdom
import { describe, expect, it, vi } from "vitest";
import { render } from "solid-js/web";
import CodingAgentQuickConfiguration, {
  formatInstallOutput,
} from "./CodingAgentQuickConfiguration";
import type {
  CatalogReport,
  CodingAgentInstallFinished,
  CodingAgentWelcomeStatus,
} from "../../shared/types";
import { CodingAgentsAPI, onCodingAgentInstallFinished } from "../../shared/ipc";
import { codingAgentsStore } from "../stores/coding-agents";
import { declValue, scanRules, soleRuleBody } from "../styles/css-test-helpers";
import { readFileSync } from "node:fs";
import {
  byTestId,
  card,
  cardKeys,
  CODEX_CMD,
  copyButton,
  emitFinished,
  failedLine,
  focusables,
  installBaseHooks,
  installButton,
  installCatalog,
  installInstallHooks,
  installRow,
  installRows,
  MINE_CMD,
  modal,
  NodeEventHost,
  report,
  row,
  setFinishedHandler,
  settle,
  statusAfterCodexInstall,
  stubClipboard,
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

    it("install_2736_install_is_inert_until_the_listener_promise_resolves", async () => {
      let resolveListen!: (fn: () => void) => void;
      vi.mocked(onCodingAgentInstallFinished).mockImplementationOnce((callback) => {
        setFinishedHandler(callback);
        return new Promise((resolve) => {
          resolveListen = resolve;
        });
      });
      const dispose = renderInstall(true);
      await settle();

      const button = () => installButton("codex")!;
      expect(button().getAttribute("aria-disabled")).toBe("true");
      expect(button().getAttribute("data-ac-state")).toBe("pending");
      expect(button().textContent).toBe("Install");
      button().click();
      await settle();
      expect(CodingAgentsAPI.install).toHaveBeenCalledTimes(0);

      resolveListen(vi.fn());
      await settle();
      expect(button().getAttribute("data-ac-state")).toBe("idle");
      button().click();
      await settle();
      expect(CodingAgentsAPI.install).toHaveBeenCalledTimes(1);

      // A fast failure completion must settle the row.
      await emitFinished({
        key: "codex",
        command: CODEX_CMD,
        ok: false,
        detail: "exit code 1",
        exitCode: 1,
        stdout: "",
        stderr: "",
      });
      expect(button().getAttribute("data-ac-state")).toBe("idle");
      expect(button().getAttribute("aria-disabled")).toBe("false");
      expect(failedLine("codex")?.textContent).toBe("Install failed.");

      dispose();
    });

    it("install_2736_a_rejected_listener_registration_blocks_install_and_shows_the_hint", async () => {
      const consoleError = vi.spyOn(console, "error").mockImplementation(() => {});
      const unhandled = vi.fn();
      // Node test host: an unhandled rejection is reported on the process.
      const host = (globalThis as unknown as { process: NodeEventHost }).process;
      host.on("unhandledRejection", unhandled);
      vi.mocked(onCodingAgentInstallFinished).mockImplementationOnce(() =>
        Promise.reject(new Error("listen failed")),
      );
      const writeText = vi.fn(() => Promise.resolve());
      stubClipboard(writeText);
      const dispose = renderInstall(true);
      await settle();

      expect(modal()).not.toBeNull();
      copyButton("codex")!.click();
      await settle();
      expect(writeText).toHaveBeenCalledWith(CODEX_CMD);

      const button = installButton("codex")!;
      expect(button.getAttribute("aria-disabled")).toBe("true");
      expect(button.getAttribute("data-ac-state")).toBe("blocked");
      button.click();
      await settle();
      expect(CodingAgentsAPI.install).toHaveBeenCalledTimes(0);
      expect(failedLine("codex")?.textContent).toBe("Install is unavailable; see the app log.");
      expect(consoleError).toHaveBeenCalled();
      expect(unhandled).not.toHaveBeenCalled();

      host.off("unhandledRejection", unhandled);
      consoleError.mockRestore();
      dispose();
    });

    function deferredStatus() {
      let resolve!: (rows: CodingAgentWelcomeStatus[]) => void;
      let reject!: (reason: unknown) => void;
      const promise = new Promise<CodingAgentWelcomeStatus[]>((res, rej) => {
        resolve = res;
        reject = rej;
      });
      return { promise, resolve, reject };
    }

    const bothInstalled = (): CodingAgentWelcomeStatus[] => [
      row("codex", true, CODEX_CMD, "high"),
      row("claude", true, "npm install -g claude", "medium"),
      row("pi", false, null, "low"),
      row("mine", true, MINE_CMD),
    ];

    it("install_2736_another_rows_completion_keeps_focus_in_the_modal", async () => {
      const readA = deferredStatus();
      vi.mocked(CodingAgentsAPI.welcomeStatus)
        .mockResolvedValueOnce(installRows())
        .mockReturnValueOnce(readA.promise)
        .mockResolvedValueOnce(bothInstalled());
      const onCancel = vi.fn();
      const dispose = await mountReady(onCancel);

      installButton("codex")!.click();
      installButton("mine")!.click();
      await settle();
      installButton("codex")!.focus();

      // Codex completes; its status read stays pending.
      await emitFinished({
        key: "codex",
        command: CODEX_CMD,
        ok: true,
        detail: "ok",
        exitCode: 0,
        stdout: "",
        stderr: "",
      });
      expect(document.activeElement).toBe(installButton("codex"));
      // Mine completes; its read removes BOTH install rows.
      await emitFinished({
        key: "mine",
        command: MINE_CMD,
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

    it("install_2736_an_older_status_response_does_not_overwrite_a_newer_one", async () => {
      const consoleError = vi.spyOn(console, "error").mockImplementation(() => {});
      const codexOnly = (): CodingAgentWelcomeStatus[] => [
        row("codex", true, CODEX_CMD, "high"),
        row("claude", true, "npm install -g claude", "medium"),
        row("pi", false, null, "low"),
        row("mine", false, MINE_CMD),
      ];
      const mineIsLatest = () => {
        expect(byTestId("onboarding.agentPreset.mine.status")?.textContent).toBe("Installed");
        expect(installRow("mine")).toBeNull();
        const keys = cardKeys();
        expect(keys.indexOf("mine")).toBeLessThan(keys.indexOf("pi"));
      };

      for (const lateA of ["resolve", "reject"] as const) {
        const readA = deferredStatus();
        const readB = deferredStatus();
        vi.mocked(CodingAgentsAPI.welcomeStatus)
          .mockResolvedValueOnce(installRows())
          .mockReturnValueOnce(readA.promise)
          .mockReturnValueOnce(readB.promise);
        const dispose = await mountReady();

        installButton("codex")!.click();
        installButton("mine")!.click();
        await settle();
        await emitFinished({
          key: "codex",
          command: CODEX_CMD,
          ok: true,
          detail: "ok",
          exitCode: 0,
          stdout: "",
          stderr: "",
        }); // read A
        await emitFinished({
          key: "mine",
          command: MINE_CMD,
          ok: true,
          detail: "ok",
          exitCode: 0,
          stdout: "",
          stderr: "",
        }); // read B

        readB.resolve(bothInstalled());
        await settle();
        mineIsLatest();

        if (lateA === "resolve") readA.resolve(codexOnly());
        else readA.reject("late failure");
        await settle();
        mineIsLatest();
        expect(consoleError).not.toHaveBeenCalled();

        dispose();
        document.body.innerHTML = "";
      }

      consoleError.mockRestore();
    });

    it("install_2736_a_failed_status_read_keeps_focus_in_the_modal", async () => {
      const consoleError = vi.spyOn(console, "error").mockImplementation(() => {});
      vi.mocked(CodingAgentsAPI.welcomeStatus)
        .mockResolvedValueOnce(installRows())
        .mockRejectedValueOnce("status failure");
      const onCancel = vi.fn();
      const dispose = await mountReady(onCancel);

      installButton("codex")!.focus();
      installButton("codex")!.click();
      await settle();
      // The current read fails: the empty status removes every install row.
      await emitFinished({
        key: "codex",
        command: CODEX_CMD,
        ok: false,
        detail: "exit code 1",
        exitCode: 1,
        stdout: "",
        stderr: "",
      });

      expect(consoleError).toHaveBeenCalledTimes(1);
      expect(installRow("codex")).toBeNull();
      expect(document.activeElement).toBe(card("codex"));
      document.activeElement!.dispatchEvent(
        new KeyboardEvent("keydown", { key: "Escape", bubbles: true }),
      );
      expect(onCancel).toHaveBeenCalledTimes(1);

      consoleError.mockRestore();
      dispose();
    });

    // Install failure output disclosure. Continues the P5 numbering at 32.
    const outputToggle = (key: string) =>
      byTestId<HTMLButtonElement>(`onboarding.agentPreset.${key}.outputToggle`);
    const outputBox = (key: string) => byTestId(`onboarding.agentPreset.${key}.output`);
    const FAIL_STDOUT = "added 0 packages\n";
    const FAIL_STDERR = "npm ERR! code E404\r\n";

    async function failInstall(
      key: string,
      command: string,
      extra: Partial<CodingAgentInstallFinished> = {},
    ): Promise<void> {
      installButton(key)!.click();
      await settle();
      await emitFinished({
        key,
        command,
        ok: false,
        detail: "exit code 1",
        exitCode: 1,
        stdout: FAIL_STDOUT,
        stderr: FAIL_STDERR,
        ...extra,
      });
    }

    it("install_2736_format_install_output_is_byte_exact", () => {
      const base: CodingAgentInstallFinished = {
        key: "codex",
        command: "npm i -g x",
        ok: false,
        detail: "exit code 1",
        exitCode: 1,
        stdout: "",
        stderr: "",
      };
      const marker = "[... output truncated to the last 8192 bytes ...]\n";
      const cases: Array<[Partial<CodingAgentInstallFinished>, string]> = [
        [
          { stdout: "out", stderr: "err", exitCode: 3, detail: "exit code 3" },
          "$ npm i -g x\nout\nerr\nexit code: 3 (exit code 3)",
        ],
        [
          { stderr: "err", exitCode: 2, detail: "exit code 2" },
          "$ npm i -g x\nerr\nexit code: 2 (exit code 2)",
        ],
        [
          { exitCode: null, detail: "timed out after 300s (killed)" },
          "$ npm i -g x\nexit code: n/a (timed out after 300s (killed))",
        ],
        [
          { stdout: "o", exitCode: null, detail: "spawn failed" },
          "$ npm i -g x\no\nexit code: n/a (spawn failed)",
        ],
        [
          { stdout: `${marker}  tail` },
          `$ npm i -g x\n${marker}  tail\nexit code: 1 (exit code 1)`,
        ],
        [{ stdout: "a\n", stderr: "b\r\n" }, "$ npm i -g x\na\nb\nexit code: 1 (exit code 1)"],
        [{ stdout: "a\n\n" }, "$ npm i -g x\na\n\nexit code: 1 (exit code 1)"],
      ];
      for (const [fields, expected] of cases) {
        const text = formatInstallOutput({ ...base, ...fields });
        expect(text).toBe(expected);
        expect(text).not.toContain("\r");
      }
    });

    it("install_2736_ok_false_event_shows_a_collapsed_disclosure", async () => {
      const dispose = await mountReady();
      await failInstall("codex", CODEX_CMD);

      expect(failedLine("codex")?.textContent).toBe("Install failed.");
      expect(outputToggle("codex")?.getAttribute("aria-expanded")).toBe("false");
      expect(outputToggle("codex")?.textContent).toBe("Show output");
      expect(outputToggle("codex")?.getAttribute("aria-label")).toBe(
        "Show the install output for Codex",
      );
      expect(outputBox("codex")).toBeNull();

      dispose();
    });

    it("install_2736_show_output_expands_and_hide_collapses", async () => {
      const dispose = await mountReady();
      await failInstall("codex", CODEX_CMD);

      const toggle = outputToggle("codex")!;
      toggle.focus();
      toggle.click();
      await settle();
      expect(toggle.getAttribute("aria-expanded")).toBe("true");
      expect(toggle.textContent).toBe("Hide output");
      const box = outputBox("codex")!;
      expect(box.tagName).toBe("PRE");
      expect(box.textContent).toBe(
        formatInstallOutput({
          key: "codex",
          command: CODEX_CMD,
          ok: false,
          detail: "exit code 1",
          exitCode: 1,
          stdout: FAIL_STDOUT,
          stderr: FAIL_STDERR,
        }),
      );
      expect(box.getAttribute("tabindex")).toBe("0");
      // jsdom cannot measure the scroll; the declarations pin the row width.
      // Real file: URL base (see sidebar-compact.test.ts); sheets in load order.
      const read = (f: string) => readFileSync(new URL(f, import.meta.url), "utf8");
      const css = read("../styles/sidebar.css") + read("../styles/onboarding-modal.css");
      const body = soleRuleBody(
        scanRules(css.replace(/\/\*[\s\S]*?\*\//g, (m) => m.replace(/[^\r\n]/g, " "))),
        ".onboarding-install-output",
      );
      expect(declValue(body, "overflow")).toBe("auto");
      expect(declValue(body, "white-space")).toBe("pre-wrap");

      toggle.click();
      await settle();
      expect(outputBox("codex")).toBeNull();
      expect(outputToggle("codex")).toBe(toggle);
      expect(document.activeElement).toBe(toggle);
      expect(toggle.getAttribute("aria-expanded")).toBe("false");

      dispose();
    });

    it("install_2736_a_refused_invoke_shows_no_output_toggle", async () => {
      const consoleError = vi.spyOn(console, "error").mockImplementation(() => {});
      vi.mocked(CodingAgentsAPI.install).mockRejectedValue("already running");
      const dispose = await mountReady();

      installButton("codex")!.click();
      await settle();

      expect(failedLine("codex")?.textContent).toBe("Install failed; see the app log.");
      expect(outputToggle("codex")).toBeNull();
      expect(outputBox("codex")).toBeNull();

      consoleError.mockRestore();
      dispose();
    });

    it("install_2736_output_box_renders_process_text_as_text", async () => {
      const stderr = '<img src=x onerror="alert(1)"> &amp; done';
      const dispose = await mountReady();
      await failInstall("codex", CODEX_CMD, { stdout: "", stderr });

      outputToggle("codex")!.click();
      await settle();
      const box = outputBox("codex")!;
      expect(box.textContent).toBe(`$ ${CODEX_CMD}\n${stderr}\nexit code: 1 (exit code 1)`);
      expect(box.querySelector("img")).toBeNull();
      expect(Array.from(box.querySelectorAll("*"), (el) => el.tagName)).toEqual(["SPAN"]);

      dispose();
    });

    it("install_2736_expanded_output_stays_inside_the_focus_trap", async () => {
      const onCancel = vi.fn();
      const dispose = await mountReady(onCancel);
      await failInstall("codex", CODEX_CMD);

      outputToggle("codex")!.click();
      await settle();
      const box = outputBox("codex")!;
      box.focus();
      expect(document.activeElement).toBe(box);
      box.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
      expect(onCancel).toHaveBeenCalledTimes(1);
      expect(focusables()).toContain(box);
      expect(focusables()).toContain(outputToggle("codex"));

      dispose();
    });

    it("install_2736_expanded_tab_order_is_card_copy_install_toggle_output", async () => {
      const dispose = await mountReady();
      await failInstall("codex", CODEX_CMD);
      outputToggle("codex")!.click();
      await settle();

      const order = focusables();
      const cardIndex = order.indexOf(card("codex"));
      expect(cardIndex).toBeGreaterThanOrEqual(0);
      expect(order.slice(cardIndex, cardIndex + 5)).toEqual([
        card("codex"),
        copyButton("codex"),
        installButton("codex"),
        outputToggle("codex"),
        outputBox("codex"),
      ]);
      const nextRow = card("codex").parentElement!.nextElementSibling;
      const nextCard = nextRow?.querySelector('[data-ac-role="agent-preset"]');
      expect(nextCard).toBeTruthy();
      expect(order[cardIndex + 5]).toBe(nextCard);

      dispose();
    });

    it("install_2736_retry_clears_the_stored_output_and_the_expanded_flag", async () => {
      const dispose = await mountReady();
      await failInstall("codex", CODEX_CMD);
      outputToggle("codex")!.click();
      await settle();
      expect(outputBox("codex")).not.toBeNull();

      installButton("codex")!.click();
      await settle();
      expect(installButton("codex")?.getAttribute("data-ac-state")).toBe("installing");
      expect(failedLine("codex")).toBeNull();
      expect(outputToggle("codex")).toBeNull();
      expect(outputBox("codex")).toBeNull();

      // A repeat failure opens collapsed.
      await emitFinished({
        key: "codex",
        command: CODEX_CMD,
        ok: false,
        detail: "exit code 1",
        exitCode: 1,
        stdout: "",
        stderr: "again",
      });
      expect(outputToggle("codex")?.getAttribute("aria-expanded")).toBe("false");
      expect(outputBox("codex")).toBeNull();

      dispose();
    });

    it("install_2736_ok_true_clears_a_previously_failed_rows_disclosure", async () => {
      vi.mocked(CodingAgentsAPI.welcomeStatus)
        .mockResolvedValueOnce(installRows())
        .mockResolvedValueOnce(installRows())
        .mockResolvedValueOnce(statusAfterCodexInstall());
      const onCancel = vi.fn();
      const dispose = await mountReady(onCancel);
      await failInstall("codex", CODEX_CMD);
      outputToggle("codex")!.click();
      await settle();
      outputBox("codex")!.focus();
      expect(document.activeElement).toBe(outputBox("codex"));

      await emitFinished({
        key: "codex",
        command: CODEX_CMD,
        ok: true,
        detail: "ok",
        exitCode: 0,
        stdout: "",
        stderr: "",
      });

      expect(failedLine("codex")).toBeNull();
      expect(outputToggle("codex")).toBeNull();
      expect(installRow("codex")).toBeNull();
      expect(outputBox("codex")).toBeNull();
      expect(document.activeElement).toBe(card("codex"));
      document.activeElement!.dispatchEvent(
        new KeyboardEvent("keydown", { key: "Escape", bubbles: true }),
      );
      expect(onCancel).toHaveBeenCalledTimes(1);

      dispose();
    });

    it("install_2736_a_second_rows_failure_does_not_expand_this_one", async () => {
      const dispose = await mountReady();
      await failInstall("codex", CODEX_CMD);
      await failInstall("mine", MINE_CMD);

      outputToggle("codex")!.click();
      await settle();
      expect(outputToggle("codex")?.getAttribute("aria-expanded")).toBe("true");
      expect(outputToggle("mine")?.getAttribute("aria-expanded")).toBe("false");
      expect(outputBox("mine")).toBeNull();

      outputToggle("mine")!.click();
      await settle();
      expect(outputBox("codex")?.textContent?.startsWith(`$ ${CODEX_CMD}\n`)).toBe(true);
      expect(outputBox("mine")?.textContent?.startsWith(`$ ${MINE_CMD}\n`)).toBe(true);

      dispose();
    });

    // A catalog refresh that drops (false) or restores (true) codex.
    async function refreshCatalog(withCodex: boolean): Promise<void> {
      const catalog = installCatalog().filter((def) => withCodex || def.key !== "codex");
      vi.mocked(CodingAgentsAPI.getCatalogReport).mockResolvedValue(report({ catalog }));
      await codingAgentsStore.refresh();
      await settle();
      expect(card("codex") !== null).toBe(withCodex);
    }

    function expectCleanCodexRow(): void {
      expect(installButton("codex")).not.toBeNull();
      expect(failedLine("codex")).toBeNull();
      expect(outputToggle("codex")).toBeNull();
      expect(outputBox("codex")).toBeNull();
      expect(installButton("codex")?.getAttribute("aria-disabled")).toBe("false");
      expect(installButton("codex")?.getAttribute("data-ac-state")).toBe("idle");
    }

    it("install_2736_a_removed_and_restored_agent_shows_no_failure_state", async () => {
      const dispose = await mountReady();
      installButton("codex")!.click();
      await settle();

      await refreshCatalog(false);
      await emitFinished({
        key: "codex",
        command: CODEX_CMD,
        ok: false,
        detail: "exit code 1",
        exitCode: 1,
        stdout: FAIL_STDOUT,
        stderr: FAIL_STDERR,
      });
      await refreshCatalog(true);

      expectCleanCodexRow();

      dispose();
    });

    it("install_2736_catalog_refresh_prunes_a_removed_keys_failure_state", async () => {
      const dispose = await mountReady();
      await failInstall("codex", CODEX_CMD);
      outputToggle("codex")!.click();
      await settle();
      expect(outputBox("codex")).not.toBeNull();

      await refreshCatalog(false);
      await refreshCatalog(true);

      expectCleanCodexRow();

      dispose();
    });

    it("install_2736_a_refresh_that_keeps_the_agent_keeps_its_failure", async () => {
      const dispose = await mountReady();
      await failInstall("codex", CODEX_CMD);
      outputToggle("codex")!.click();
      await settle();
      const text = outputBox("codex")!.textContent;

      await refreshCatalog(true);

      expect(failedLine("codex")?.textContent).toBe("Install failed.");
      expect(outputToggle("codex")?.getAttribute("aria-expanded")).toBe("true");
      expect(outputBox("codex")?.textContent).toBe(text);

      dispose();
    });

    it("install_2736_the_mid_refresh_window_does_not_lose_the_state", async () => {
      const dispose = await mountReady();
      await failInstall("codex", CODEX_CMD);
      outputToggle("codex")!.click();
      await settle();
      const text = outputBox("codex")!.textContent;

      let resolveReport!: (value: CatalogReport) => void;
      const pendingReport = new Promise<CatalogReport>((resolve) => {
        resolveReport = resolve;
      });
      vi.mocked(CodingAgentsAPI.getCatalogReport).mockReturnValueOnce(pendingReport);
      const refreshing = codingAgentsStore.refresh();
      await settle();

      // The window was really entered: loading, and the row unmounted.
      expect(byTestId("onboarding.catalog.loading")).not.toBeNull();
      expect(card("codex")).toBeNull();

      resolveReport(report({ catalog: installCatalog() }));
      await refreshing;
      await settle();

      expect(card("codex")).not.toBeNull();
      expect(failedLine("codex")?.textContent).toBe("Install failed.");
      expect(outputToggle("codex")?.getAttribute("aria-expanded")).toBe("true");
      expect(outputBox("codex")?.textContent).toBe(text);

      dispose();
    });

    it("layout_2784_the_install_row_is_a_sibling_inside_the_card_wrapper", async () => {
      const dispose = renderInstall(true);
      await settle();

      const wrapper = card("codex").parentElement!;
      expect(wrapper.classList.contains("onboarding-card-row")).toBe(true);
      const install = installRow("codex")!;
      expect(install).not.toBeNull();
      expect(install.parentElement).toBe(wrapper);
      expect(card("codex").querySelectorAll("button")).toHaveLength(0);
      expect(install.previousElementSibling).toBe(card("codex"));

      dispose();
    });
  });
});
