// @vitest-environment jsdom
import { createSignal } from "solid-js";
import { afterEach, describe, expect, it, vi } from "vitest";
import WebServerMenu from "./WebServerMenu";
import { FakeTransport } from "../../shared/testing/fake-transport";
import {
  baseSettings,
  click,
  renderWithFakeTransport,
  waitFor,
} from "../../shared/testing/ui-harness";
import type { AppSettings, WebServerOwnedStatus } from "../../shared/types";
import {
  createWebRemoteAPI,
  type WebRemoteTelegramSendResult,
} from "../../shared/web-remote";

type TelegramHandler = () =>
  | WebRemoteTelegramSendResult
  | Promise<WebRemoteTelegramSendResult>;

interface TelegramScenario {
  enabled?: boolean;
  serverState?: WebServerOwnedStatus["state"] | Error;
  onSend?: TelegramHandler;
}

const cleanups: Array<() => void> = [];

function createDeferred<T>() {
  let resolve!: (val: T) => void;
  let reject!: (err?: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

function ownedStatusOf(state: WebServerOwnedStatus["state"]): WebServerOwnedStatus {
  const active = state === "ownedRunning" || state === "stopping";
  return {
    listening: active || state === "externalListening",
    owned: active || state === "starting",
    externalListening: state === "externalListening",
    openAllowed: state === "ownedRunning",
    bind: "127.0.0.1",
    port: 8765,
    state,
    bindFailure: null,
  };
}

function setupTelegramMenu(scenario: TelegramScenario = {}) {
  const transport = new FakeTransport();
  let cfg: AppSettings = baseSettings({
    webServerEnabled: scenario.enabled ?? true,
    webServerBind: "127.0.0.1",
    webServerPort: 8765,
  });
  let currentStatus: WebServerOwnedStatus | Error =
    scenario.serverState instanceof Error
      ? scenario.serverState
      : ownedStatusOf(scenario.serverState ?? "ownedRunning");

  transport.onInvoke("get_settings", () => cfg);
  transport.onInvoke("save_settings_draft", ({ draft }) => {
    cfg = { ...(draft as AppSettings) };
  });
  transport.onInvoke("get_web_server_owned_status", () => {
    if (currentStatus instanceof Error) throw currentStatus;
    return currentStatus;
  });
  transport.onInvoke("list_web_server_interfaces", () => []);
  transport.onInvoke("get_web_remote_access_info", () => ({
    displayUrl: "http://127.0.0.1:8765",
    tailscaleState: "unavailable",
    serveCommand: null,
    serveRequiresLoopbackBind: false,
    bind: "127.0.0.1",
    port: 8765,
  }));
  transport.onInvoke("stop_web_server", () => {
    currentStatus = ownedStatusOf("stopped");
  });
  transport.onInvoke(
    "send_web_remote_url_to_telegram",
    () => scenario.onSend?.() ?? { sent: 1, failed: 0, skipped: 0 },
  );

  const [isOpen, setIsOpen] = createSignal(true);
  const view = renderWithFakeTransport(
    () => <WebServerMenu open={isOpen()} onOpenChange={setIsOpen} />,
    transport,
  );
  cleanups.push(view.cleanup);

  const find = <T extends HTMLElement = HTMLElement>(testId: string) =>
    view.root.querySelector<T>(`[data-ac-testid="${testId}"]`);

  const sendButton = () => find<HTMLButtonElement>("titlebar.webserver.sendTelegram")!;
  const statusEl = () => find("titlebar.webserver.telegramStatus");

  return {
    root: view.root,
    transport,
    setIsOpen,
    find,
    sendButton,
    statusEl,
    unmount: () => {
      const idx = cleanups.indexOf(view.cleanup);
      if (idx >= 0) cleanups.splice(idx, 1);
      view.cleanup();
    },
  };
}

async function waitUntilSettled(
  ctx: ReturnType<typeof setupTelegramMenu>,
  expectedStatus: string,
) {
  await waitFor(() => {
    expect(ctx.transport.callsFor("get_web_remote_access_info")).toHaveLength(1);
    expect(ctx.root.querySelector(".webserver-url")?.textContent).toContain(":8765");
    expect(ctx.root.querySelector(".webserver-status-row")?.textContent).toContain(
      expectedStatus,
    );
  });
}

async function flushMicrotasks() {
  await Promise.resolve();
  await Promise.resolve();
}

afterEach(() => {
  while (cleanups.length > 0) cleanups.pop()?.();
  document.body.innerHTML = "";
  vi.useRealTimers();
  vi.restoreAllMocks();
});

describe("WebServerMenu Send URL to Telegram", () => {
  it("renders below Copy URL with expected idle label", async () => {
    const ctx = setupTelegramMenu();
    await waitUntilSettled(ctx, "Running");

    const copyBtn = ctx.find<HTMLButtonElement>("titlebar.webserver.copyUrl")!;
    const sendBtn = ctx.sendButton();
    expect(sendBtn.disabled).toBe(false);
    const pos = copyBtn.compareDocumentPosition(sendBtn);
    expect(pos & Node.DOCUMENT_POSITION_FOLLOWING).not.toBe(0);
    expect(sendBtn.textContent).toContain("Send URL to Telegram");
    expect(ctx.statusEl()).toBeNull();
  });

  it.each<[string, TelegramScenario, string]>([
    ["stopped", { enabled: true, serverState: "stopped" }, "Stopped"],
    ["disabled", { enabled: false, serverState: "ownedRunning" }, "Running"],
    ["externalListening", { enabled: true, serverState: "externalListening" }, "Port in use"],
    ["starting", { enabled: true, serverState: "starting" }, "Starting"],
    ["stopping", { enabled: true, serverState: "stopping" }, "Stopping"],
    ["status error", { enabled: true, serverState: new Error("status failed") }, "Unknown"],
  ])("disables sending and invokes nothing when %s", async (_label, cfg, statusText) => {
    const ctx = setupTelegramMenu(cfg);
    await waitUntilSettled(ctx, statusText);

    const btn = ctx.sendButton();
    expect(btn.disabled).toBe(true);
    click(btn);
    await flushMicrotasks();
    expect(ctx.transport.callsFor("send_web_remote_url_to_telegram")).toHaveLength(0);
  });

  it("shows Sending… while pending and ignores duplicate clicks", async () => {
    const pending = createDeferred<WebRemoteTelegramSendResult>();
    const ctx = setupTelegramMenu({ onSend: () => pending.promise });
    await waitFor(() => expect(ctx.sendButton().disabled).toBe(false));

    click(ctx.sendButton());
    expect(ctx.sendButton().disabled).toBe(true);
    expect(ctx.sendButton().textContent).toContain("Sending…");

    click(ctx.sendButton());
    expect(ctx.transport.callsFor("send_web_remote_url_to_telegram")).toHaveLength(1);

    pending.resolve({ sent: 1, failed: 0, skipped: 0 });
    await waitFor(() => expect(ctx.sendButton().disabled).toBe(false));
    expect(ctx.sendButton().textContent).toContain("Send URL to Telegram");
  });

  it("formats success counts with .ok tone and auto-clears after 3000 ms", async () => {
    const results: Array<[WebRemoteTelegramSendResult, string]> = [
      [{ sent: 1, failed: 0, skipped: 0 }, "Sent to 1 Telegram bot."],
      [
        { sent: 2, failed: 0, skipped: 1 },
        "Sent to 2 Telegram bots (1 incomplete skipped).",
      ],
    ];
    let step = 0;
    const ctx = setupTelegramMenu({ onSend: () => results[step++]![0] });
    await waitFor(() => expect(ctx.sendButton().disabled).toBe(false));

    vi.useFakeTimers();
    for (const [, expectedText] of results) {
      click(ctx.sendButton());
      await vi.advanceTimersByTimeAsync(0);

      const banner = ctx.statusEl()!;
      expect(banner.getAttribute("role")).toBe("status");
      expect(banner.classList.contains("webserver-telegram-status")).toBe(true);
      expect(banner.classList.contains("ok")).toBe(true);
      expect(banner.textContent).toBe(expectedText);

      await vi.advanceTimersByTimeAsync(2999);
      expect(ctx.statusEl()).not.toBeNull();
      await vi.advanceTimersByTimeAsync(1);
      expect(ctx.statusEl()).toBeNull();
      expect(vi.getTimerCount()).toBe(0);
    }
  });

  it("keeps partial failures and errors past 3000 ms and clears on retry", async () => {
    const retryGate = createDeferred<WebRemoteTelegramSendResult>();
    const sequence: TelegramHandler[] = [
      () => ({ sent: 1, failed: 1, skipped: 0 }),
      () => ({ sent: 1, failed: 2, skipped: 1 }),
      () => Promise.reject(new Error("Telegram send failed: timeout")),
      () => retryGate.promise,
    ];
    let idx = 0;
    const ctx = setupTelegramMenu({ onSend: () => sequence[idx++]!() });
    await waitFor(() => expect(ctx.sendButton().disabled).toBe(false));

    vi.useFakeTimers();
    const expectedErrors = [
      "Sent to 1 of 2 bots (1 failed).",
      "Sent to 1 of 3 bots (2 failed, 1 incomplete).",
      "Telegram send failed: timeout",
    ];
    for (const expectedText of expectedErrors) {
      click(ctx.sendButton());
      await vi.advanceTimersByTimeAsync(0);
      const banner = ctx.statusEl()!;
      expect(banner.classList.contains("err")).toBe(true);
      expect(banner.textContent).toBe(expectedText);
      await vi.advanceTimersByTimeAsync(5000);
      expect(ctx.statusEl()?.textContent).toBe(expectedText);
    }

    click(ctx.sendButton());
    expect(ctx.statusEl()).toBeNull();
    expect(ctx.sendButton().textContent).toContain("Sending…");

    retryGate.resolve({ sent: 1, failed: 0, skipped: 0 });
    await vi.advanceTimersByTimeAsync(0);
    expect(ctx.statusEl()?.classList.contains("ok")).toBe(true);
    expect(ctx.statusEl()?.textContent).toBe("Sent to 1 Telegram bot.");

    ctx.unmount();
    expect(vi.getTimerCount()).toBe(0);
  });

  it("drops late resolve and reject after menu close with zero leaked timers", async () => {
    const resolveGate = createDeferred<WebRemoteTelegramSendResult>();
    const rejectGate = createDeferred<WebRemoteTelegramSendResult>();
    let attempt = 0;
    const ctx = setupTelegramMenu({
      onSend: () => (attempt++ === 0 ? resolveGate.promise : rejectGate.promise),
    });
    await waitFor(() => expect(ctx.sendButton().disabled).toBe(false));

    vi.useFakeTimers();
    click(ctx.sendButton());
    ctx.setIsOpen(false);
    resolveGate.resolve({ sent: 1, failed: 0, skipped: 0 });
    await flushMicrotasks();
    expect(vi.getTimerCount()).toBe(0);

    ctx.setIsOpen(true);
    expect(ctx.statusEl()).toBeNull();
    expect(ctx.sendButton().textContent).toContain("Send URL to Telegram");

    click(ctx.sendButton());
    ctx.setIsOpen(false);
    rejectGate.reject(new Error("late failure"));
    await flushMicrotasks();
    expect(vi.getTimerCount()).toBe(0);

    ctx.setIsOpen(true);
    expect(ctx.statusEl()).toBeNull();
    expect(ctx.sendButton().textContent).toContain("Send URL to Telegram");
  });

  it.each(["resolve", "reject"] as const)(
    "drops late %s when server stops mid-request while mounted",
    async (outcome) => {
      const pending = createDeferred<WebRemoteTelegramSendResult>();
      const ctx = setupTelegramMenu({ onSend: () => pending.promise });
      await waitUntilSettled(ctx, "Running");
      const mountedBtn = ctx.sendButton();

      click(mountedBtn);
      expect(mountedBtn.textContent).toContain("Sending…");

      click(ctx.find<HTMLButtonElement>("titlebar.webserver.toggle")!);
      await waitFor(() => {
        expect(ctx.transport.callsFor("stop_web_server")).toHaveLength(1);
        expect(ctx.root.querySelector(".webserver-status-row")?.textContent).toContain(
          "Stopped",
        );
        expect(ctx.sendButton().textContent).toContain("Send URL to Telegram");
      });

      vi.useFakeTimers();
      if (outcome === "resolve") {
        pending.resolve({ sent: 1, failed: 0, skipped: 0 });
      } else {
        pending.reject(new Error("late stop failure"));
      }
      await flushMicrotasks();
      expect(ctx.sendButton()).toBe(mountedBtn);
      expect(ctx.statusEl()).toBeNull();
      expect(mountedBtn.disabled).toBe(true);
      expect(vi.getTimerCount()).toBe(0);
    },
  );

  it("rejects with Transport unavailable when transport is undefined", async () => {
    await expect(
      createWebRemoteAPI(undefined).sendUrlToTelegram(),
    ).rejects.toThrow("Transport unavailable");
  });
});
