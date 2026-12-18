// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { FakeTransport } from "../../../../shared/testing/fake-transport";
import {
  baseSettings,
  contextMenu,
  discovery,
  installBrowserDomStubs,
  renderWithFakeTransport,
  resetUiStoresForTests,
  waitFor,
} from "../../../../shared/testing/ui-harness";
import { projectStore } from "../../../stores/project";
import ProjectPanel from "../../ProjectPanel";
import { automationIdPart } from "../../replica-repo-badges";

const path = "/one/app";
const other = "/two/app";
const event = "project_color_updated";
const get = "get_project_color";
const set = "set_project_color";
const getPalette = "get_project_color_palette";
const editPalette = "edit_project_color_palette";
const changed = "project_color_palette_updated";
const registry = "project_registry_changed";
const archive = "project_archive_changed";
const factory = ["indigo", "blue", "teal", "green", "amber", "orange", "rose", "violet"];
let colors: string[];
let fake: FakeTransport;
let saved: Map<unknown, unknown>;
let cleanup: (() => void) | undefined;
let cleanupDom: () => void;

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (error: Error) => void;
  const promise = new Promise<T>((yes, no) => {
    resolve = yes;
    reject = no;
  });
  return { promise, resolve, reject };
}

function byId(id: string) {
  const target = document.querySelector<HTMLButtonElement>(`[data-ac-testid="${id}"]`);
  if (!target) throw new Error("Missing " + id);
  return target;
}

const header = (root = path) => byId("project.header." + automationIdPart(root) + ".toggle");
const label = (root = path) => header(root).querySelector<HTMLElement>(".project-title span")!;
const button = (token = "", root = path) =>
  byId("project.action.color." + automationIdPart(root) + (token ? "." + token : ""));
const menu = () => document.querySelector<HTMLElement>(".session-context-menu")!;
const pressed = (token: string, root = path) => button(token, root).getAttribute("aria-pressed");

function snapshot() {
  return {
    complete: true,
    colors: colors.map((color) => ({
      color,
      count: Array.from(saved.values()).filter((value) => value === color).length,
    })),
  };
}

function action(label: string) {
  const buttons = Array.from(menu().querySelectorAll("button"));
  const match = buttons.find((b) => (b.getAttribute("aria-label") ?? b.textContent) === label);
  if (!match) throw new Error("Missing button " + label);
  return match;
}

async function palette(root = path) {
  contextMenu(header(root));
  await tick();
  button("", root).click();
  await waitFor(() => expect(menu().querySelector('[role="status"]')).toBeNull());
}

function escape() {
  document.activeElement?.dispatchEvent(new KeyboardEvent("keydown", {
    key: "Escape", bubbles: true, cancelable: true,
  }));
}

async function mount() {
  cleanup = renderWithFakeTransport(() => <ProjectPanel />, fake).cleanup;
  await projectStore.createAndLoad(path);
  await waitFor(() => expect(header()).toBeTruthy());
}

beforeEach(() => {
  cleanupDom = installBrowserDomStubs();
  resetUiStoresForTests();
  saved = new Map();
  colors = [...factory];
  fake = new FakeTransport();
  fake.onInvoke(getPalette, snapshot);
  fake.onInvoke(editPalette, ({ action, color }) => {
    if (action === "add") colors.push(String(color));
    else colors = colors.filter((item) => item !== color);
    return snapshot();
  });
  fake.onInvoke("new_project", ({ path }) => ({ path, registered: true, created: false }));
  fake.resolve("discover_project", discovery());
  fake.resolve("get_settings", baseSettings());
  fake.resolve("list_unresolved_loop_targets", []);
  fake.onInvoke(get, ({ path }) => saved.get(path) ?? null);
  fake.onInvoke(set, ({ path, color }) => saved.set(path, color).get(path));
});

afterEach(() => {
  cleanup?.();
  cleanup = undefined;
  cleanupDom();
  resetUiStoresForTests();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  document.body.replaceChildren();
});

describe("project color menu", () => {
  it("opens from the keyboard, cancels without toggling and restores focus", async () => {
    await mount();
    const toggle = header();
    const expanded = toggle.getAttribute("aria-expanded");
    toggle.focus();
    toggle.dispatchEvent(new KeyboardEvent("keydown", {
      key: "F10", shiftKey: true, bubbles: true, cancelable: true,
    }));
    await waitFor(() => expect(document.activeElement?.textContent).toBe("New Agent"));
    button().focus();
    button().click();
    expect(document.activeElement).toBe(button("reset"));
    await waitFor(() => expect(button("blue")).toBeTruthy());
    expect(button("blue").getAttribute("aria-label")).toBe("blue");
    expect(pressed("reset")).toBe("true");
    escape();
    expect(document.activeElement).toBe(button());
    expect(button().getAttribute("aria-expanded")).toBe("false");
    escape();
    expect(menu()).toBeNull();
    expect(document.activeElement).toBe(toggle);
    expect(toggle.getAttribute("aria-expanded")).toBe(expanded);
    expect(fake.callsFor(set)).toHaveLength(0);
  });

  it("colors only Project, survives closing and restarting, then resets", async () => {
    await mount();
    await palette();
    button("blue").click();
    await waitFor(() => expect(pressed("blue")).toBe("true"));
    expect(label().textContent).toBe("Project");
    expect(label().parentElement?.textContent).toBe("Project: app");
    expect(label().parentElement?.style.background).toBe("");
    expect(header().title).toBe(path);
    document.body.click();
    expect(menu()).toBeNull();
    expect(label().style.background).toBe("rgb(29, 78, 216)");
    cleanup?.();
    resetUiStoresForTests();
    await mount();
    await waitFor(() => expect(label().style.background).toBe("rgb(29, 78, 216)"));
    await palette();
    button("reset").click();
    await waitFor(() => expect(pressed("reset")).toBe("true"));
    expect(fake.lastCall(set)?.args).toEqual({ path, color: null });
    expect(label().style.background).toBe("");
  });

  it("ignores old reads and event colors, refreshing after reconnect", async () => {
    const slow = deferred<string>();
    fake.onInvoke(get, () => slow.promise);
    await mount();
    await waitFor(() => expect(fake.callsFor(get)).toHaveLength(1));
    fake.emitFromBackend(event, { projectPath: other, color: "rose" });
    expect(fake.callsFor(get)).toHaveLength(1);
    fake.resolve(get, "amber");
    fake.emitFromBackend(event, { projectPath: path, color: "blue" });
    await waitFor(() => expect(label().style.background).toBe("rgb(251, 191, 36)"));
    slow.resolve("green");
    await slow.promise;
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(label().style.background).toBe("rgb(251, 191, 36)");
    fake.resolve(get, "bad");
    fake.setConnectionState({ state: "disconnected", generation: 0 });
    fake.setConnectionState({ state: "connected", generation: 1 });
    await waitFor(() => expect(label().style.background).toBe(""));
    cleanup?.();
    cleanup = undefined;
    fake.clearCalls();
    fake.emitFromBackend(event, { projectPath: path, color: "rose" });
    fake.setConnectionState({ state: "connected", generation: 2 });
    expect(fake.callsFor(get)).toHaveLength(0);
  });

  it("waits for registration and releases even a late listener after disposal", async () => {
    const late = deferred<() => void>();
    const stop = vi.fn();
    const listen = fake.listen.bind(fake);
    vi.spyOn(fake, "listen").mockImplementation((name, callback, options) =>
      name === event ? late.promise : listen(name, callback, options));
    await mount();
    expect(fake.callsFor(get)).toHaveLength(0);
    cleanup?.();
    cleanup = undefined;
    late.resolve(stop);
    await waitFor(() => expect(stop).toHaveBeenCalledOnce());
    expect(fake.callsFor(get)).toHaveLength(0);
  });

  it("stays neutral after IPC failure and keeps confirmed color on failed reset", async () => {
    const listen = fake.listen.bind(fake);
    vi.spyOn(fake, "listen").mockImplementation((name, callback, options) =>
      name === event ? Promise.reject(new Error("offline")) : listen(name, callback, options));
    fake.reject(get, "offline");
    await mount();
    await waitFor(() => expect(fake.callsFor(get)).toHaveLength(1));
    expect(label().style.background).toBe("");
    fake.onInvoke(get, () => saved.get(path));
    await palette();
    button("teal").click();
    await waitFor(() => expect(pressed("teal")).toBe("true"));
    fake.reject(set, "offline");
    button("reset").click();
    await waitFor(() => expect(menu().textContent).toContain("Could not save color"));
    expect(pressed("teal")).toBe("true");
    expect(button("reset").disabled).toBe(false);
  });

  it.each([false, true])("serializes across discovery replacement, rejected=%s", async (fail) => {
    const slow = deferred<string>();
    fake.onInvoke(set, async (args) => {
      if (args.color === "blue") await slow.promise;
      saved.set(args.path, args.color);
      return args.color;
    });
    await mount();
    await projectStore.createAndLoad(other);
    const original = header();
    await palette();
    button("blue").click();
    await waitFor(() => expect(fake.callsFor(set)).toHaveLength(1));
    fake.resolve("discover_project", discovery({
      teams: [{ name: "new", coordinator: null, agents: [] }],
    }));
    await projectStore.reloadProject(path);
    expect(header()).not.toBe(original);
    await palette(other);
    expect(button("rose", other).disabled).toBe(false);
    expect(document.activeElement).toBe(button("reset", other));
    document.body.click();
    expect(menu()).toBeNull();
    await palette();
    expect(button("rose").disabled).toBe(true);
    button("rose").click();
    expect(fake.callsFor(set)).toHaveLength(1);
    const reads = fake.callsFor(get).length;
    if (fail) slow.reject(new Error("failed"));
    else slow.resolve("blue");
    await waitFor(() => expect(button("rose").disabled).toBe(false));
    expect(fake.callsFor(get).length).toBeGreaterThan(reads);
    expect(pressed(fail ? "reset" : "blue")).toBe("true");
    if (fail) expect(menu().querySelector('[role="alert"]')).toBeTruthy();
    button("rose").click();
    await waitFor(() => expect(pressed("rose")).toBe("true"));
    expect(menu().querySelector('[role="alert"]')).toBeNull();
    expect(fake.callsFor(set).map((call) => call.args)).toEqual([
      { path, color: "blue" }, { path, color: "rose" },
    ]);
    fake.resolve("discover_project", discovery());
    await projectStore.reloadProject(path);
    await waitFor(() => expect(label().style.background).toBe("rgb(190, 18, 60)"));
    expect(label(other).style.background).toBe("");
  });

  it.each([
    [0, 0, 8, 8], [800, 0, 592, 8], [0, 600, 8, 352], [800, 600, 592, 352],
  ])("fits the portal at %i,%i, including after resize", async (x, y, left, top) => {
    await mount();
    vi.stubGlobal("innerWidth", 800);
    vi.stubGlobal("innerHeight", 600);
    const measure = HTMLElement.prototype.getBoundingClientRect;
    vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockImplementation(function (
      this: HTMLElement,
    ) {
      if (!this.classList.contains("session-context-menu")) return measure.call(this);
      const expanded = this.querySelector('[role="group"]');
      return new DOMRect(0, 0, Math.min(200, innerWidth - 16), expanded ? 380 : 240);
    });
    header().dispatchEvent(new MouseEvent("contextmenu", {
      bubbles: true, clientX: x, clientY: y,
    }));
    await waitFor(() => expect(menu().style.left).toBe(left + "px"));
    expect(menu().style.top).toBe(top + "px");
    button().click();
    expect(menu().style.top).toBe((y ? 212 : 8) + "px");
    vi.stubGlobal("innerWidth", 150);
    vi.stubGlobal("innerHeight", 180);
    window.dispatchEvent(new Event("resize"));
    expect(menu().style.left).toBe("8px");
    expect(menu().style.top).toBe("8px");
    button("reset").click();
    await waitFor(() => expect(fake.lastCall(set)?.args).toEqual({ path, color: null }));
    document.body.click();
    expect(menu()).toBeNull();
  });
});

function input(label: "Hex" | "Color") {
  return menu().querySelector<HTMLInputElement>(`input[aria-label="${label}"]`)!;
}

function fill(label: "Hex" | "Color", value: string) {
  const field = input(label);
  field.value = value;
  field.dispatchEvent(new Event("input", { bubbles: true }));
}

const badge = (token: string) =>
  button(token).querySelector('[data-ac-testid$=".badge"]')?.textContent;
const tick = () => new Promise((resolve) => setTimeout(resolve, 0));

describe("project palette", () => {
  it("counts both projects, including local saves and resets without an event", async () => {
    await mount();
    await projectStore.createAndLoad(other);
    await palette();
    expect(badge("indigo")).toBeUndefined();
    expect(button("indigo").title).toBe("indigo · Used by 0 projects");
    button("indigo").click();
    await waitFor(() => expect(badge("indigo")).toBe("1"));
    expect(button("indigo").title).toBe("indigo · Used by 1 project");
    expect(pressed("indigo")).toBe("true");
    expect(button("indigo").textContent).toContain("✓");
    saved.set(other, "indigo");
    fake.emitFromBackend(event, { projectPath: other, color: "rose" });
    await waitFor(() => expect(badge("indigo")).toBe("2"));
    expect(button("indigo").title).toBe("indigo · Used by 2 projects");
    button("reset").click();
    await waitFor(() => expect(badge("indigo")).toBe("1"));
    expect(pressed("reset")).toBe("true");
    saved.set(other, null);
    fake.emitFromBackend(event, { projectPath: other, color: "blue" });
    await waitFor(() => expect(button("indigo").title).toContain("0 projects"));
    expect(badge("indigo")).toBeUndefined();
    expect(button("reset").nextElementSibling).toBe(action("Close"));
    action("Close").click();
    expect(menu()).toBeNull();
    expect(document.activeElement).toBe(header());
  });

  it.each([registry, archive])("refreshes on %s and ignores stale zeros", async (e) => {
    saved.set(path, "indigo");
    await mount();
    await waitFor(() => expect(label().style.background).not.toBe(""));
    await palette();
    expect(document.activeElement).toBe(button("indigo"));
    expect(badge("indigo")).toBe("1");
    saved.set(other, "indigo");
    fake.emitFromBackend(e, {});
    await waitFor(() => expect(badge("indigo")).toBe("2"));
    // Moving a project into the archive leaves the union unchanged.
    fake.emitFromBackend(archive, {});
    await waitFor(() => expect(button("indigo").title).toContain("2 projects"));
    saved.delete(other);
    fake.emitFromBackend(e, {});
    await waitFor(() => expect(badge("indigo")).toBe("1"));
    action("Edit Colors...").click();
    const remove = action("Remove indigo");
    expect(remove.disabled).toBe(true);
    expect(remove.parentElement?.title).toBe("indigo · Used by 1 project");
    expect(remove.getAttribute("aria-description")).toBe("Used by 1 project");
    remove.click();
    saved.delete(path);
    fake.emitFromBackend(e, {});
    await waitFor(() => expect(remove.disabled).toBe(false));
    expect(remove.parentElement?.title).toContain("0 projects");
    const stale = deferred<ReturnType<typeof snapshot>>();
    const zero = snapshot();
    fake.onInvoke(getPalette, () => stale.promise);
    fake.emitFromBackend(e, {});
    expect(remove.disabled).toBe(true);
    remove.click();
    saved.set(path, "indigo");
    fake.onInvoke(getPalette, snapshot);
    fake.emitFromBackend(e, {});
    await waitFor(() => expect(remove.parentElement?.title).toContain("1 project"));
    stale.resolve(zero);
    await tick();
    expect(remove.disabled).toBe(true);
    expect(remove.textContent).toContain("×");
    expect(fake.callsFor(editPalette)).toHaveLength(0);
    expect(fake.callsFor(set)).toHaveLength(0);
    action("Done").click();
    expect(badge("indigo")).toBe("1");
  });

  it("keeps readable colors on incomplete, failed or disconnected reads until retry", async () => {
    saved.set(other, "rose");
    await mount();
    await palette();
    expect(badge("rose")).toBe("1");
    fake.resolve(getPalette, { ...snapshot(), complete: false });
    fake.emitFromBackend(changed, {});
    await waitFor(() => expect(action("Retry")).toBeTruthy());
    expect(badge("rose")).toBeUndefined();
    expect(button("rose").title).toContain("Usage unavailable");
    action("Edit Colors...").click();
    expect(button("teal").disabled).toBe(true);
    fake.reject(getPalette, "offline");
    action("Retry").click();
    await tick();
    expect(button("teal").disabled).toBe(true);
    expect(menu().querySelector('[role="alert"]')).toBeTruthy();
    fake.onInvoke(getPalette, snapshot);
    action("Retry").click();
    await waitFor(() => expect(button("teal").disabled).toBe(false));
    fake.setConnectionState({ state: "disconnected", generation: 1 });
    expect(button("teal").disabled).toBe(true);
    await waitFor(() => expect(action("Retry")).toBeTruthy());
    expect(button("teal").disabled).toBe(true);
    saved.set(other, "teal");
    fake.setConnectionState({ state: "connected", generation: 2 });
    await waitFor(() => expect(button("rose").disabled).toBe(false));
    expect(button("teal").disabled).toBe(true);
    expect(menu().querySelector('[role="alert"]')).toBeNull();
  });

  it("removes the last color, restores a factory RGB and discards unsaved drafts", async () => {
    colors = ["blue"];
    await mount();
    await palette();
    action("Edit Colors...").click();
    expect(document.activeElement).toBe(action("Add color"));
    action("Remove blue").click();
    await waitFor(() => {
      const grid = menu().querySelector('[data-ac-testid$=".grid"]');
      expect(grid?.querySelector("div")).toBeNull();
    });
    expect(fake.lastCall(editPalette)?.args).toEqual({ action: "remove", color: "blue" });
    action("Done").click();
    expect(document.activeElement).toBe(button("reset"));
    action("Edit Colors...").click();
    action("Add color").click();
    expect(document.activeElement).toBe(input("Hex"));
    fill("Hex", "#12345");
    action("Add").click();
    expect(menu().textContent).toContain("Use #rrggbb");
    fill("Color", "#345678");
    expect(input("Hex").value).toBe("#345678");
    fill("Hex", "#1D4ED8");
    expect(input("Color").value).toBe("#1d4ed8");
    fake.onInvoke(editPalette, () => {
      colors.push("blue");
      return snapshot();
    });
    action("Add").click();
    await waitFor(() => expect(action("Remove blue").disabled).toBe(false));
    expect(fake.lastCall(editPalette)?.args).toEqual({ action: "add", color: "#1d4ed8" });
    action("Add color").click();
    fill("Hex", "#1D4ED8");
    action("Add").click();
    expect(menu().textContent).toContain("already in the list");
    expect(input("Hex").value).toBe("#1D4ED8");
    fill("Hex", "#123456");
    action("Done").click();
    expect(input("Hex")).toBeNull();
    action("Edit Colors...").click();
    expect(input("Hex")).toBeNull();
    expect(fake.callsFor(editPalette)).toHaveLength(2);
    expect(fake.callsFor(set)).toHaveLength(0);
  });

  it("keeps a rejected draft, serializes edits and rereads after remote changes", async () => {
    await mount();
    await palette();
    action("Edit Colors...").click();
    action("Add color").click();
    fill("Hex", "#AbC123");
    fake.reject(editPalette, "conflict");
    action("Add").click();
    await waitFor(() => expect(menu().textContent).toContain("Could not add"));
    expect(input("Hex").value).toBe("#AbC123");
    const slow = deferred<ReturnType<typeof snapshot>>();
    fake.onInvoke(editPalette, () => slow.promise);
    action("Add").click();
    input("Hex").form!.dispatchEvent(new Event("submit", { bubbles: true, cancelable: true }));
    expect(fake.callsFor(editPalette)).toHaveLength(2);
    expect(button("teal").disabled).toBe(true);
    const old = snapshot();
    colors.push("#123456");
    fake.emitFromBackend(changed, { colors: [] });
    await waitFor(() => expect(button("#123456")).toBeTruthy());
    colors.push("#abc123");
    fake.reject(getPalette, "offline");
    slow.resolve(old);
    await waitFor(() => expect(action("Retry")).toBeTruthy());
    expect(button("#123456").disabled).toBe(true);
    fake.onInvoke(getPalette, snapshot);
    action("Retry").click();
    await waitFor(() => expect(button("#abc123").disabled).toBe(false));
    expect(button("#123456")).toBeTruthy();
    action("Done").click();
    button("#abc123").click();
    await waitFor(() => expect(label().style.background).toBe("rgb(171, 193, 35)"));
    expect(pressed("#abc123")).toBe("true");
  });

  it("rechecks usage after a competing assignment prevents removal without an echo", async () => {
    await mount();
    await palette();
    action("Edit Colors...").click();
    fake.onInvoke(editPalette, () => {
      saved.set(other, "teal");
      throw new Error("in use");
    });
    const remove = action("Remove teal");
    remove.click();
    remove.click();
    await waitFor(() => expect(remove.parentElement?.title).toContain("1 project"));
    expect(remove.disabled).toBe(true);
    expect(menu().textContent).toContain("Could not remove");
    expect(fake.callsFor(editPalette)).toHaveLength(1);
    action("Done").click();
    expect(badge("teal")).toBe("1");
  });

  it("closes during a save and releases subscriptions even when registration is late", async () => {
    const save = deferred<string>();
    fake.onInvoke(set, () => save.promise);
    await mount();
    await palette();
    button("blue").click();
    expect(button("reset").disabled).toBe(true);
    action("Close").click();
    expect(menu()).toBeNull();
    expect(document.activeElement).toBe(header());
    const reads = fake.callsFor(getPalette).length;
    saved.set(path, "blue");
    save.resolve("blue");
    await waitFor(() => expect(label().style.background).toBe("rgb(29, 78, 216)"));
    fake.emitFromBackend(changed, {});
    fake.emitFromBackend(archive, {});
    expect(fake.callsFor(getPalette)).toHaveLength(reads);

    const late = deferred<() => void>();
    const stop = vi.fn();
    const listen = fake.listen.bind(fake);
    vi.spyOn(fake, "listen").mockImplementation((name, callback, options) =>
      name === registry ? late.promise : listen(name, callback, options));
    contextMenu(header());
    button().click();
    await tick();
    expect(fake.callsFor(getPalette)).toHaveLength(reads);
    escape();
    expect(document.activeElement).toBe(button());
    late.resolve(stop);
    await waitFor(() => expect(stop).toHaveBeenCalledOnce());
    expect(fake.callsFor(getPalette)).toHaveLength(reads);
    document.body.click();
    expect(menu()).toBeNull();
  });

  it("unsubscribes registered listeners when the palette closes", async () => {
    await mount();
    const listen = fake.listen.bind(fake);
    const stopped = vi.fn();
    vi.spyOn(fake, "listen").mockImplementation(async (name, callback, options) => {
      const stop = await listen(name, callback, options);
      return name === registry ? () => { stopped(); stop(); } : stop;
    });
    await palette();
    action("Close").click();
    expect(stopped).toHaveBeenCalledOnce();
  });

  it("retries failed subscriptions and drops late reads after Escape", async () => {
    await mount();
    const listen = fake.listen.bind(fake);
    const spy = vi.spyOn(fake, "listen").mockImplementation((name, callback, options) =>
      name === registry ? Promise.reject(new Error("offline")) : listen(name, callback, options));
    await palette();
    action("Edit Colors...").click();
    expect(button("blue").disabled).toBe(true);
    spy.mockRestore();
    action("Retry").click();
    await waitFor(() => expect(button("blue").disabled).toBe(false));
    const stale = deferred<ReturnType<typeof snapshot>>();
    fake.onInvoke(getPalette, () => stale.promise);
    const reads = fake.callsFor(getPalette).length;
    fake.emitFromBackend(registry, {});
    expect(fake.callsFor(getPalette)).toHaveLength(reads + 1);
    escape();
    expect(document.activeElement).toBe(button());
    fake.onInvoke(getPalette, snapshot);
    button().click();
    await waitFor(() => expect(button("blue")).toBeTruthy());
    stale.resolve({ complete: true, colors: [] });
    await tick();
    expect(button("blue").title).toContain("0 projects");
  });
});

describe("palette across pending requests", () => {
  it.each([false, true])("AC-6007-007 updates B after A saves, reconnect=%s", async (reconnect) => {
    const slow = deferred<string>();
    fake.onInvoke(set, () => slow.promise);
    await mount();
    await projectStore.createAndLoad(other);
    await palette();
    button("blue").click();
    await waitFor(() => expect(fake.callsFor(set)).toHaveLength(1));
    action("Close").click();
    await palette(other);
    action("Edit Colors...").click();
    const remove = action("Remove blue");
    if (reconnect) {
      fake.setConnectionState({ state: "disconnected", generation: 0 });
      fake.setConnectionState({ state: "connected", generation: 1 });
      await tick();
    }
    const reads = fake.callsFor(getPalette).length;
    saved.set(path, "blue");
    slow.resolve("blue");
    await waitFor(() => expect(label().style.background).toBe("rgb(29, 78, 216)"));
    await tick();
    expect(remove.disabled).toBe(true);
    expect(remove.parentElement?.title).toBe("blue · Used by 1 project");
    expect(fake.callsFor(getPalette)).toHaveLength(reads + 1);
    action("Done").click();
    expect(button("blue", other).textContent).toBe("1");
  });

  it.each([false, true])("AC-6007-008 tracks removal across Escape, retry=%s", async (retry) => {
    const slow = deferred<ReturnType<typeof snapshot>>();
    fake.onInvoke(editPalette, () => slow.promise);
    await mount();
    await palette();
    action("Edit Colors...").click();
    action("Remove blue").click();
    await tick();
    escape();
    button().click();
    await waitFor(() => expect(button("blue")).toBeTruthy());
    if (retry) {
      action("Edit Colors...").click();
      action("Remove blue").click();
    }
    const reads = fake.callsFor(getPalette).length;
    const old = snapshot();
    colors = colors.filter((color) => color !== "blue");
    slow.resolve(old);
    await tick();
    expect(fake.callsFor(editPalette)).toHaveLength(1);
    expect(menu().querySelector('[data-ac-testid$=".blue"]')).toBeNull();
    expect(fake.callsFor(getPalette)).toHaveLength(reads + 1);
    expect(button("teal").disabled).toBe(false);
  });

  it("AC-6007-009 keeps focus in the editor before and after first load", async () => {
    const slow = deferred<ReturnType<typeof snapshot>>();
    fake.onInvoke(getPalette, () => slow.promise);
    await mount();
    contextMenu(header());
    await tick();
    button().click();
    await waitFor(() => expect(fake.callsFor(getPalette)).toHaveLength(1));
    const edit = action("Edit Colors...");
    edit.focus();
    edit.click();
    const during = document.activeElement;
    slow.resolve(snapshot());
    await waitFor(() => expect(action("Add color").disabled).toBe(false));
    expect(menu().contains(during)).toBe(true);
    expect(menu().contains(document.activeElement)).toBe(true);
    escape();
    expect(document.activeElement).toBe(button());
  });
});
