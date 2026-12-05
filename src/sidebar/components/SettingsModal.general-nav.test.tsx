// @vitest-environment jsdom
import { readFileSync } from "node:fs";
import { beforeEach, describe, expect, it, vi } from "vitest";
import SettingsModal from "./SettingsModal";
import { FakeTransport } from "../../shared/testing/fake-transport";
import {
  installBrowserDomStubs,
  renderWithFakeTransport,
  resetUiStoresForTests,
  settingsSnapshot,
  waitFor,
} from "../../shared/testing/ui-harness";
import type { AppSettings } from "../../shared/types";
import {
  GENERAL_CATEGORIES,
  GENERAL_SETTINGS_INDEX,
  searchGeneralSettings,
} from "./settings/generalSettingsIndex";
import { declValue, declarations, scanRules } from "../styles/css-test-helpers";

// #2704 - Settings > General is split into categories with a cross-category search.

// Vite rewrites the literal `new URL(..., import.meta.url)` form into a served
// asset; a binding keeps the file: URL that node:fs accepts.
const moduleUrl = import.meta.url;
const tid = (id: string) => `[data-ac-testid="${id}"]`;
const LAYOUT = tid("settings.general.layout");
const SEARCH = tid("settings.general.search");
const SAVE = tid("settings.save");
const pane = (id: string) => tid(`settings.general.pane.${id}`);
const cat = (id: string) => tid(`settings.general.category.${id}`);

// Every always-rendered General testid on main (2bd7242c) before this change.
const PRE_EXISTING_TESTIDS = `
  settings.apiClientMint.expiry
  settings.apiClientMint.label
  settings.apiClientMint.root
  settings.apiClientMint.submit
  settings.apiClientMint.surface
  settings.apiClientMint.scope.send
  settings.apiClientMint.scope.list-peers-lean
  settings.apiClientMint.scope.session-transport
  settings.general.activityLogEnabled
  settings.general.activityLogEnabled.hint
  settings.general.apiServerBind
  settings.general.apiServerEnabled
  settings.general.apiServerPort
  settings.general.apiServerStatus
  settings.general.autoSelfClearEnabled
  settings.general.containerCredentialsFromHost
  settings.general.containerCredentialsFromHost.hint
  settings.general.coordinatorAutoCloseEnabled
  settings.general.coordinatorAutoCloseMinutes
  settings.general.coordinatorAutoCloseSkipTelegramAssigned
  settings.general.coordinatorCascadeCloseEnabled
  settings.general.coordinatorIdleBadgeRedMinutes
  settings.general.coordinatorIdleBadgeYellowMinutes
  settings.general.defaultShell
  settings.general.logLevel
  settings.general.npmUpdateNotificationsEnabled
  settings.general.remoteBlockingMenusEnabled
  settings.general.restartResumeAgentPrompt
  settings.general.restartResumeOrchestratorPrompt
  settings.general.restartResumeWakeWorkingAgents
  settings.general.restoreCoordinatorWakeState
  settings.general.roomNumberMask
  settings.general.roomNumberMask.example
  settings.general.screenshotCaptureHotkey
  settings.general.screenshotCopyPath
  settings.general.screenshotHyprlandBind
  settings.general.selectedRowRailColor
  settings.general.selectedRowRailColor.note
  settings.general.selectedRowRailWidth
  settings.general.sidebarCompactHotkey
  settings.general.terminalSnapshotsEnabled
  settings.general.terminalSnapshotsEnabled.warning
  settings.general.typingHoldSeconds
`
  .trim()
  .split(/\s+/);

describe("SettingsModal General categories + search", () => {
  // The returned function is Vitest's per-test teardown (runs where afterEach did).
  beforeEach(() => {
    const cleanupDom = installBrowserDomStubs();
    resetUiStoresForTests();
    return () => {
      cleanupDom();
      resetUiStoresForTests();
      document.body.replaceChildren();
    };
  });

  async function renderModal(overrides: Partial<AppSettings> = {}) {
    const fake = new FakeTransport();
    const snapshot = settingsSnapshot(overrides);
    if ("containerOptionsEnabled" in overrides && overrides.containerOptionsEnabled === undefined) {
      delete snapshot.containerOptionsEnabled;
    }
    snapshot.settingsFilePath = "C:/instance/settings.30.instance.no-git.json";
    fake.resolve("get_settings", snapshot);
    fake.resolve("get_web_server_status", false);
    fake.resolve("get_coding_agent_catalog", []);
    fake.resolve("list_reseedable_agent_commands", []);
    fake.resolve("save_settings_draft", undefined);
    const onClose = vi.fn();
    const rendered = renderWithFakeTransport(
      () => <SettingsModal section="general" onClose={onClose} />,
      fake,
    );
    await waitFor(() => expect(rendered.root.querySelector(LAYOUT)).toBeTruthy());
    await waitFor(() => expect(rendered.root.textContent).toContain(snapshot.settingsFilePath));
    const $ = <T extends Element = HTMLElement>(sel: string) =>
      rendered.root.querySelector<T>(sel)!;
    return { fake, rendered, onClose, $ };
  }

  function type(input: HTMLInputElement | HTMLSelectElement, value: string, event = "input") {
    input.value = value;
    input.dispatchEvent(new Event(event, { bubbles: true }));
  }

  function key(el: Element, k: string) {
    el.dispatchEvent(new KeyboardEvent("keydown", { key: k, bubbles: true, cancelable: true }));
  }


  it.each([false, true])(
    "room preference is enabled independently of sounds=%s, indexed and described",
    async (sounds) => {
    const { rendered, $ } = await renderModal({
      roomIdleConfirmationSeconds: undefined,
      soundsEnabled: sounds,
      teamIdleBeepEnabled: sounds
    });
    try {
      $<HTMLButtonElement>(cat("agents")).click();
      const input = $<HTMLInputElement>(tid("settings.general.roomIdleConfirmationSeconds"));
      expect(input.value).toBe("15");
      expect(input.disabled).toBe(false);
      expect([input.type, input.min, input.max, input.step]).toEqual(["number", "1", "3600", "1"]);
      expect(input.closest("label")?.textContent).toContain("Idle confirmation delay (seconds)");
      const section = input.closest(".settings-section")!;
      expect(section.textContent).toContain("pending delays keep their captured value");
      expect(section.textContent).toContain("Non-stop tolerance is separate");
      expect(section.textContent).toContain("personal overrides take precedence");
      type($<HTMLInputElement>(SEARCH), "room activity");
      $<HTMLButtonElement>(tid("settings.general.result.roomIdleConfirmationSeconds")).click();
      await waitFor(() => expect(document.activeElement).toBe(input));
      expect($(pane("agents")).hidden).toBe(false);
    } finally { rendered.cleanup(); }
  });

  it(
    "shows the resolved file path and cancels without saving, then reseeds on reopen",
    async () => {
    const m = await renderModal({ roomIdleConfirmationSeconds: 60 });
    try {
      const input = m.$<HTMLInputElement>(tid("settings.general.roomIdleConfirmationSeconds"));
      expect(input.value).toBe("60");
      expect(input.closest(".settings-section")?.textContent).toContain(
        "C:/instance/settings.30.instance.no-git.json"
      );
      type(input, "");
      m.$<HTMLButtonElement>(tid("settings.cancel")).click();
      expect(m.onClose).toHaveBeenCalledTimes(1);
      expect(m.fake.lastCall("save_settings_draft")).toBeUndefined();
    } finally { m.rendered.cleanup(); }
    const reopened = await renderModal({ roomIdleConfirmationSeconds: 60 });
    try {
      expect(reopened.$<HTMLInputElement>(
        tid("settings.general.roomIdleConfirmationSeconds")
      ).value)
        .toBe("60");
    }
    finally { reopened.rendered.cleanup(); }
  });

  it("keeps room draft and error after a failed Save", async () => {
    const m = await renderModal({ roomIdleConfirmationSeconds: 60 });
    try {
      m.fake.reject("save_settings_draft", "room preference write failed");
      const input = m.$<HTMLInputElement>(tid("settings.general.roomIdleConfirmationSeconds"));
      type(input, "30"); m.$<HTMLButtonElement>(SAVE).click();
      await waitFor(() =>
        expect(m.rendered.root.querySelector(".modal-save-error")?.textContent)
          .toContain("room preference write failed"));
      expect(input.value).toBe("30"); expect(m.onClose).not.toHaveBeenCalled();
    } finally { m.rendered.cleanup(); }
  });

  it(
    "reseeds an untouched room preference from fresh authority after a later Save conflict",
    async () => {
    const m = await renderModal({ roomIdleConfirmationSeconds: 60 });
    try {
      m.fake.resolve("get_settings", settingsSnapshot({ roomIdleConfirmationSeconds: 240 }));
      m.fake.reject("set_terminal_snapshots_enabled", "snapshot write failed");
      m.$<HTMLInputElement>(tid("settings.general.terminalSnapshotsEnabled")).click();
      m.$<HTMLButtonElement>(SAVE).click();
      await waitFor(() =>
        expect(m.rendered.root.querySelector(".modal-save-error")?.textContent)
          .toContain("snapshot write failed"));
      expect((m.fake.lastCall("save_settings_draft")!.args as { draft: AppSettings })
        .draft.roomIdleConfirmationSeconds).toBe(240);
      expect(m.$<HTMLInputElement>(tid("settings.general.roomIdleConfirmationSeconds")).value)
        .toBe("240");
      expect(m.onClose).not.toHaveBeenCalled();
    } finally { m.rendered.cleanup(); }
  });

  it.each([1, 3600])("saves room delay %s through the actual handler", async (seconds) => {
    const { fake, rendered, onClose, $ } = await renderModal();
    try {
      type(
        $<HTMLInputElement>(tid("settings.general.roomIdleConfirmationSeconds")),
        String(seconds)
      );
      $<HTMLButtonElement>(SAVE).click();
      await waitFor(() => expect(onClose).toHaveBeenCalled());
      const draft = (fake.lastCall("save_settings_draft")!.args as { draft: AppSettings }).draft;
      expect(draft.roomIdleConfirmationSeconds).toBe(seconds);
    } finally { rendered.cleanup(); }
    const reopened = await renderModal({ roomIdleConfirmationSeconds: seconds });
    try {
      expect(reopened.$<HTMLInputElement>(
        tid("settings.general.roomIdleConfirmationSeconds")
      ).value)
        .toBe(String(seconds));
    }
    finally { reopened.rendered.cleanup(); }
  });

  it.each(["", "0", "-1", "12.5", "3601", "Infinity", "text"])(
    "blocks invalid room delay %j and accepts correction",
    async (raw) => {
    const { fake, rendered, $ } = await renderModal();
    try {
      const input = $<HTMLInputElement>(tid("settings.general.roomIdleConfirmationSeconds"));
      type(input, raw);
      expect(input.value).toBe(["Infinity", "text"].includes(raw) ? "" : raw);
      expect($(cat("agents")).getAttribute("data-ac-state")).toBe("invalid");
      expect($(tid("settings.general.roomIdleConfirmationSeconds.error"))).toBeTruthy();
      expect($<HTMLButtonElement>(SAVE).disabled).toBe(true);
      $<HTMLButtonElement>(SAVE).click();
      expect(fake.lastCall("save_settings_draft")).toBeUndefined();
      type(input, "30");
      expect($<HTMLButtonElement>(SAVE).disabled).toBe(false);
      $<HTMLButtonElement>(SAVE).click();
      await waitFor(() => expect(fake.lastCall("save_settings_draft")).toBeTruthy());
      expect((fake.lastCall("save_settings_draft")!.args as { draft: AppSettings })
        .draft.roomIdleConfirmationSeconds).toBe(30);
    } finally { rendered.cleanup(); }
  });

  it.each([undefined, false, true])(
    "filters container controls and search with flag %s",
    async (flag) => {
    const { rendered, $ } = await renderModal({ containerOptionsEnabled: flag });
    try {
      expect(!!rendered.root.querySelector(tid("settings.general.containerCredentialsFromHost")))
        .toBe(flag === true);
      expect(rendered.root.textContent?.includes("Container Coding Agents")).toBe(flag === true);
      expect(rendered.root.querySelector('[data-ac-setting="containerOptionsEnabled"]')).toBeNull();
      for (const query of ["container", "docker", "credentials"]) {
        type($<HTMLInputElement>(SEARCH), query);
        const expected = searchGeneralSettings(query)
          .filter(e => flag === true || e.key !== "containerCredentialsFromHost");
        expect(rendered.root.querySelectorAll(".settings-general-result"))
          .toHaveLength(expected.length);
        const counts = Array.from(rendered.root.querySelectorAll(".settings-general-cat-count"))
          .reduce((sum, el) => sum + Number(el.textContent), 0);
        expect(counts).toBe(expected.length);
        expect(!!rendered.root.querySelector(
          tid("settings.general.result.containerCredentialsFromHost")
        ))
          .toBe(flag === true);
      }
      if (flag === true) {
        $<HTMLButtonElement>(tid("settings.general.result.containerCredentialsFromHost")).click();
        await waitFor(() =>
          expect(document.activeElement).toBe(
            $(tid("settings.general.containerCredentialsFromHost"))
          ));
      } else {
        key($(SEARCH), "Enter");
        expect(document.activeElement?.getAttribute("data-ac-testid"))
          .not.toBe("settings.general.containerCredentialsFromHost");
      }
    } finally { rendered.cleanup(); }
  });

  it("opens on Appearance with the other panes hidden", async () => {
    const { rendered, $ } = await renderModal();
    try {
      expect($(pane("appearance")).hidden).toBe(false);
      for (const c of GENERAL_CATEGORIES.slice(1)) expect($(pane(c.id)).hidden).toBe(true);
      expect($(cat("appearance")).getAttribute("aria-current")).toBe("page");
      expect(
        Array.from(rendered.root.querySelectorAll(".settings-general-cat")).map((b) =>
          b.querySelector(".settings-general-cat-label")!.textContent,
        ),
      ).toEqual(["Appearance", "Terminal", "Agents", "Network & remote access", "System"]);
    } finally {
      rendered.cleanup();
    }
  });

  it("switches category and keeps edits made in another pane", async () => {
    const { rendered, $ } = await renderModal();
    try {
      const mask = $<HTMLInputElement>(tid("settings.general.roomNumberMask"));
      type(mask, "R-##");
      $<HTMLButtonElement>(cat("system")).click();
      expect($(pane("system")).hidden).toBe(false);
      expect($(pane("appearance")).hidden).toBe(true);
      expect($(cat("system")).getAttribute("aria-current")).toBe("page");
      $<HTMLButtonElement>(cat("appearance")).click();
      expect($<HTMLInputElement>(tid("settings.general.roomNumberMask")).value).toBe("R-##");
    } finally {
      rendered.cleanup();
    }
  });

  it("indexes every rendered General control exactly once", async () => {
    const { rendered, $ } = await renderModal({
      containerOptionsEnabled: true,
      apiServerEnabled: true,
      webServerEnabled: true
    });
    try {
      await waitFor(() => expect($(tid("settings.general.apiServerEnabled"))).toBeTruthy());
      const indexKeys = GENERAL_SETTINGS_INDEX.map((e) => e.key);
      // #4049 the color window left General for the Context Heat Map section.
      expect(indexKeys).not.toContain("contextHistoryColorDays");
      expect($(tid("settings.contextHistory.colorDays"))).toBeNull();
      // JSDOM runs as the browser, which never lists the desktop-only section.
      expect($(tid("settings.tab.context-history"))).toBeNull();
      const domKeys = Array.from(rendered.root.querySelectorAll("[data-ac-setting]")).map(
        (el) => el.getAttribute("data-ac-setting")!,
      );
      expect(new Set(domKeys).size).toBe(domKeys.length);
      expect([...domKeys].sort()).toEqual([...indexKeys].sort());

      // 3b - every form control sits under an indexed wrapper.
      const layout = $(LAYOUT);
      for (const control of Array.from(layout.querySelectorAll("input, select, textarea"))) {
        if (control.matches(SEARCH)) continue;
        const wrapper = control.closest("[data-ac-setting]");
        expect(wrapper, control.outerHTML).toBeTruthy();
        expect(indexKeys).toContain(wrapper!.getAttribute("data-ac-setting"));
      }
    } finally {
      rendered.cleanup();
    }
  });

  it("puts the rail fields in Appearance and opens them from search", async () => {
    const { rendered, $ } = await renderModal();
    try {
      for (const k of ["selectedRowRailWidth", "selectedRowRailColor"]) {
        expect($(pane("appearance")).querySelector(`[data-ac-setting="${k}"]`)).toBeTruthy();
      }
      // #2751 - the colour field explains the theme-aware default; the width field has no note.
      expect($(tid("settings.general.selectedRowRailColor.note")).textContent).toBe(
        "Default: the bar follows the theme, white in dark mode and #1A1A2E (near-black) in light mode. Any colour you enter here is used in both themes.",
      );
      expect(rendered.root.querySelector(tid("settings.general.selectedRowRailWidth.note")))
        .toBeNull();
      expect(searchGeneralSettings("bar color").map((e) => e.key))
        .toContain("selectedRowRailColor");
      type($<HTMLInputElement>(SEARCH), "bar color");
      $<HTMLButtonElement>(tid("settings.general.result.selectedRowRailColor")).click();
      await waitFor(() =>
        expect(document.activeElement).toBe($(tid("settings.general.selectedRowRailColor"))),
      );
    } finally {
      rendered.cleanup();
    }
  });

  it("indexes the scope checkboxes as one Scopes entry", async () => {
    const { rendered, $ } = await renderModal({ apiServerEnabled: true });
    try {
      const scopeEntries = GENERAL_SETTINGS_INDEX.filter(
        (e) => e.key.startsWith("apiClientMint") && /scope/i.test(e.key));
      expect(scopeEntries.map((e) => e.key)).toEqual(["apiClientMintScopes"]);
      expect(searchGeneralSettings("session-transport").map((e) => e.key))
        .toEqual(["apiClientMintScopes"]);
      const wrappers = rendered.root.querySelectorAll('[data-ac-setting="apiClientMintScopes"]');
      expect(wrappers).toHaveLength(1);
      expect(wrappers[0].querySelectorAll('input[type="checkbox"]')).toHaveLength(3);
      type($<HTMLInputElement>(SEARCH), "session-transport");
      $<HTMLButtonElement>(tid("settings.general.result.apiClientMintScopes")).click();
      await waitFor(() =>
        expect(document.activeElement).toBe($(tid("settings.apiClientMint.scope.send"))),
      );
    } finally {
      rendered.cleanup();
    }
  });

  it("marks the category that holds a blocking error with a red dot", async () => {
    const { rendered, $ } = await renderModal({ typingHoldSeconds: 120 });
    try {
      const input = $<HTMLInputElement>(tid("settings.general.typingHoldSeconds"));
      await waitFor(() => expect(input.value).toBe("120"));
      $<HTMLButtonElement>(cat("terminal")).click();
      type(input, "0");
      $<HTMLButtonElement>(cat("appearance")).click();
      await waitFor(() => expect($(cat("terminal")).getAttribute("data-ac-state")).toBe("invalid"));
      expect($(cat("terminal")).querySelector(".settings-general-cat-invalid-dot")).toBeTruthy();
      expect($(cat("terminal")).textContent).toContain("has an invalid value");
      for (const c of GENERAL_CATEGORIES.filter((c) => c.id !== "terminal")) {
        expect($(cat(c.id)).hasAttribute("data-ac-state")).toBe(false);
        expect($(cat(c.id)).querySelector(".settings-general-cat-invalid-dot")).toBeNull();
      }
      expect($<HTMLButtonElement>(SAVE).disabled).toBe(true);
      expect(rendered.root.querySelector(".modal-save-error")?.textContent)
        .toContain("Typing hold");

      type(input, "60");
      await waitFor(() => expect($(cat("terminal")).hasAttribute("data-ac-state")).toBe(false));
      expect($(cat("terminal")).querySelector(".settings-general-cat-invalid-dot")).toBeNull();
      expect($<HTMLButtonElement>(SAVE).disabled).toBe(false);
    } finally {
      rendered.cleanup();
    }
  });

  it("keeps every pre-existing General testid in the DOM", async () => {
    const { rendered } = await renderModal({ containerOptionsEnabled: true });
    try {
      for (const id of PRE_EXISTING_TESTIDS) {
        expect(rendered.root.querySelector(tid(id)), id).toBeTruthy();
      }
    } finally {
      rendered.cleanup();
    }
  });

  it("searches across categories with per-category counts", async () => {
    const { rendered, $ } = await renderModal();
    try {
      type($<HTMLInputElement>(SEARCH), "hotkey");
      expect(rendered.root.querySelectorAll(".settings-general-result")).toHaveLength(4);
      for (const c of GENERAL_CATEGORIES) expect($(pane(c.id)).hidden).toBe(true);
      const counts = GENERAL_CATEGORIES.map(
        (c) => $(cat(c.id)).querySelector(".settings-general-cat-count")!.textContent,
      );
      expect(counts).toEqual(["4", "0", "0", "0", "0"]);
      expect($(cat("terminal")).classList.contains("is-empty")).toBe(true);
      expect($(cat("appearance")).hasAttribute("aria-current")).toBe(false);
      expect($(".settings-general-result-path").textContent).toBe("Appearance › Hotkeys");
    } finally {
      rendered.cleanup();
    }
  });

  it("opens and focuses a result, clearing the search", async () => {
    const { rendered, $ } = await renderModal();
    try {
      $<HTMLButtonElement>(cat("system")).click();
      type($<HTMLInputElement>(SEARCH), "hotkey");
      $<HTMLButtonElement>(tid("settings.general.result.sidebarCompactHotkey")).click();
      expect($<HTMLInputElement>(SEARCH).value).toBe("");
      expect($(pane("appearance")).hidden).toBe(false);
      await waitFor(() =>
        expect(document.activeElement).toBe($(tid("settings.general.sidebarCompactHotkey"))),
      );
    } finally {
      rendered.cleanup();
    }
  });

  it("shows the empty state when nothing matches", async () => {
    const { rendered, $ } = await renderModal();
    try {
      type($<HTMLInputElement>(SEARCH), "zzqx");
      expect($(tid("settings.general.search.empty")).textContent).toContain("zzqx");
      expect(rendered.root.querySelector(".settings-general-result-count")).toBeNull();
    } finally {
      rendered.cleanup();
    }
  });

  it("Escape clears a non-empty search and only closes the modal when empty", async () => {
    const { rendered, onClose, $ } = await renderModal();
    try {
      const search = $<HTMLInputElement>(SEARCH);
      type(search, "port");
      key(search, "Escape");
      expect(search.value).toBe("");
      expect(onClose).not.toHaveBeenCalled();
      key(search, "Escape");
      expect(onClose).toHaveBeenCalledTimes(1);
    } finally {
      rendered.cleanup();
    }
  });

  it("Enter opens the first result; arrows move between results", async () => {
    const { rendered, $ } = await renderModal();
    try {
      const search = $<HTMLInputElement>(SEARCH);
      type(search, "hotkey");
      search.focus();
      key(search, "ArrowDown");
      const results = rendered.root.querySelectorAll<HTMLButtonElement>(".settings-general-result");
      expect(document.activeElement).toBe(results[0]);
      key(results[0], "ArrowDown");
      expect(document.activeElement).toBe(results[1]);
      key(results[1], "ArrowUp");
      key(results[0], "ArrowUp");
      expect(document.activeElement).toBe(search);

      key(search, "Enter");
      expect(search.value).toBe("");
      await waitFor(() =>
        expect(document.activeElement).toBe($(tid("settings.general.screenshotCaptureHotkey"))),
      );
    } finally {
      rendered.cleanup();
    }
  });

  it("saves edits made in different categories", async () => {
    const { fake, rendered, $ } = await renderModal({
      defaultShell: "/bin/bash",
      logLevel: "info"
    });
    try {
      const shell = $<HTMLInputElement>(tid("settings.general.defaultShell"));
      await waitFor(() => expect(shell.value).toBe("/bin/bash"));
      $<HTMLButtonElement>(cat("terminal")).click();
      type(shell, "/bin/zsh");
      $<HTMLButtonElement>(cat("system")).click();
      type($<HTMLSelectElement>(tid("settings.general.logLevel")), "debug", "change");
      $<HTMLButtonElement>(SAVE).click();
      await waitFor(() => expect(fake.lastCall("save_settings_draft")).toBeTruthy());
      const saved = (fake.lastCall("save_settings_draft")!.args as { draft: AppSettings }).draft;
      expect(saved.defaultShell).toBe("/bin/zsh");
      expect(saved.logLevel).toBe("debug");
    } finally {
      rendered.cleanup();
    }
  });

  it("wires each screenshot checkbox to its own field", async () => {
    const start = { screenshotHyprlandBind: true, screenshotCopyPath: false };
    for (const which of ["screenshotHyprlandBind", "screenshotCopyPath"] as const) {
      const other = which === "screenshotHyprlandBind"
        ? "screenshotCopyPath"
        : "screenshotHyprlandBind";
      const { fake, rendered, $ } = await renderModal(start);
      try {
        $<HTMLButtonElement>(cat("appearance")).click();
        const hypr = $<HTMLInputElement>(tid("settings.general.screenshotHyprlandBind"));
        const copyPath = $<HTMLInputElement>(tid("settings.general.screenshotCopyPath"));
        await waitFor(() => expect(hypr.checked).toBe(true));
        expect(copyPath.checked).toBe(false);
        $<HTMLInputElement>(tid(`settings.general.${which}`)).click();
        $<HTMLButtonElement>(SAVE).click();
        await waitFor(() => expect(fake.lastCall("save_settings_draft")).toBeTruthy());
        const draft = (fake.lastCall("save_settings_draft")!.args as { draft: AppSettings }).draft;
        expect(draft[which]).toBe(!start[which]);
        expect(draft[other]).toBe(start[other]);
      } finally {
        rendered.cleanup();
      }
    }
  });

  it("keeps category and query across top-tab switches", async () => {
    const { rendered, $ } = await renderModal();
    try {
      $<HTMLButtonElement>(cat("network")).click();
      $<HTMLButtonElement>(tid("settings.tab.agents")).click();
      await waitFor(() => expect(rendered.root.querySelector(LAYOUT)).toBeNull());
      $<HTMLButtonElement>(tid("settings.tab.general")).click();
      await waitFor(() => expect(rendered.root.querySelector(LAYOUT)).toBeTruthy());
      expect($(pane("network")).hidden).toBe(false);

      type($<HTMLInputElement>(SEARCH), "log");
      $<HTMLButtonElement>(tid("settings.tab.agents")).click();
      $<HTMLButtonElement>(tid("settings.tab.general")).click();
      await waitFor(() => expect(rendered.root.querySelector(LAYOUT)).toBeTruthy());
      expect($<HTMLInputElement>(SEARCH).value).toBe("log");
      expect(rendered.root.querySelectorAll(".settings-general-result").length).toBeGreaterThan(0);
    } finally {
      rendered.cleanup();
    }
  });

  it("widens the modal only on the General tab", async () => {
    const { rendered, $ } = await renderModal();
    try {
      const modal = $(tid("settings.modal"));
      expect(modal.classList.contains("modal-container-general")).toBe(true);
      $<HTMLButtonElement>(tid("settings.tab.agents")).click();
      expect(modal.classList.contains("modal-container-general")).toBe(false);
      expect(modal.classList.contains("modal-container-config")).toBe(true);
      for (const tab of ["resources", "watchers", "integrations"]) {
        const btn = rendered.root.querySelector<HTMLButtonElement>(tid(`settings.tab.${tab}`));
        if (!btn) continue;
        btn.click();
        expect(modal.classList.contains("modal-container-general")).toBe(false);
      }
    } finally {
      rendered.cleanup();
    }
  });

  // Round 4: at <=760px the categories wrap as chips. The bytes come from disk
  // because a CSS ?raw import evaluates to "" under Vitest (see agent-badge-css.test.ts).
  it(
    "stacks the categories as wrapping chips at 760px and keeps the red dot on the chip",
    async () => {
    const read = (f: string) => readFileSync(new URL(`../styles/${f}`, moduleUrl), "utf8");
    const css = (read("sidebar.css") + read("settings-modal.css")).replace(
      /\/\*[\s\S]*?\*\//g,
      "",
    );
    const mediaStart = css.indexOf("@media (max-width: 760px)");
    expect(mediaStart).toBeGreaterThan(-1);
    let depth = 0;
    let end = -1;
    for (let i = css.indexOf("{", mediaStart); i < css.length; i++) {
      if (css[i] === "{") depth++;
      else if (css[i] === "}" && --depth === 0) {
        end = i;
        break;
      }
    }
    const rules = scanRules(css.slice(css.indexOf("{", mediaStart) + 1, end));
    const rule = (sel: string) => {
      const found = rules.find((r) => r.selectors.includes(sel));
      if (!found) throw new Error(`missing rule in 760px block: ${sel}`);
      return found.body;
    };
    const nav = rule(".settings-general-nav");
    expect(declValue(nav, "flex-wrap")).toBe("wrap");
    expect(declValue(nav, "flex-direction")).toBe("row");
    for (const [p, v] of declarations(nav)) if (p === "max-height") expect(v).toBe("none");
    expect(declValue(rule(".settings-general-cat"), "width")).toBe("auto");

    const { rendered, $ } = await renderModal({ typingHoldSeconds: 120 });
    try {
      const input = $<HTMLInputElement>(tid("settings.general.typingHoldSeconds"));
      await waitFor(() => expect(input.value).toBe("120"));
      $<HTMLButtonElement>(cat("terminal")).click();
      type(input, "0");
      $<HTMLButtonElement>(cat("appearance")).click();
      await waitFor(() => expect($(cat("terminal")).getAttribute("data-ac-state")).toBe("invalid"));
      const dot = rendered.root.querySelector(".settings-general-cat-invalid-dot");
      expect(dot).toBeTruthy();
      expect($(cat("terminal")).contains(dot)).toBe(true);
    } finally {
      rendered.cleanup();
    }
  });
});
