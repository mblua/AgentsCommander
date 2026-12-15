// @vitest-environment jsdom
import { beforeEach, describe, expect, it, vi } from "vitest";
import {
  settingsStore, __disposeSettingsSubscriptionsForTests,
} from "../../shared/stores/settings";
import { FakeTransport } from "../../shared/testing/fake-transport";
import {
  installBrowserDomStubs, renderWithFakeTransport, resetUiStoresForTests, settingsSnapshot, waitFor,
} from "../../shared/testing/ui-harness";
import type { AppSettings } from "../../shared/types";
import SettingsModal from "./SettingsModal";

const actions = ["message", "handoff", "close", "purge"] as const;
const fields = ["queueTimeoutSeconds", "inactivityRequiredTime"] as const;
const keys = actions.flatMap((action) => fields.map((field) => `sessionFifo.${action}.${field}`));
const edited = {
  message: { queueTimeoutSeconds: 4294967295, inactivityRequiredTime: 1 },
  handoff: { queueTimeoutSeconds: 2, inactivityRequiredTime: 0 },
  close: { queueTimeoutSeconds: 3, inactivityRequiredTime: 4 },
  purge: { queueTimeoutSeconds: 5, inactivityRequiredTime: 6 },
};
const numbers = actions.flatMap((action) => fields.map((field) => String(edited[action][field])));

function enter(input: HTMLInputElement, text: string) {
  input.value = text;
  input.dispatchEvent(new Event("input", { bubbles: true }));
}

function pending<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((done) => { resolve = done; });
  return { promise, resolve };
}

let cleanup: (() => void) | undefined;
beforeEach(() => {
  const restore = installBrowserDomStubs();
  resetUiStoresForTests();
  return () => {
    cleanup?.();
    cleanup = undefined;
    vi.restoreAllMocks();
    __disposeSettingsSubscriptionsForTests();
    resetUiStoresForTests();
    restore();
    document.body.replaceChildren();
  };
});

function mount(
  overrides: Partial<AppSettings> = {}, late?: Promise<ReturnType<typeof settingsSnapshot>>,
) {
  cleanup?.();
  __disposeSettingsSubscriptionsForTests();
  const fake = new FakeTransport();
  const snapshot = settingsSnapshot({ apiServerPort: 8100, ...overrides });
  snapshot.settingsFilePath = "fifo-test-settings.json";
  fake.resolve("get_settings", late ?? snapshot);
  fake.resolve("get_web_server_status", false);
  fake.resolve("api_server_status", false);
  fake.onInvoke("start_api_server", () => {
    fake.resolve("api_server_status", true);
    return true;
  });
  fake.resolve("get_coding_agent_catalog", []);
  fake.resolve("list_reseedable_agent_commands", []);
  fake.resolve("save_settings_draft", undefined);
  fake.resolve("search_repos", []);
  const close = vi.fn();
  const rendered = renderWithFakeTransport(
    () => <SettingsModal section="general" onClose={close} />, fake,
  );
  cleanup = rendered.cleanup;
  const { root } = rendered;
  const find = (name: string) =>
    root.querySelector<HTMLInputElement>(`[data-ac-testid="settings.${name}"]`)!;
  const input = (key: string) => find(`general.${key}`);
  const timers = () => keys.map(input);
  const draft = () => fake.lastCall("save_settings_draft")?.args.draft as AppSettings | undefined;
  const start = () => input("apiServerEnabled").click();
  const changePort = () => enter(input("apiServerPort"), "8101");
  const save = () => find("save").click();
  const error = () => root.querySelector(".modal-save-error")?.textContent;
  return { root, close, fake, find, input, timers, draft, start, changePort, save, error };
}

async function openModal(overrides: Partial<AppSettings> = {}) {
  const modal = mount(overrides);
  await waitFor(() => expect(modal.root.textContent).toContain("fifo-test-settings.json"));
  return modal;
}

describe("Session FIFO in Settings", () => {
  it("shows legacy defaults, accessible labels and searchable fields in Terminal", async () => {
    const m = await openModal();
    expect(m.timers().map((field) => field.value))
      .toEqual(["0", "0", "0", "30", "0", "0", "0", "0"]);
    for (const key of keys) {
      const field = m.input(key);
      expect(field.id).toBe(`settings.general.${key}`);
      expect(field.labels?.[0]?.textContent).toContain("(seconds)");
      expect(field.closest("[data-ac-setting]")?.getAttribute("data-ac-setting")).toBe(key);
    }
    enter(m.input("search"), "fifo purge inactivity");
    const key = "sessionFifo.purge.inactivityRequiredTime";
    await waitFor(() => expect(m.input(`result.${key}`)).toBeTruthy());
    m.input(`result.${key}`).click();
    await waitFor(() => expect(document.activeElement).toBe(m.input(key)));
    expect(m.input("category.terminal").getAttribute("aria-current")).toBe("page");
  });

  it("persists all eight values including both limits, reopens, then discards edits", async () => {
    const m = await openModal({ responseCloseIdleSeconds: 99, roomIdleConfirmationSeconds: 45 });
    m.timers().forEach((field, index) => enter(field, numbers[index]!));
    m.save();
    await waitFor(() => expect(m.close).toHaveBeenCalledOnce());
    expect(m.draft()).toMatchObject({
      sessionFifo: edited, responseCloseIdleSeconds: 99, roomIdleConfirmationSeconds: 45,
    });
    const reopened = await openModal(m.draft());
    expect(reopened.timers().map((field) => field.value)).toEqual(numbers);
    enter(reopened.timers()[0]!, "");
    reopened.find("cancel").click();
    expect(reopened.close).toHaveBeenCalledOnce();
    expect(reopened.draft()).toBeUndefined();
    const again = await openModal(m.draft());
    expect(again.timers().map((field) => field.value)).toEqual(numbers);
  });

  it("keeps an empty dirty field through a late opening snapshot", async () => {
    vi.spyOn(settingsStore, "current", "get").mockReturnValue(settingsSnapshot());
    const late = pending<ReturnType<typeof settingsSnapshot>>();
    const m = mount({}, late.promise);
    enter(m.timers()[0]!, "");
    late.resolve({
      ...settingsSnapshot({ sessionFifo: edited }), settingsFilePath: "late.json",
    });
    await waitFor(() => expect(m.root.textContent).toContain("late.json"));
    expect(m.timers()[0]!.value).toBe("");
    expect(m.find("save").disabled).toBe(true);
    expect(m.draft()).toBeUndefined();
  });

  it("blocks both save routes on invalid text, including after valid edits", async () => {
    const m = await openModal();
    m.changePort();
    const invalid = ["", "+1", "-0", "-1", "1.5", "2e3", "4294967296", " "];
    for (const [index, field] of m.timers().entries()) {
      enter(field, "15");
      enter(field, invalid[index]!);
      expect(field.getAttribute("aria-invalid")).toBe("true");
      const id = field.getAttribute("aria-describedby")!;
      expect(document.getElementById(id)?.textContent).toContain("4294967295");
      expect(m.input("category.terminal").getAttribute("data-ac-state")).toBe("invalid");
      expect(m.find("save").disabled).toBe(true);
      m.save();
      m.start();
      await waitFor(() => expect(m.input("apiServerEnabled").disabled).toBe(false));
      expect(m.draft()).toBeUndefined();
      expect(m.fake.lastCall("start_api_server")).toBeUndefined();
      enter(field, "0");
      expect(field.hasAttribute("aria-describedby")).toBe(false);
      expect(m.find("save").disabled).toBe(false);
    }
  });

  it.each(["Save", "API"])("%s keeps edits and blocks completion on write error", async (via) => {
    const m = await openModal();
    m.fake.reject("save_settings_draft", "preferences failed");
    m.changePort();
    enter(m.timers()[0]!, "0017");
    if (via === "API") m.start();
    else m.save();
    await waitFor(() => expect(m.error()).toContain("preferences failed"));
    expect(m.timers()[0]!.value).toBe("0017");
    expect(m.timers()[0]!.disabled).toBe(false);
    expect(m.close).not.toHaveBeenCalled();
    expect(m.fake.lastCall("start_api_server")).toBeUndefined();
  });

  it.each(["Save", "API"])("%s waits for persistence and keeps fresh siblings", async (via) => {
    const m = await openModal({ sessionFifo: edited });
    m.changePort();
    enter(m.timers()[0]!, "0007");
    const fresh = {
      ...edited,
      message: { queueTimeoutSeconds: 10, inactivityRequiredTime: 33 },
      close: { queueTimeoutSeconds: 99, inactivityRequiredTime: 84 },
    };
    m.fake.resolve("get_settings", settingsSnapshot({ sessionFifo: fresh }));
    const write = pending<void>();
    m.fake.onInvoke("save_settings_draft", () => write.promise);
    if (via === "API") m.start();
    else m.save();
    await waitFor(() => expect(m.draft()).toBeDefined());
    expect(m.draft()?.apiServerPort).toBe(8101);
    expect(m.draft()?.sessionFifo).toEqual({
      ...fresh, message: { queueTimeoutSeconds: 7, inactivityRequiredTime: 33 },
    });
    expect(m.timers().every((field) => field.disabled)).toBe(true);
    expect(m.timers()[0]!.value).toBe("0007");
    expect(m.close).not.toHaveBeenCalled();
    expect(m.fake.lastCall("start_api_server")).toBeUndefined();
    write.resolve();
    if (via === "API") {
      await waitFor(() => expect(m.fake.lastCall("start_api_server")).toBeTruthy());
      expect(m.close).not.toHaveBeenCalled();
      expect(m.timers()[0]!.value).toBe("7");
      expect(m.timers()[1]!.value).toBe("33");
    } else {
      await waitFor(() => expect(m.close).toHaveBeenCalledOnce());
    }
  });

  it("starts with the original endpoint without saving an unrelated invalid edit", async () => {
    const m = await openModal();
    enter(m.timers()[0]!, "");
    m.start();
    await waitFor(() => expect(m.fake.lastCall("start_api_server")).toBeTruthy());
    expect(m.draft()).toBeUndefined();
    expect(m.timers()[0]!.value).toBe("");
  });
});
