// @vitest-environment jsdom
import { beforeEach, describe, expect, it, vi } from "vitest";
import SettingsModal from "../SettingsModal";
import { FakeTransport } from "../../../shared/testing/fake-transport";
import {
  click, input, installBrowserDomStubs, renderWithFakeTransport, resetUiStoresForTests,
  settingsSnapshot, waitFor,
} from "../../../shared/testing/ui-harness";
import type { AppSettings } from "../../../shared/types";
import { GENERAL_SETTINGS_INDEX } from "./generalSettingsIndex";

const tid = (id: string) => `[data-ac-testid="settings.${id}"]`;
const RAIL = tid("general.autoHideGroupRail");
const KEYS = ["sidebarAlwaysOnTop", "raiseTerminalOnClick", "autoHideGroupRail"] as const;

describe("WindowBehaviorSettings in Settings > General", () => {
  beforeEach(() => {
    const cleanupDom = installBrowserDomStubs();
    resetUiStoresForTests();
    return () => {
      cleanupDom();
      resetUiStoresForTests();
      document.body.replaceChildren();
    };
  });

  async function openSettings(snapshot: AppSettings) {
    const fake = new FakeTransport();
    fake.resolve("get_settings", { ...snapshot, settingsFilePath: "C:/window/settings.json" });
    fake.resolve("get_web_server_status", false);
    for (const list of ["get_coding_agent_catalog", "list_reseedable_agent_commands"]) {
      fake.resolve(list, []);
    }
    fake.resolve("save_settings_draft", undefined);
    const onClose = vi.fn();
    const { root, cleanup } = renderWithFakeTransport(
      () => <SettingsModal section="general" onClose={onClose} />, fake);
    // The path proves that the modal's own get_settings has landed.
    await waitFor(() => expect(root.textContent).toContain("C:/window/settings.json"));
    const $ = (selector: string) => root.querySelector<HTMLInputElement>(selector)!;
    const box = (key: string) => $(`[data-ac-setting="${key}"] input`);
    return { fake, cleanup, onClose, root, $, box };
  }

  /** Clicks the named checkbox, if any, saves, and returns the draft that was sent. */
  async function savedDraft(snapshot: AppSettings, key?: string) {
    const m = await openSettings(snapshot);
    try {
      if (key) click(m.box(key));
      click(m.$(tid("save")));
      await waitFor(() => expect(m.onClose).toHaveBeenCalledOnce());
      expect(m.fake.callsFor("save_settings_draft")).toHaveLength(1);
      return (m.fake.lastCall("save_settings_draft")!.args as { draft: AppSettings }).draft;
    } finally {
      m.cleanup();
    }
  }

  it.each([[undefined, true], [true, true], [false, false]])(
    "shows a saved value of %s as checked=%s",
    async (saved, shown) => {
      const snapshot = settingsSnapshot({ autoHideGroupRail: saved });
      if (saved === undefined) delete snapshot.autoHideGroupRail;
      const m = await openSettings(snapshot);
      try {
        expect(m.$(RAIL).checked).toBe(shown);
        expect(m.$(RAIL).closest("label")!.textContent).toBe("Auto-hide group rail");
        expect(m.$(tid("general.autoHideGroupRail.hint")).textContent).toBe(
          "Move the pointer to the window edge to show it over the sidebar. " +
            "When off, the rail is always visible.",
        );
      } finally {
        m.cleanup();
      }
    },
  );

  it.each(KEYS)("saves the opposite of %s and no other change", async (key) => {
    const snapshot = settingsSnapshot({
      sidebarAlwaysOnTop: false, raiseTerminalOnClick: true, autoHideGroupRail: true,
    });
    const untouched = await savedDraft(snapshot);
    expect(untouched[key]).toBe(snapshot[key]);
    expect(await savedDraft(snapshot, key)).toEqual({ ...untouched, [key]: !snapshot[key] });
  });

  it("saves nothing on Cancel", async () => {
    const m = await openSettings(settingsSnapshot());
    try {
      click(m.$(RAIL));
      expect(m.$(RAIL).checked).toBe(false);
      click(m.$(tid("cancel")));
      expect(m.onClose).toHaveBeenCalledOnce();
      expect(m.fake.callsFor("save_settings_draft")).toHaveLength(0);
    } finally {
      m.cleanup();
    }
  });

  it("finds the option by searching rail and focuses it", async () => {
    const m = await openSettings(settingsSnapshot());
    try {
      input(m.$(tid("general.search")), "rail");
      click(m.$(tid("general.result.autoHideGroupRail")));
      await waitFor(() => expect(document.activeElement).toBe(m.$(RAIL)));
    } finally {
      m.cleanup();
    }
  });

  it("keeps the Window controls in the order of the search index", async () => {
    const m = await openSettings(settingsSnapshot());
    try {
      const section = m.$(RAIL).closest(".settings-section")!;
      const shown = Array.from(section.querySelectorAll<HTMLElement>("[data-ac-setting]"));
      expect(shown.map((el) => el.dataset.acSetting)).toEqual(
        GENERAL_SETTINGS_INDEX.filter((e) => e.section === "Window").map((e) => e.key),
      );
    } finally {
      m.cleanup();
    }
  });
});
