// @vitest-environment jsdom
import { createSignal } from "solid-js";
import { afterEach, describe, expect, it, vi } from "vitest";
import WebRemoteSettingsSection from "./WebRemoteSettingsSection";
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
  const promise = new Promise<T>((res) => {
    resolve = res;
  });
  return { promise, resolve };
}

function renderSection(init: {
  enabled?: boolean;
  bind?: string;
  port?: number;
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

  const [enabled, setEnabled] = createSignal(init.enabled ?? true);
  const [bind, setBind] = createSignal(init.bind ?? "127.0.0.1");
  const [port, setPort] = createSignal(init.port ?? 8765);
  const [running, setRunning] = createSignal(init.running ?? true);

  const rendered = renderWithFakeTransport(
    () => (
      <WebRemoteSettingsSection
        enabled={enabled()}
        bind={bind()}
        port={port()}
        running={running()}
        onEnabledChange={setEnabled}
        onRunningChange={setRunning}
      />
    ),
    fake,
  );
  activeCleanups.push(rendered.cleanup);

  const byId = <T extends Element = HTMLElement>(id: string) =>
    rendered.root.querySelector<T>(`[data-ac-testid="${id}"]`);
  const byLabel = (text: string) =>
    Array.from(rendered.root.querySelectorAll<HTMLButtonElement>("button")).find(
      (btn) => btn.textContent?.trim() === text,
    ) ?? null;

  return { fake, root: rendered.root, setEnabled, setBind, setPort, setRunning, byId, byLabel };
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
    expect(view.byId<HTMLButtonElement>("settings.webRemote.copyUrl")?.disabled).toBe(true);

    retryGate.resolve();
    await waitFor(() => {
      expect(view.byId("settings.webRemote.copyUrl")?.textContent).toBe("Copied");
    });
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

  it("normalizes bracketed IPv6 and rejects cleanly without transport", async () => {
    expect(localBrowserUrl("[::]", 8765)).toBe("http://[::1]:8765");
    expect(localBrowserUrl("[::1]", 8765)).toBe("http://[::1]:8765");
    expect(localBrowserUrl("[2001:db8::25]", 8765)).toBe("http://[2001:db8::25]:8765");

    const disconnected = createWebRemoteAPI(undefined);
    await expect(disconnected.getAccessInfo()).rejects.toThrow("Transport unavailable");
    await expect(disconnected.open()).rejects.toThrow("Transport unavailable");
    await expect(disconnected.copyUrl()).rejects.toThrow("Transport unavailable");
  });
});
