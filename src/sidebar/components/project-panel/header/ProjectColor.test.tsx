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

function palette(root = path) {
  contextMenu(header(root));
  button("", root).click();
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
  fake = new FakeTransport();
  fake.onInvoke("new_project", ({ path }) => ({ path, registered: true, created: false }));
  fake.resolve("discover_project", discovery());
  fake.resolve("get_settings", baseSettings());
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
    palette();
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
    palette();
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
    palette();
    button("teal").click();
    await waitFor(() => expect(pressed("teal")).toBe("true"));
    fake.reject(set, "offline");
    button("reset").click();
    await waitFor(() => expect(menu().querySelector('[role="alert"]')).toBeTruthy());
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
    palette();
    button("blue").click();
    await waitFor(() => expect(fake.callsFor(set)).toHaveLength(1));
    fake.resolve("discover_project", discovery({
      teams: [{ name: "new", coordinator: null, agents: [] }],
    }));
    await projectStore.reloadProject(path);
    expect(header()).not.toBe(original);
    palette(other);
    expect(button("rose", other).disabled).toBe(false);
    await waitFor(() => expect(document.activeElement?.textContent).toBe("New Agent"));
    document.body.click();
    expect(menu()).toBeNull();
    palette();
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
