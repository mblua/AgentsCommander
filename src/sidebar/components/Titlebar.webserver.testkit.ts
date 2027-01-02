import { expect } from "vitest";
import { createComponent } from "solid-js";
import type { Component, JSX } from "solid-js";
import type { AppSettings, WebServerInterfaceInfo, WebServerOwnedStatus } from "../../shared/types";
import type { FakeTransport } from "../../shared/testing/fake-transport";

export type HarnessModules = {
  Titlebar: Component;
  FakeTransport: typeof FakeTransport;
  baseSettings: (overrides?: Partial<AppSettings>) => AppSettings;
  renderWithFakeTransport: (
    component: () => JSX.Element,
    fake?: FakeTransport,
  ) => { fake: FakeTransport; root: HTMLDivElement; cleanup: () => void };
  click: (el: Element) => void;
  input: (el: HTMLInputElement, value: string) => void;
  waitFor: (assertion: () => void | Promise<void>, timeoutMs?: number) => Promise<void>;
};

export type StatusSource = WebServerOwnedStatus | Error;

export interface TransportControl {
  getSettings: () => AppSettings;
  getSavedDrafts: () => readonly AppSettings[];
  setStatus: (next: WebServerOwnedStatus) => void;
  queueStatus: (...next: StatusSource[]) => void;
}

export interface MountOptions {
  settings?: Partial<AppSettings>;
  status?: StatusSource;
  interfaces?: WebServerInterfaceInfo[];
  startWebServer?: (control: TransportControl) => boolean | Promise<boolean>;
  stopWebServer?: (control: TransportControl) => boolean | Promise<boolean>;
  openWebRemote?: () => void | Promise<void>;
}

export interface MountedTitlebar extends TransportControl {
  fake: FakeTransport;
  root: HTMLDivElement;
  modules: HarnessModules;
}

export const cleanups: Array<() => void> = [];

const defaultState = (overrides: Partial<WebServerOwnedStatus>): WebServerOwnedStatus["state"] => {
  if (overrides.owned) return "ownedRunning";
  return overrides.externalListening ? "externalListening" : "stopped";
};

export const status = (overrides: Partial<WebServerOwnedStatus> = {}): WebServerOwnedStatus => {
  const state = overrides.state ?? defaultState(overrides);
  const owned = overrides.owned ?? ["starting", "ownedRunning", "stopping"].includes(state);
  const externalListening = overrides.externalListening ?? state === "externalListening";
  const listening =
    overrides.listening ?? ["ownedRunning", "externalListening", "stopping"].includes(state);
  return {
    listening,
    owned,
    externalListening,
    openAllowed: overrides.openAllowed ?? state === "ownedRunning",
    bind: overrides.bind ?? "127.0.0.1",
    port: overrides.port ?? 8765,
    state,
    bindFailure: overrides.bindFailure ?? null,
  };
};

// The machine of the issue, trimmed to one physical and one virtual
// adapter: enough to exercise both chooser groups.
export const DEFAULT_INTERFACES: WebServerInterfaceInfo[] = [
  { address: "192.168.1.9", interfaceName: "Ethernet", isVirtual: false },
  { address: "100.121.138.61", interfaceName: "Tailscale", isVirtual: true },
];

export const ownedStatus = (overrides: Partial<WebServerOwnedStatus> = {}) =>
  status({ listening: true, owned: true, openAllowed: true, state: "ownedRunning", ...overrides });

export const externalStatus = (overrides: Partial<WebServerOwnedStatus> = {}) =>
  status({
    listening: true,
    owned: false,
    externalListening: true,
    openAllowed: false,
    state: "externalListening",
    ...overrides,
  });

export const stoppedStatus = (overrides: Partial<WebServerOwnedStatus> = {}) =>
  status({
    listening: false,
    owned: false,
    externalListening: false,
    openAllowed: false,
    state: "stopped",
    ...overrides,
  });

export const startingStatus = (overrides: Partial<WebServerOwnedStatus> = {}) =>
  status({
    listening: false,
    owned: true,
    externalListening: false,
    openAllowed: false,
    state: "starting",
    ...overrides,
  });

export const stoppingStatus = (overrides: Partial<WebServerOwnedStatus> = {}) =>
  status({
    listening: true,
    owned: true,
    externalListening: false,
    openAllowed: false,
    state: "stopping",
    ...overrides,
  });

export const deferred = <T>() => {
  let resolve: (value: T) => void = () => {};
  let reject: (reason?: unknown) => void = () => {};
  const promise = new Promise<T>((nextResolve, nextReject) => {
    resolve = nextResolve;
    reject = nextReject;
  });
  return { promise, resolve, reject };
};

export async function loadModules(): Promise<HarnessModules> {
  const [{ default: Titlebar }, testing, fakeTransport] = await Promise.all([
    import("./Titlebar"),
    import("../../shared/testing/ui-harness"),
    import("../../shared/testing/fake-transport"),
  ]);
  return {
    Titlebar,
    FakeTransport: fakeTransport.FakeTransport,
    baseSettings: testing.baseSettings,
    renderWithFakeTransport: testing.renderWithFakeTransport,
    click: testing.click,
    input: testing.input,
    waitFor: testing.waitFor,
  };
}

export async function mountTitlebar(options: MountOptions = {}): Promise<MountedTitlebar> {
  const modules = await loadModules();
  const fake = new modules.FakeTransport();
  let currentSettings = modules.baseSettings(options.settings);
  let currentStatus = options.status ?? stoppedStatus({ port: currentSettings.webServerPort });
  const statusQueue: StatusSource[] = [];
  const savedDrafts: AppSettings[] = [];

  const readStatus = () => {
    const next = statusQueue.shift() ?? currentStatus;
    if (next instanceof Error) throw next;
    currentStatus = next;
    return next;
  };

  const control: TransportControl = {
    getSettings: () => currentSettings,
    getSavedDrafts: () => savedDrafts,
    setStatus: (next) => {
      currentStatus = next;
    },
    queueStatus: (...next) => {
      statusQueue.push(...next);
    },
  };

  fake.onInvoke("get_settings", () => currentSettings);
  fake.onInvoke("save_settings_draft", ({ draft }) => {
    const next = { ...(draft as AppSettings) };
    savedDrafts.push(next);
    currentSettings = next;
  });
  fake.onInvoke("get_web_server_owned_status", readStatus);
  fake.onInvoke("start_web_server", () => options.startWebServer?.(control) ?? true);
  fake.onInvoke("stop_web_server", () => options.stopWebServer?.(control) ?? true);
  fake.onInvoke("open_web_remote", () => options.openWebRemote?.());
  fake.onInvoke("list_web_server_interfaces", () => options.interfaces ?? DEFAULT_INTERFACES);

  const rendered = modules.renderWithFakeTransport(
    () => createComponent(modules.Titlebar, {}),
    fake,
  );
  cleanups.push(rendered.cleanup);

  return { fake, root: rendered.root, modules, ...control };
}

export function byTestId<T extends Element = Element>(testId: string): T {
  const element = document.querySelector<T>(`[data-ac-testid="${testId}"]`);
  if (!element) throw new Error(`missing selector ${testId}`);
  return element;
}

export function maybeByTestId<T extends Element = Element>(testId: string): T | null {
  return document.querySelector<T>(`[data-ac-testid="${testId}"]`);
}

// Chooser rows all share one testid and are told apart by their address.
export const ADDR_SELECTOR = '[data-ac-testid="titlebar.webserver.addrOption"]';

export function maybeByAddr(address: string): HTMLButtonElement | null {
  return document.querySelector<HTMLButtonElement>(`${ADDR_SELECTOR}[data-addr="${address}"]`);
}

export function byAddr(address: string): HTMLButtonElement {
  const element = maybeByAddr(address);
  if (!element) throw new Error(`missing bind option ${address}`);
  return element;
}

// The popover binds Escape with `on:keydown` (a real element listener)
// rather than the delegated `onKeyDown`, so this has to bubble from the element
// the user is actually focused on.
export function pressEscape(el: Element): void {
  el.dispatchEvent(
    new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true }),
  );
}

export async function openWebServerMenu(mounted: MountedTitlebar): Promise<void> {
  mounted.modules.click(byTestId("titlebar.webserver.button"));
  await mounted.modules.waitFor(() => {
    expect(maybeByTestId("titlebar.webserver.menu")).toBeTruthy();
  });
}
