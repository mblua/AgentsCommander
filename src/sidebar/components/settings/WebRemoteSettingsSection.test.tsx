// @vitest-environment jsdom
import { createSignal } from "solid-js";
import { createStore } from "solid-js/store";
import { afterEach, describe, expect, it, vi } from "vitest";
import WebRemoteSettingsSection, {
  type WebRemoteSettingsData,
} from "./WebRemoteSettingsSection";
import {
  createWebRemoteAPI,
  localBrowserUrl,
  type WebRemoteAccessInfo,
} from "../../../shared/web-remote";
import { FakeTransport } from "../../../shared/testing/fake-transport";
import { click, renderWithFakeTransport, waitFor } from "../../../shared/testing/ui-harness";

const TAILNET_HOST = "dev-box-1.tail0000.ts.net";
const activeCleanups: Array<() => void> = [];

function pendingBox<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

function renderSection(init: {
  enabled?: boolean;
  bind?: string;
  port?: number;
  sendUrlToTelegramOnStart?: boolean;
  running?: boolean;
  access?: () => WebRemoteAccessInfo | Promise<WebRemoteAccessInfo>;
  copyUrl?: () => void | Promise<void>;
} = {}) {
  const fake = new FakeTransport();
  fake.onInvoke("get_web_remote_access_info", () =>
    init.access
      ? init.access()
      : {
          displayUrl: `https://${TAILNET_HOST}`,
          tailscaleState: "serveActive",
          serveCommand: null,
          serveRequiresLoopbackBind: false,
          bind: "127.0.0.1",
          port: 8765,
        },
  );
  fake.onInvoke("open_web_remote", () => undefined);
  fake.onInvoke("copy_web_remote_url", () => init.copyUrl?.());
  fake.onInvoke("get_web_server_status", () => running());
  fake.onInvoke("start_web_server", () => true);
  fake.onInvoke("stop_web_server", () => true);

  const initialData: WebRemoteSettingsData = {
    webServerEnabled: init.enabled ?? true,
    webServerBind: init.bind ?? "127.0.0.1",
    webServerPort: init.port ?? 8765,
  };
  if (init.sendUrlToTelegramOnStart !== undefined) {
    initialData.webServerSendUrlToTelegramOnStart = init.sendUrlToTelegramOnStart;
  }
  const [data, setData] = createStore<WebRemoteSettingsData>(initialData);
  const [running, setRunning] = createSignal(init.running ?? true);
  const onFieldChange = vi.fn(
    <K extends "webServerEnabled" | "webServerSendUrlToTelegramOnStart">(
      key: K,
      value: boolean,
    ) => {
      setData(key, value);
    },
  );

  const rendered = renderWithFakeTransport(
    () => (
      <WebRemoteSettingsSection
        data={data}
        running={running()}
        onFieldChange={onFieldChange}
        onRunningChange={setRunning}
      />
    ),
    fake,
  );
  activeCleanups.push(rendered.cleanup);

  const setEnabled = (value: boolean) => setData("webServerEnabled", value);
  const setBind = (value: string) => setData("webServerBind", value);
  const setPort = (value: number) => setData("webServerPort", value);

  const byId = <T extends Element = HTMLElement>(id: string) =>
    rendered.root.querySelector<T>(`[data-ac-testid="${id}"]`);
  const byLabel = (text: string) =>
    Array.from(rendered.root.querySelectorAll<HTMLButtonElement>("button")).find(
      (btn) => btn.textContent?.trim() === text,
    ) ?? null;

  return {
    fake,
    root: rendered.root,
    data,
    onFieldChange,
    setEnabled,
    setBind,
    setPort,
    setRunning,
    byId,
    byLabel,
  };
}

afterEach(() => {
  while (activeCleanups.length > 0) activeCleanups.pop()?.();
  document.body.innerHTML = "";
  vi.useRealTimers();
});

describe("WebRemoteSettingsSection", () => {
  it("skips probe when disabled and agrees on URL, Open, Copy URL, and warning", async () => {
    const view = renderSection({ enabled: false, running: true });
    await Promise.resolve();
    expect(view.fake.callsFor("get_web_remote_access_info")).toHaveLength(0);
    expect(view.byId("settings.webRemote.url")).toBeNull();

    view.setEnabled(true);
    await waitFor(() => {
      expect(view.byId("settings.webRemote.url")?.textContent).toBe(`https://${TAILNET_HOST}`);
    });
    expect(view.root.textContent).not.toContain("remoteToken");
    expect(view.byId("settings.webRemote.tokenWarning")?.textContent).toBe(
      "Copied URL includes your access token — treat it like a password.",
    );

    click(view.byLabel("Open in Browser")!);
    await waitFor(() => expect(view.fake.callsFor("open_web_remote")).toHaveLength(1));

    vi.useFakeTimers();
    click(view.byId("settings.webRemote.copyUrl")!);
    await vi.advanceTimersByTimeAsync(0);
    expect(view.fake.callsFor("copy_web_remote_url")).toHaveLength(1);
    expect(view.byId("settings.webRemote.copyUrl")?.textContent).toBe("Copied");

    await vi.advanceTimersByTimeAsync(1500);
    expect(view.byId("settings.webRemote.copyUrl")?.textContent).toBe("Copy URL");
  });

  it("disables Open and Copy URL when stopped", async () => {
    const view = renderSection({ enabled: true, running: false });
    await waitFor(() => expect(view.byId("settings.webRemote.copyUrl")).toBeTruthy());

    const openBtn = view.byLabel("Open in Browser")!;
    const copyBtn = view.byId<HTMLButtonElement>("settings.webRemote.copyUrl")!;
    expect(openBtn.disabled).toBe(true);
    expect(copyBtn.disabled).toBe(true);

    click(openBtn);
    click(copyBtn);
    expect(view.fake.callsFor("open_web_remote")).toHaveLength(0);
    expect(view.fake.callsFor("copy_web_remote_url")).toHaveLength(0);
  });

  it("surfaces copyError on failure and clears it on the next Copy URL click", async () => {
    const retryGate = pendingBox<void>();
    let attempt = 0;
    const view = renderSection({
      enabled: true,
      running: true,
      copyUrl: () => {
        attempt += 1;
        if (attempt === 1) return Promise.reject(new Error("Clipboard backend unavailable"));
        return retryGate.promise;
      },
    });
    await waitFor(() => expect(view.byId("settings.webRemote.copyUrl")).toBeTruthy());

    click(view.byId("settings.webRemote.copyUrl")!);
    await waitFor(() => {
      expect(view.byId("settings.webRemote.copyError")?.textContent).toContain(
        "Clipboard backend unavailable",
      );
    });

    click(view.byId("settings.webRemote.copyUrl")!);
    expect(view.byId("settings.webRemote.copyError")).toBeNull();
    expect(view.byId("settings.webRemote.copyUrl")?.textContent).toBe("Copy URL");
    expect(view.byId<HTMLButtonElement>("settings.webRemote.copyUrl")?.disabled).toBe(true);

    retryGate.resolve();
    await waitFor(() => {
      expect(view.byId("settings.webRemote.copyUrl")?.textContent).toBe("Copied");
    });
  });

  it("ignores copy failure after disable and clears Copied timer on repeat click", async () => {
    const firstGate = pendingBox<void>();
    let copyRun = 0;
    const disabledView = renderSection({
      enabled: true,
      running: true,
      copyUrl: () => firstGate.promise,
    });
    await waitFor(() => expect(disabledView.byId("settings.webRemote.copyUrl")).toBeTruthy());

    click(disabledView.byId("settings.webRemote.copyUrl")!);
    await waitFor(() => expect(disabledView.fake.callsFor("copy_web_remote_url")).toHaveLength(1));
    disabledView.setEnabled(false);
    firstGate.reject(new Error("late failure while hidden"));
    await Promise.resolve();
    await Promise.resolve();

    disabledView.setEnabled(true);
    await waitFor(() => expect(disabledView.byId("settings.webRemote.copyUrl")).toBeTruthy());
    expect(disabledView.byId("settings.webRemote.copyError")).toBeNull();
    activeCleanups.pop()?.();

    const secondGate = pendingBox<void>();
    const repeatView = renderSection({
      enabled: true,
      running: true,
      copyUrl: () => {
        copyRun += 1;
        return copyRun === 1 ? Promise.resolve() : secondGate.promise;
      },
    });
    await waitFor(() => expect(repeatView.byId("settings.webRemote.copyUrl")).toBeTruthy());

    vi.useFakeTimers();
    click(repeatView.byId("settings.webRemote.copyUrl")!);
    await vi.advanceTimersByTimeAsync(0);
    expect(repeatView.byId("settings.webRemote.copyUrl")?.textContent).toBe("Copied");
    expect(vi.getTimerCount()).toBe(1);

    click(repeatView.byId("settings.webRemote.copyUrl")!);
    expect(repeatView.byId("settings.webRemote.copyUrl")?.textContent).toBe("Copy URL");
    expect(vi.getTimerCount()).toBe(0);

    secondGate.reject(new Error("repeat settings copy failed"));
    await vi.advanceTimersByTimeAsync(0);
    expect(repeatView.byId("settings.webRemote.copyError")?.textContent).toContain(
      "repeat settings copy failed",
    );
    expect(repeatView.byId("settings.webRemote.copyUrl")?.textContent).toBe("Copy URL");
    expect(vi.getTimerCount()).toBe(0);
  });

  it("drops stale accessInfo on (bind, port) change and renders needsServe cmd", async () => {
    const secondProbe = pendingBox<WebRemoteAccessInfo>();
    let count = 0;
    const view = renderSection({
      enabled: true,
      bind: "127.0.0.1",
      port: 8765,
      running: true,
      access: () => {
        count += 1;
        if (count === 1) {
          return Promise.resolve({
            displayUrl: `https://${TAILNET_HOST}`,
            tailscaleState: "serveActive",
            serveCommand: null,
            serveRequiresLoopbackBind: false,
            bind: "127.0.0.1",
            port: 8765,
          });
        }
        return secondProbe.promise;
      },
    });

    await waitFor(() => {
      expect(view.byId("settings.webRemote.url")?.textContent).toBe(`https://${TAILNET_HOST}`);
    });

    view.setPort(9877);
    await waitFor(() => {
      expect(view.byId("settings.webRemote.url")?.textContent).toBe("http://127.0.0.1:9877");
    });

    secondProbe.resolve({
      displayUrl: "http://127.0.0.1:9877",
      tailscaleState: "needsServe",
      serveCommand: "tailscale serve --bg 9877",
      serveRequiresLoopbackBind: true,
      bind: "127.0.0.1",
      port: 9877,
    });
    await waitFor(() => {
      expect(view.byId("settings.webRemote.tailscaleCommand")?.textContent).toBe(
        "tailscale serve --bg 9877",
      );
    });
    expect(view.root.textContent).toContain("Switch bind to Localhost only (127.0.0.1) first.");
  });

  it("drops stale accessInfo when bind changes with the same port", async () => {
    const afterBind = pendingBox<WebRemoteAccessInfo>();
    let probes = 0;
    const view = renderSection({
      enabled: true,
      bind: "127.0.0.1",
      port: 8765,
      running: true,
      access: () => {
        probes += 1;
        if (probes === 1) {
          return Promise.resolve({
            displayUrl: `https://${TAILNET_HOST}`,
            tailscaleState: "serveActive",
            serveCommand: null,
            serveRequiresLoopbackBind: false,
            bind: "127.0.0.1",
            port: 8765,
          });
        }
        return afterBind.promise;
      },
    });
    await waitFor(() => {
      expect(view.byId("settings.webRemote.url")?.textContent).toBe(`https://${TAILNET_HOST}`);
    });

    view.setBind("192.168.1.50");
    await waitFor(() => {
      expect(view.byId("settings.webRemote.url")?.textContent).toBe("http://192.168.1.50:8765");
    });
  });

  it("keeps the newer probe when an earlier Settings probe resolves late", async () => {
    const slowFirst = pendingBox<WebRemoteAccessInfo>();
    let probes = 0;
    const view = renderSection({
      enabled: true,
      bind: "127.0.0.1",
      port: 8765,
      running: false,
      access: () => {
        probes += 1;
        if (probes === 1) return slowFirst.promise;
        return Promise.resolve({
          displayUrl: `https://${TAILNET_HOST}`,
          tailscaleState: "serveActive",
          serveCommand: null,
          serveRequiresLoopbackBind: false,
          bind: "127.0.0.1",
          port: 8765,
        });
      },
    });
    await waitFor(() => expect(probes).toBe(1));

    view.setRunning(true);
    await waitFor(() => {
      expect(view.byId("settings.webRemote.url")?.textContent).toBe(`https://${TAILNET_HOST}`);
    });

    slowFirst.resolve({
      displayUrl: "http://127.0.0.1:8765",
      tailscaleState: "unavailable",
      serveCommand: null,
      serveRequiresLoopbackBind: false,
      bind: "127.0.0.1",
      port: 8765,
    });
    await Promise.resolve();
    await Promise.resolve();
    expect(view.byId("settings.webRemote.url")?.textContent).toBe(`https://${TAILNET_HOST}`);
  });

  it("normalizes bracketed IPv6 and rejects cleanly without transport", async () => {
    expect(localBrowserUrl("[::]", 8765)).toBe("http://[::1]:8765");
    expect(localBrowserUrl("[::1]", 8765)).toBe("http://[::1]:8765");
    expect(localBrowserUrl("[2001:db8::25]", 8765)).toBe("http://[2001:db8::25]:8765");

    const disconnected = createWebRemoteAPI(undefined);
    await expect(disconnected.getAccessInfo()).rejects.toThrow("Transport unavailable");
    await expect(disconnected.open()).rejects.toThrow("Transport unavailable");
    await expect(disconnected.copyUrl()).rejects.toThrow("Transport unavailable");
  });

  it.each([
    [undefined, true],
    [true, true],
    [false, false],
  ] as const)(
    "renders Telegram-on-start checkbox for setting=%s as checked=%s",
    (setting, expectedChecked) => {
      const view = renderSection({
        enabled: false,
        running: false,
        sendUrlToTelegramOnStart: setting,
      });
      const box = view.byId<HTMLInputElement>(
        "settings.general.webServerSendUrlToTelegramOnStart",
      )!;
      expect(box).toBeTruthy();
      expect(box.checked).toBe(expectedChecked);
      const label = box.closest("label");
      expect(label?.getAttribute("data-ac-setting")).toBe(
        "webServerSendUrlToTelegramOnStart",
      );
      expect(label?.textContent).toBe("Send URL access to Telegram on start");
    },
  );

  it("toggles Telegram-on-start while server is disabled without probing", async () => {
    const view = renderSection({ enabled: false, running: false });
    const telegramBox = view.byId<HTMLInputElement>(
      "settings.general.webServerSendUrlToTelegramOnStart",
    )!;
    const enableBox = view.root.querySelector<HTMLInputElement>(
      'label[data-ac-setting="webServerEnabled"] input[type="checkbox"]',
    )!;

    expect(telegramBox.checked).toBe(true);
    telegramBox.click();
    expect(view.onFieldChange).toHaveBeenLastCalledWith(
      "webServerSendUrlToTelegramOnStart",
      false,
    );
    expect(telegramBox.checked).toBe(false);
    expect(view.data.webServerSendUrlToTelegramOnStart).toBe(false);

    telegramBox.click();
    expect(view.onFieldChange).toHaveBeenLastCalledWith(
      "webServerSendUrlToTelegramOnStart",
      true,
    );
    expect(telegramBox.checked).toBe(true);
    await Promise.resolve();
    expect(view.fake.callsFor("get_web_remote_access_info")).toHaveLength(0);

    enableBox.click();
    expect(view.onFieldChange).toHaveBeenLastCalledWith("webServerEnabled", true);
  });
});
