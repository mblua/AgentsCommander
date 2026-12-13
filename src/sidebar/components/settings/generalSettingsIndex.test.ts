import { describe, expect, it } from "vitest";
import {
  GENERAL_CATEGORIES,
  GENERAL_SETTINGS_INDEX,
  countByCategory,
  searchGeneralSettings,
} from "./generalSettingsIndex";

const keys = (q: string) => searchGeneralSettings(q).map((e) => e.key);

describe("generalSettingsIndex", () => {
  it("has unique keys and only known categories", () => {
    const all = GENERAL_SETTINGS_INDEX.map((e) => e.key);
    expect(new Set(all).size).toBe(all.length);
    const ids = new Set(GENERAL_CATEGORIES.map((c) => c.id));
    for (const e of GENERAL_SETTINGS_INDEX) expect(ids.has(e.category)).toBe(true);
  });

  it("returns nothing for an empty or blank query", () => {
    expect(searchGeneralSettings("")).toEqual([]);
    expect(searchGeneralSettings("   ")).toEqual([]);
  });

  it("matches case-insensitively", () => {
    expect(keys("PORT")).toContain("apiServerPort");
  });

  it("requires every token to match", () => {
    expect(keys("orchestrator badge red")).toEqual(["coordinatorIdleBadgeRedMinutes"]);
  });

  it("matches section and category names", () => {
    expect(keys("hotkeys")).toEqual(["screenshotCaptureHotkey", "screenshotHyprlandBind", "screenshotCopyPath", "sidebarCompactHotkey"]);
    const network = GENERAL_SETTINGS_INDEX.filter((e) => e.category === "network").map((e) => e.key);
    expect(keys("network")).toEqual(network);
  });

  it("returns nothing when no entry matches", () => {
    expect(searchGeneralSettings("zzqx")).toEqual([]);
  });

  it("keeps index order", () => {
    const results = searchGeneralSettings("e");
    const positions = results.map((r) => GENERAL_SETTINGS_INDEX.indexOf(r));
    expect(positions).toEqual([...positions].sort((a, b) => a - b));
    expect(results.length).toBeGreaterThan(1);
  });

  it("counts results per category", () => {
    expect(countByCategory(searchGeneralSettings("hotkey"))).toEqual({
      appearance: 4,
      terminal: 0,
      agents: 0,
      network: 0,
      system: 0,
      featureFlags: 0,
    });
  });
});

describe("Feature flags search", () => {
  it("indexes both groups in display order and finds labels and raw keys", () => {
    const stable = [
      "menuGuardEnabled", "remoteAgentHelpEnabled", "autoGenerateTaskTitle",
      "ciActivityEnabled", "ciActivityNotifyOrchestrator",
      "branchStalenessEnabled", "branchStalenessNotifyOrchestrator",
    ];
    const development = [
      "coManagedEnabled", "containerOptionsEnabled", "codingAgentInstallEnabled",
      "specBoardEnabled", "webBrowserEnabled",
    ];
    const all = [...stable, ...development];
    const results = searchGeneralSettings("Feature flags");
    expect(results.map((entry) => entry.key)).toEqual(all);
    expect(results.map((entry) => entry.section)).toEqual([
      ...stable.map(() => "Stable"),
      ...development.map(() => "In development, do not use"),
    ]);
    expect(keys("Feature flags Stable")).toEqual(stable);
    expect(keys("Feature flags In development")).toEqual(development);
    expect(keys("Remote agent help downloads")).toEqual(["remoteAgentHelpEnabled"]);
    expect(keys("Web browser (WWW) button")).toEqual(["webBrowserEnabled"]);
    for (const key of all) expect(keys(key)).toEqual([key]);
  });
});

describe("response close search", () => {
  it("finds both labels in the terminal category", () => {
    expect(keys("close terminal after response")).toContain("responseCloseEnabled");
    expect(keys("idle seconds after response")).toEqual(["responseCloseIdleSeconds"]);
    const entries = searchGeneralSettings("response");
    expect(entries.map((e) => e.key)).toEqual(["responseCloseEnabled", "responseCloseIdleSeconds"]);
    expect(entries.every((e) => e.category === "terminal")).toBe(true);
  });
});

describe("context history color moved out of General", () => {
  it("has no General entry or section for the color window", () => {
    expect(GENERAL_SETTINGS_INDEX.some((e) => e.key === "contextHistoryColorDays")).toBe(false);
    expect(GENERAL_SETTINGS_INDEX.some((e) => e.section === "Contexto en la barra lateral"))
      .toBe(false);
    for (const q of ["contexto media", "CTX", "período", "context history"]) {
      expect(keys(q)).not.toContain("contextHistoryColorDays");
    }
    const sections = GENERAL_SETTINGS_INDEX
      .filter((e) => e.category === "appearance")
      .map((e) => e.section);
    expect(sections[sections.lastIndexOf("Window") + 1]).toBe("Hotkeys");
  });
});

describe("IPC black box search", () => {
  it("finds the System > Logging entry by black box, freeze and ipc", () => {
    for (const q of ["black box", "freeze", "ipc"]) expect(keys(q)).toContain("ipcBlackBoxEnabled");
  });
});

describe("Session FIFO search", () => {
  it("finds both timers for each action in Terminal by label and key", () => {
    const entries = searchGeneralSettings("session fifo");
    expect(entries).toHaveLength(8);
    expect(entries.every((entry) => entry.category === "terminal")).toBe(true);
    for (const action of ["message", "handoff", "close", "purge"]) {
      const timeout = `sessionFifo.${action}.queueTimeoutSeconds`;
      const idle = `sessionFifo.${action}.inactivityRequiredTime`;
      expect(keys(`fifo ${action} timeout`)).toEqual([timeout]);
      expect(keys(`fifo ${action} inactivity`)).toEqual([idle]);
      expect(keys(`fifo ${action} queueTimeoutSeconds`)).toEqual([timeout]);
      expect(keys(`fifo ${action} inactivityRequiredTime`)).toEqual([idle]);
    }
  });
});
