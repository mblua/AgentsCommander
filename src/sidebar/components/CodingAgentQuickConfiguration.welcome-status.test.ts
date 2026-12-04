// @vitest-environment jsdom
import { describe, expect, it, vi } from "vitest";
import { render } from "solid-js/web";
import CodingAgentQuickConfiguration from "./CodingAgentQuickConfiguration";
import type { CodingAgentWelcomeStatus } from "../../shared/types";
import { SettingsAPI, CodingAgentsAPI } from "../../shared/ipc";
import { codingAgentsStore } from "../stores/coding-agents";
import { declValue, scanRules } from "../styles/css-test-helpers";
import { readFileSync } from "node:fs";
import {
  byTestId,
  catalogDef,
  installBaseHooks,
  modalState,
  report,
  selectCodexAndConfirm,
  settle,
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

  describe("Welcome status chips", () => {
    const welcomeCatalog = () => [
      catalogDef("codex", "Codex", "codex"),
      catalogDef("claude", "Claude Code", "claude"),
      catalogDef("pi", "Pi", "pi"),
      catalogDef("mine", "My Agent", "mine"),
    ];

    function statusRow(
      key: string,
      installed: boolean,
      testedLevel: CodingAgentWelcomeStatus["testedLevel"],
    ): CodingAgentWelcomeStatus {
      return { key, installed, testedLevel, installCommand: null };
    }

    const welcomeRows = (): CodingAgentWelcomeStatus[] => [
      statusRow("codex", false, "high"),
      statusRow("claude", true, "medium"),
      statusRow("pi", false, "low"),
      statusRow("mine", false, null),
    ];

    function renderWelcome(showInstallStatus: boolean | undefined): () => void {
      const root = document.createElement("div");
      document.body.append(root);
      return render(
        () =>
          CodingAgentQuickConfiguration({
            title: "Welcome",
            message: "Pick one.",
            onClose: vi.fn(),
            showInstallStatus,
          }),
        root,
      );
    }

    function useWelcomeCatalog(rows: CodingAgentWelcomeStatus[] = welcomeRows()): void {
      vi.mocked(CodingAgentsAPI.getCatalogReport).mockResolvedValue(
        report({ catalog: welcomeCatalog() }),
      );
      vi.mocked(CodingAgentsAPI.welcomeStatus).mockResolvedValue(rows);
    }

    const chipText = (key: string, chip: "status" | "tested") =>
      byTestId(`onboarding.agentPreset.${key}.${chip}`)?.textContent ?? null;
    // The chip testids share the `onboarding.agentPreset.` prefix, so select
    // the cards by role, not by the testid prefix `presetCards()` uses.
    const cardKeys = () =>
      Array.from(document.querySelectorAll('[data-ac-role="agent-preset"]')).map((el) =>
        el.getAttribute("data-ac-agent-key"),
      );
    const cardLabel = (key: string) =>
      byTestId(`onboarding.agentPreset.${key}`)?.getAttribute("aria-label");

    it("welcome_2736_renders_status_and_tested_chips_when_the_flag_is_on", async () => {
      useWelcomeCatalog();
      const dispose = renderWelcome(true);
      await settle();

      expect(chipText("claude", "status")).toBe("Installed");
      expect(chipText("codex", "status")).toBe("Not installed");
      expect(chipText("codex", "tested")).toBe("AC Support: Stable");
      expect(chipText("claude", "tested")).toBe("AC Support: Beta");
      expect(chipText("pi", "tested")).toBe("AC Support: Experimental");
      expect(byTestId("onboarding.agentPreset.claude.status")?.getAttribute("data-ac-state")).toBe(
        "installed",
      );
      expect(byTestId("onboarding.agentPreset.codex.status")?.getAttribute("data-ac-state")).toBe(
        "missing",
      );
      expect(byTestId("onboarding.agentPreset.pi.tested")?.getAttribute("data-ac-state")).toBe(
        "low",
      );

      dispose();
    });

    it("welcome_2736_renders_no_chip_when_the_flag_is_off", async () => {
      useWelcomeCatalog();
      const dispose = renderWelcome(undefined);
      await settle();

      expect(cardKeys()).toHaveLength(5);
      for (const key of ["codex", "claude", "pi", "mine", "custom"]) {
        expect(byTestId(`onboarding.agentPreset.${key}.status`)).toBeNull();
        expect(byTestId(`onboarding.agentPreset.${key}.tested`)).toBeNull();
      }
      expect(document.querySelector(".onboarding-card-chips")).toBeNull();
      // Flag off: catalog order and no status fetch.
      expect(cardKeys()).toEqual(["codex", "claude", "pi", "mine", "custom"]);
      expect(CodingAgentsAPI.welcomeStatus).not.toHaveBeenCalled();

      dispose();
    });

    it("welcome_2736_custom_agent_shows_not_needed_and_no_tested_chip", async () => {
      useWelcomeCatalog();
      const dispose = renderWelcome(true);
      await settle();

      expect(chipText("custom", "status")).toBe("Not needed");
      expect(byTestId("onboarding.agentPreset.custom.status")?.getAttribute("data-ac-state")).toBe(
        "not-needed",
      );
      expect(byTestId("onboarding.agentPreset.custom.tested")).toBeNull();

      dispose();
    });

    it("welcome_2736_a_user_authored_key_gets_no_tested_chip", async () => {
      useWelcomeCatalog();
      const dispose = renderWelcome(true);
      await settle();

      expect(chipText("mine", "status")).toBe("Not installed");
      expect(byTestId("onboarding.agentPreset.mine.tested")).toBeNull();

      dispose();
    });

    it("welcome_2736_status_chip_precedes_the_tested_chip_in_source_order", async () => {
      useWelcomeCatalog();
      const dispose = renderWelcome(true);
      await settle();

      const status = byTestId("onboarding.agentPreset.codex.status")!;
      const tested = byTestId("onboarding.agentPreset.codex.tested")!;
      const row = status.parentElement!;
      expect(tested.parentElement).toBe(row);
      expect(row.classList.contains("onboarding-card-chips")).toBe(true);
      const children = Array.from(row.children);
      expect(children.indexOf(status)).toBe(0);
      expect(children.indexOf(tested)).toBe(1);
      expect(
        status.compareDocumentPosition(tested) & Node.DOCUMENT_POSITION_FOLLOWING,
      ).toBeTruthy();

      dispose();
    });

    it("welcome_2736_card_order_is_installed_then_level_then_catalog_with_custom_last", async () => {
      useWelcomeCatalog([
        statusRow("codex", false, "high"),
        statusRow("claude", true, "medium"),
        statusRow("pi", true, "low"),
        statusRow("mine", false, null),
      ]);
      const dispose = renderWelcome(true);
      await settle();

      expect(cardKeys()).toEqual(["claude", "pi", "codex", "mine", "custom"]);

      dispose();
    });

    it("welcome_2736_an_ipc_failure_leaves_catalog_order_and_no_tested_chip", async () => {
      const consoleError = vi.spyOn(console, "error").mockImplementation(() => {});
      useWelcomeCatalog();
      vi.mocked(CodingAgentsAPI.welcomeStatus).mockRejectedValue("status failure");
      const dispose = renderWelcome(true);
      await settle();

      expect(cardKeys()).toEqual(["codex", "claude", "pi", "mine", "custom"]);
      expect(document.querySelector(".onboarding-chip-tested")).toBeNull();
      expect(chipText("claude", "status")).toBe("Not installed");
      expect(consoleError).toHaveBeenCalled();
      expect(byTestId("onboarding.catalog.error")).toBeNull();

      await selectCodexAndConfirm();
      expect(SettingsAPI.update).toHaveBeenCalledTimes(1);
      expect(modalState()).toBe("done");

      consoleError.mockRestore();
      dispose();
    });

    it("welcome_2736_a_generation_change_refetches_the_status", async () => {
      useWelcomeCatalog([statusRow("codex", false, "high")]);
      const dispose = renderWelcome(true);
      await settle();

      expect(CodingAgentsAPI.welcomeStatus).toHaveBeenCalledTimes(1);
      expect(chipText("codex", "status")).toBe("Not installed");

      // A NEW array for the second call: republishing the same reference would
      // be a no-op signal write and make this assertion vacuous.
      vi.mocked(CodingAgentsAPI.welcomeStatus).mockResolvedValue([
        statusRow("codex", true, "high"),
      ]);
      await codingAgentsStore.refresh();
      await settle();

      expect(CodingAgentsAPI.welcomeStatus).toHaveBeenCalledTimes(2);
      expect(chipText("codex", "status")).toBe("Installed");
      expect(cardKeys()[0]).toBe("codex");

      dispose();
    });

    it("welcome_2736_a_stale_generation_response_is_discarded", async () => {
      let resolveFirst!: (rows: CodingAgentWelcomeStatus[]) => void;
      useWelcomeCatalog();
      vi.mocked(CodingAgentsAPI.welcomeStatus).mockReturnValueOnce(
        new Promise<CodingAgentWelcomeStatus[]>((resolve) => {
          resolveFirst = resolve;
        }),
      );
      vi.mocked(CodingAgentsAPI.welcomeStatus).mockResolvedValue([
        statusRow("codex", false, "low"),
      ]);
      const dispose = renderWelcome(true);
      await settle();
      await codingAgentsStore.refresh();
      await settle();

      resolveFirst([statusRow("codex", true, "high")]);
      await settle();

      expect(CodingAgentsAPI.welcomeStatus).toHaveBeenCalledTimes(2);
      expect(chipText("codex", "status")).toBe("Not installed");
      expect(chipText("codex", "tested")).toBe("AC Support: Experimental");

      dispose();
    });

    it("welcome_2736_a_stale_generation_rejection_is_discarded_without_logging", async () => {
      const consoleError = vi.spyOn(console, "error").mockImplementation(() => {});
      let rejectFirst!: (reason: unknown) => void;
      useWelcomeCatalog();
      vi.mocked(CodingAgentsAPI.welcomeStatus).mockReturnValueOnce(
        new Promise<CodingAgentWelcomeStatus[]>((_resolve, reject) => {
          rejectFirst = reject;
        }),
      );
      vi.mocked(CodingAgentsAPI.welcomeStatus).mockResolvedValue([
        statusRow("codex", true, "high"),
      ]);
      const dispose = renderWelcome(true);
      await settle();
      await codingAgentsStore.refresh();
      await settle();
      expect(chipText("codex", "status")).toBe("Installed");

      rejectFirst("stale failure");
      await settle();

      expect(CodingAgentsAPI.welcomeStatus).toHaveBeenCalledTimes(2);
      expect(chipText("codex", "status")).toBe("Installed");
      expect(chipText("codex", "tested")).toBe("AC Support: Stable");
      expect(consoleError).not.toHaveBeenCalled();

      consoleError.mockRestore();
      dispose();
    });

    it("welcome_2736_chips_add_no_focusable_element", async () => {
      const focusableCount = () =>
        document
          .querySelector('[data-ac-testid="onboarding.modal"]')!
          .querySelectorAll(
            'button:not(:disabled), input:not(:disabled), [tabindex]:not([tabindex="-1"])',
          ).length;

      useWelcomeCatalog();
      const disposeOff = renderWelcome(undefined);
      await settle();
      const off = focusableCount();
      disposeOff();
      document.body.innerHTML = "";

      const disposeOn = renderWelcome(true);
      await settle();
      expect(document.querySelectorAll(".onboarding-chip").length).toBeGreaterThan(0);
      expect(focusableCount()).toBe(off);

      disposeOn();
    });

    it("welcome_2736_card_accessible_name_includes_the_status_and_tested_chips", async () => {
      useWelcomeCatalog([
        statusRow("codex", true, "high"),
        statusRow("claude", true, "medium"),
        statusRow("pi", false, "low"),
        statusRow("mine", false, null),
      ]);
      const dispose = renderWelcome(true);
      await settle();

      expect(cardLabel("codex")).toBe("Select Codex, Installed, AC Support: Stable");
      expect(cardLabel("claude")).toBe("Select Claude Code, Installed, AC Support: Beta");
      expect(cardLabel("mine")).toBe("Select My Agent, Not installed");
      expect(cardLabel("custom")).toBe("Select Custom Agent, Not needed");
      // The name and the chip text must not drift apart.
      for (const key of ["claude", "mine", "custom", "codex", "pi"]) {
        const card = byTestId(`onboarding.agentPreset.${key}`)!;
        const name = card.querySelector(".onboarding-card-name")!.textContent;
        const tested = chipText(key, "tested");
        const expected = `Select ${name}, ${chipText(key, "status")}${tested ? `, ${tested}` : ""}`;
        expect(cardLabel(key)).toBe(expected);
      }

      dispose();
    });

    it("welcome_2736_card_accessible_name_is_unchanged_when_the_flag_is_off", async () => {
      useWelcomeCatalog();
      const dispose = renderWelcome(false);
      await settle();

      expect(cardLabel("claude")).toBe("Select Claude Code");
      expect(cardLabel("mine")).toBe("Select My Agent");
      expect(cardLabel("custom")).toBe("Select Custom Agent");

      dispose();
    });

    // Rules selected by their EXACT selector prelude, comments blanked.
    const sheetRules = () => {
      // Real file: URL base (see sidebar-compact.test.ts); sheets in load order.
      const read = (f: string) => readFileSync(new URL(f, import.meta.url), "utf8");
      const css = read("../styles/sidebar.css") + read("../styles/onboarding-modal.css");
      return scanRules(css.replace(/\/\*[\s\S]*?\*\//g, (m) => m.replace(/[^\r\n]/g, " ")));
    };
    const rulesFor = (prelude: string) =>
      sheetRules().filter((r) => r.selectors.length === 1 && r.selectors[0] === prelude);
    const onlyRule = (prelude: string): string => {
      const hits = rulesFor(prelude);
      expect(hits).toHaveLength(1);
      return hits[0].body;
    };
    const hasDecl = (body: string, prop: string): boolean => {
      try {
        declValue(body, prop);
        return true;
      } catch {
        return false;
      }
    };

    it("layout_2784_the_drawn_rectangle_is_the_wrapper_not_the_button", () => {
      const row = onlyRule(".onboarding-card-row");
      expect(hasDecl(row, "border")).toBe(true);
      expect(hasDecl(row, "border-radius")).toBe(true);
      const button = onlyRule(".onboarding-card");
      expect(declValue(button, "border")).toBe("0");
      expect(hasDecl(button, "border-radius")).toBe(false);
      const install = onlyRule(".onboarding-card-install");
      expect(hasDecl(install, "border-top")).toBe(true);
      expect(hasDecl(install, "padding")).toBe(true);
      expect(rulesFor(".onboarding-card-row:has(> .onboarding-card.selected)")).toHaveLength(1);
      expect(rulesFor(".onboarding-card:hover")).toHaveLength(0);
      expect(rulesFor("html.light-theme .onboarding-card:hover")).toHaveLength(0);
      expect(rulesFor(".onboarding-card-row:hover")).toHaveLength(1);
    });

    it("vendor_2784_the_welcome_card_shows_by_vendor_instead_of_the_description", async () => {
      const withDescription = (key: string, label: string, description: string) => ({
        ...catalogDef(key, label, key),
        description,
      });
      vi.mocked(CodingAgentsAPI.getCatalogReport).mockResolvedValue(
        report({
          catalog: [
            withDescription("claude", "Claude Code", "Coding Agent by Anthropic"),
            withDescription("opencode", "OpenCode", "Open-source terminal coding agent by Anomaly"),
            withDescription("grok", "Grok", "Coding agent Grok Build"),
            withDescription("myagent", "My Agent", "A description with no vendor"),
          ],
        }),
      );
      vi.mocked(CodingAgentsAPI.welcomeStatus).mockResolvedValue([
        statusRow("claude", false, "high"),
        statusRow("opencode", false, "low"),
        statusRow("grok", false, "low"),
        statusRow("myagent", false, "low"),
      ]);
      let dispose = renderWelcome(true);
      await settle();

      expect(byTestId("onboarding.agentVendor.claude")?.textContent).toBe("by Anthropic");
      expect(byTestId("onboarding.agentVendor.opencode")?.textContent).toBe("by Anomaly");
      expect(byTestId("onboarding.agentVendor.grok")?.textContent).toBe("by SpaceXAI");
      expect(byTestId("onboarding.agentVendor.myagent")?.textContent).toBe(
        "A description with no vendor",
      );
      expect(document.querySelector(".onboarding-card-desc")).toBeNull();
      dispose();
      document.body.innerHTML = "";

      dispose = renderWelcome(false);
      await settle();
      const desc = byTestId("onboarding.agentPreset.claude")!.querySelector(
        ".onboarding-card-desc",
      );
      expect(desc?.textContent).toBe("Coding Agent by Anthropic");
      expect(document.querySelector('[data-ac-testid^="onboarding.agentVendor."]')).toBeNull();

      dispose();
    });

    it("vendor_2784_r3_grok_reads_by_spacexai_from_the_seeded_description", async () => {
      const withDescription = (key: string, label: string, description: string) => ({
        ...catalogDef(key, label, key),
        description,
      });
      vi.mocked(CodingAgentsAPI.getCatalogReport).mockResolvedValue(
        report({ catalog: [withDescription("grok", "Grok", "Coding agent Grok Build")] }),
      );
      vi.mocked(CodingAgentsAPI.welcomeStatus).mockResolvedValue([statusRow("grok", false, "low")]);
      const dispose = renderWelcome(true);
      await settle();

      expect(byTestId("onboarding.agentVendor.grok")?.textContent).toBe("by SpaceXAI");

      dispose();
    });

    it("chips_2784_the_chip_column_is_a_direct_child_of_the_card_button", async () => {
      useWelcomeCatalog();
      const dispose = renderWelcome(true);
      await settle();

      const button = byTestId("onboarding.agentPreset.codex")!;
      const chips = button.querySelector(".onboarding-card-chips")!;
      expect(chips.parentElement).toBe(button);
      expect(chips.previousElementSibling?.classList.contains("onboarding-card-info")).toBe(true);
      const status = byTestId("onboarding.agentPreset.codex.status")!;
      const tested = byTestId("onboarding.agentPreset.codex.tested")!;
      expect(
        status.compareDocumentPosition(tested) & Node.DOCUMENT_POSITION_FOLLOWING,
      ).toBeTruthy();

      dispose();
    });

    it("tooltip_2784_the_tested_chip_carries_the_per_level_text_verbatim", async () => {
      useWelcomeCatalog([
        statusRow("codex", false, "high"),
        statusRow("claude", false, "medium"),
        statusRow("pi", false, "low"),
        statusRow("mine", false, null),
      ]);
      const dispose = renderWelcome(true);
      await settle();

      const title = (key: string) =>
        byTestId(`onboarding.agentPreset.${key}.tested`)?.getAttribute("title");
      expect(title("pi")).toBe(
        "Support for this Coding Agent in AgentsCommander is still experimental. If something does not work well here (blocking menus, etc.), please report it to the AgentsCommander project. Thank you!",
      );
      expect(title("claude")).toBe(
        "Support for this Coding Agent in AgentsCommander is in beta. Most things should work; please report any issue you find to the AgentsCommander project. Thank you!",
      );
      expect(title("codex")).toBe(
        "This Coding Agent is well supported in AgentsCommander. If you still run into an issue, please report it to the AgentsCommander project. Thank you!",
      );

      dispose();
    });

    it("status_2784_not_installed_is_the_highlighted_chip_and_installed_is_muted", async () => {
      useWelcomeCatalog();
      const dispose = renderWelcome(true);
      await settle();

      const state = (key: string) =>
        byTestId(`onboarding.agentPreset.${key}.status`)?.getAttribute("data-ac-state");
      expect(state("codex")).toBe("missing");
      expect(state("claude")).toBe("installed");
      const missing = onlyRule('.onboarding-chip-status[data-ac-state="missing"]');
      expect(hasDecl(missing, "border-color")).toBe(true);
      expect(rulesFor('.onboarding-chip-status[data-ac-state="installed"]')).toHaveLength(0);

      dispose();
    });

    it("support_2784_r10_the_chip_reads_ac_support_and_the_level_name", async () => {
      useWelcomeCatalog();
      const dispose = renderWelcome(true);
      await settle();

      expect(chipText("pi", "tested")).toBe("AC Support: Experimental");
      expect(chipText("claude", "tested")).toBe("AC Support: Beta");
      expect(chipText("codex", "tested")).toBe("AC Support: Stable");
      const state = (key: string) =>
        byTestId(`onboarding.agentPreset.${key}.tested`)?.getAttribute("data-ac-state");
      expect(state("pi")).toBe("low");
      expect(state("claude")).toBe("medium");
      expect(state("codex")).toBe("high");

      dispose();
    });

    it("support_2784_r10_the_accessible_name_carries_the_same_words_as_the_chip", async () => {
      useWelcomeCatalog([
        statusRow("codex", true, "high"),
        statusRow("claude", true, "medium"),
        statusRow("pi", false, "low"),
        statusRow("mine", false, null),
      ]);
      const dispose = renderWelcome(true);
      await settle();

      for (const key of ["codex", "claude", "pi"]) {
        expect(cardLabel(key)).toContain(chipText(key, "tested"));
      }
      expect(cardLabel("codex")).toBe("Select Codex, Installed, AC Support: Stable");

      dispose();
    });

    it("support_2784_r10_each_level_gets_a_muted_hex_and_a_light_twin", () => {
      const expected: Record<string, [string, string]> = {
        low: ["#b5646f", "#a35560"],
        medium: ["#8f7a50", "#7d6944"],
        high: ["#528a68", "#4a7660"],
      };
      for (const [l, [dark, light]] of Object.entries(expected)) {
        const darkColor = declValue(
          onlyRule(`.onboarding-chip-tested[data-ac-state="${l}"]`),
          "color",
        );
        const lightColor = declValue(
          onlyRule(`html.light-theme .onboarding-chip-tested[data-ac-state="${l}"]`),
          "color",
        );
        expect(darkColor).toBe(dark);
        expect(lightColor).toBe(light);
        for (const value of [darkColor, lightColor]) {
          expect(value).not.toContain("var(");
          expect(value).not.toContain("color-mix(");
        }
      }
      const levelRules = sheetRules().filter((r) =>
        r.selectors.some((s) => s.includes(".onboarding-chip-tested[")),
      );
      expect(levelRules).toHaveLength(6);
      for (const r of levelRules) expect(hasDecl(r.body, "border-color")).toBe(false);
    });

    it("order_2784_opencode_is_the_first_low_card_in_the_modal", async () => {
      vi.mocked(CodingAgentsAPI.getCatalogReport).mockResolvedValue(
        report({
          catalog: [
            catalogDef("hermes", "Hermes", "hermes"),
            catalogDef("cursor", "Cursor", "cursor"),
            catalogDef("opencode", "OpenCode", "opencode"),
            catalogDef("grok", "Grok", "grok"),
            catalogDef("claude", "Claude Code", "claude"),
          ],
        }),
      );
      vi.mocked(CodingAgentsAPI.welcomeStatus).mockResolvedValue([
        statusRow("hermes", false, "low"),
        statusRow("cursor", false, "low"),
        statusRow("opencode", false, "low"),
        statusRow("grok", false, "low"),
        statusRow("claude", false, "high"),
      ]);
      const dispose = renderWelcome(true);
      await settle();

      expect(cardKeys()).toEqual(["claude", "opencode", "hermes", "cursor", "grok", "custom"]);

      dispose();
    });
  });
});
