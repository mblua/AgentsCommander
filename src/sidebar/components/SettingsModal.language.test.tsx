// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

// `language.ts` imports these on the desktop path; jsdom runs the browser path.
vi.mock("@tauri-apps/api/event", () => ({
  emit: vi.fn(() => Promise.resolve()),
  listen: vi.fn(() => Promise.resolve(() => {})),
}));
vi.mock("@tauri-apps/api/webviewWindow", () => ({
  getCurrentWebviewWindow: () => ({ label: "sidebar" }),
}));

// Node 25+ defines its own `globalThis.localStorage`, which is `undefined`
// without `--localstorage-file`; point it at jsdom's Storage explicitly.
vi.stubGlobal(
  "localStorage",
  (globalThis as unknown as { jsdom: { window: Window } }).jsdom.window.localStorage,
);

import SettingsModal from "./SettingsModal";
import { language, setLanguage } from "../../shared/language";
import { FakeTransport } from "../../shared/testing/fake-transport";
import {
  installBrowserDomStubs,
  renderWithFakeTransport,
  resetUiStoresForTests,
  settingsSnapshot,
  waitFor,
} from "../../shared/testing/ui-harness";
import type { AppSettings } from "../../shared/types";

const tid = (id: string) => `[data-ac-testid="${id}"]`;
const SELECT = tid("settings.general.language");
const ERROR = tid("settings.general.language.error");
const SEARCH = tid("settings.general.search");
const MASK = tid("settings.general.roomNumberMask");
const STORAGE_KEY = "agentscommander.language";
const HELP =
  "Applies immediately to this app or browser only. Save and Cancel do not change it. " +
  "During Preview, only the terminal status bar and the Welcome dialog are translated.";
const ERROR_TEXT = "Could not save the language. The previous language is still active.";

describe("the Settings language selector", () => {
  let cleanupDom: (() => void) | null = null;

  beforeEach(() => {
    cleanupDom = installBrowserDomStubs();
    resetUiStoresForTests();
    localStorage.clear();
    expect(setLanguage("en")).toBe(true);
  });

  afterEach(() => {
    vi.restoreAllMocks();
    setLanguage("en");
    localStorage.clear();
    cleanupDom?.();
    cleanupDom = null;
    resetUiStoresForTests();
    document.body.replaceChildren();
  });

  async function renderModal() {
    const fake = new FakeTransport();
    const snapshot = settingsSnapshot({ roomNumberMask: "###" });
    snapshot.settingsFilePath = "C:/instance/settings.json";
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
    await waitFor(() => expect(rendered.root.querySelector(SELECT)).toBeTruthy());
    await waitFor(() => expect(rendered.root.textContent).toContain(snapshot.settingsFilePath));
    const $ = <T extends Element = HTMLElement>(sel: string) =>
      rendered.root.querySelector<T>(sel)!;
    return { fake, rendered, onClose, $, select: $<HTMLSelectElement>(SELECT) };
  }

  function change(el: HTMLInputElement | HTMLSelectElement, value: string, event = "change") {
    el.value = value;
    el.dispatchEvent(new Event(event, { bubbles: true }));
  }

  function failStorage() {
    vi.spyOn(console, "error").mockImplementation(() => {});
    return vi.spyOn(Object.getPrototypeOf(localStorage), "setItem").mockImplementation(() => {
      throw new Error("quota exceeded");
    });
  }

  it("has the name of its visible label (#6295)", async () => {
    const { rendered, select } = await renderModal();
    try {
      expect(Array.from(select.labels, (label) => label.textContent))
        .toEqual(["Language (Preview)"]);
      expect(select.labels[0]!.control).toBe(select);
      // Either of these would replace the name that the label gives.
      expect(select.hasAttribute("aria-label")).toBe(false);
      expect(select.hasAttribute("aria-labelledby")).toBe(false);
    } finally {
      rendered.cleanup();
    }
  });

  it("Choice: first field in Appearance > Window, applied and saved at once", async () => {
    const { rendered, $, select } = await renderModal();
    try {
      const section = select.closest(".settings-section")!;
      expect(section.querySelector(".settings-section-title")?.textContent).toBe("Window");
      expect(section.closest(tid("settings.general.pane.appearance"))).toBeTruthy();
      const fields = Array.from(section.querySelectorAll("[data-ac-setting]"));
      expect(fields.map((el) => el.getAttribute("data-ac-setting")).slice(0, 2))
        .toEqual(["language", "sidebarStyle"]);
      expect(fields[1].textContent).toContain("App Theme");
      expect(Array.from(select.options).map((o) => [o.value, o.textContent]))
        .toEqual([["en", "English"], ["es", "Español"]]);
      expect(select.value).toBe("en");
      change(select, "es");
      expect(language()).toBe("es");
      expect(localStorage.getItem(STORAGE_KEY)).toBe("es");
      expect(select.value).toBe("es");
      expect($(ERROR)).toBeNull();
    } finally {
      rendered.cleanup();
    }
  });

  it("Draft and Cancel: the edit stays, nothing is saved, Spanish stays", async () => {
    const { fake, rendered, onClose, $, select } = await renderModal();
    try {
      const mask = $<HTMLInputElement>(MASK);
      change(mask, "####", "input");
      change(select, "es");
      expect(mask.value).toBe("####");
      expect(fake.lastCall("save_settings_draft")).toBeUndefined();
      $<HTMLButtonElement>(tid("settings.cancel")).click();
      expect(onClose).toHaveBeenCalledTimes(1);
      expect(fake.lastCall("save_settings_draft")).toBeUndefined();
      expect(language()).toBe("es");
    } finally {
      rendered.cleanup();
    }
  });

  it("Draft and Save: the draft has the mask and no language, Spanish stays", async () => {
    const { fake, rendered, $, select } = await renderModal();
    try {
      change($<HTMLInputElement>(MASK), "####", "input");
      change(select, "es");
      expect(fake.lastCall("save_settings_draft")).toBeUndefined();
      $<HTMLButtonElement>(tid("settings.save")).click();
      await waitFor(() => expect(fake.lastCall("save_settings_draft")).toBeTruthy());
      const saved = (fake.lastCall("save_settings_draft")!.args as { draft: AppSettings }).draft;
      expect(saved.roomNumberMask).toBe("####");
      expect("language" in saved).toBe(false);
      expect(language()).toBe("es");
    } finally {
      rendered.cleanup();
    }
  });

  it("Failed save: English stays, then a working save clears the alert", async () => {
    const { rendered, $, select } = await renderModal();
    try {
      const setItem = failStorage();
      change(select, "es");
      expect(language()).toBe("en");
      expect(select.value).toBe("en");
      expect($(ERROR)?.textContent).toBe(ERROR_TEXT);
      expect($(ERROR)?.getAttribute("role")).toBe("alert");
      setItem.mockRestore();
      change(select, "es");
      expect(language()).toBe("es");
      expect($(ERROR)).toBeNull();
    } finally {
      rendered.cleanup();
    }
  });

  it("Outside change: setLanguage updates the open selector", async () => {
    const { rendered, select } = await renderModal();
    try {
      setLanguage("es");
      expect(select.value).toBe("es");
      expect(select.getAttribute("data-ac-state")).toBe("es");
      setLanguage("en");
      expect(select.value).toBe("en");
    } finally {
      rendered.cleanup();
    }
  });

  const QUERIES = ["language", "idioma", "español", "espanol"];
  it.each(QUERIES)("Search: %s finds and focuses it", async (q) => {
    const { rendered, $, select } = await renderModal();
    try {
      setLanguage("es");
      change($<HTMLInputElement>(SEARCH), q, "input");
      const result = $<HTMLButtonElement>(tid("settings.general.result.language"));
      expect(result.textContent).toContain("Language (Preview)");
      result.click();
      await waitFor(() => expect(document.activeElement).toBe(select));
      expect(select.labels[0]?.textContent).toBe("Language (Preview)");
    } finally {
      rendered.cleanup();
    }
  });

  it("Labels and keyboard: native, focusable, named and described", async () => {
    const { rendered, select } = await renderModal();
    try {
      expect(select.tagName).toBe("SELECT");
      expect(select.disabled).toBe(false);
      expect(select.tabIndex).toBeGreaterThanOrEqual(0);
      select.focus();
      expect(document.activeElement).toBe(select);
      expect(select.labels).toHaveLength(1);
      expect(select.labels[0].textContent).toBe("Language (Preview)");
      const described = () =>
        (select.getAttribute("aria-describedby") ?? "")
          .split(" ")
          .map((id) => document.getElementById(id)?.textContent);
      expect(described()).toEqual([HELP]);
      expect(select.getAttribute("data-ac-state")).toBe(language());
      failStorage();
      change(select, "es");
      expect(described()).toEqual([HELP, ERROR_TEXT]);
      expect(select.getAttribute("data-ac-state")).toBe(language());
    } finally {
      rendered.cleanup();
    }
  });
});
