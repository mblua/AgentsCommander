// @vitest-environment jsdom
import { createSignal } from "solid-js";
import { afterEach, describe, expect, it, vi } from "vitest";
import WebServerMenu from "./WebServerMenu";
import { FakeTransport } from "../../shared/testing/fake-transport";
import {
  baseSettings,
  click,
  input,
  renderWithFakeTransport,
  waitFor,
} from "../../shared/testing/ui-harness";
import type { AppSettings, WebServerOwnedStatus } from "../../shared/types";
import type { WebRemoteAccessInfo } from "../../shared/web-remote";

type AccessHandler = () => WebRemoteAccessInfo | Promise<WebRemoteAccessInfo>;

interface MenuFixtureOptions {
  settings?: Partial<AppSettings>;
  status?: WebServerOwnedStatus | Error;
  access?: AccessHandler;
  copyUrl?: () => void | Promise<void>;
  openRemote?: () => void | Promise<void>;
  initialOpen?: boolean;
}

const DNS_HOST = "dev-box-1.tail0000.ts.net";
const disposes: Array<() => void> = [];

function makeGate<T>() {
  let done!: (value: T) => void;
  let fail!: (reason?: unknown) => void;
  const promise = new Promise<T>((resolve, reject) => {
    done = resolve;
    fail = reject;
  });
  return { promise, done, fail };
}

function accessPayload(
  overrides: Partial<WebRemoteAccessInfo> = {},
): WebRemoteAccessInfo {
  return {
    displayUrl: `https://${DNS_HOST}`,
    tailscaleState: "serveActive",
    serveCommand: null,
    serveRequiresLoopbackBind: false,
    bind: "127.0.0.1",
    port: 8765,
    ...overrides,
  };
}

function makeStatus(
  state: WebServerOwnedStatus["state"],
  overrides: Partial<WebServerOwnedStatus> = {},
): WebServerOwnedStatus {
  return {
    listening: state === "ownedRunning" || state === "externalListening" || state === "stopping",
    owned: state === "starting" || state === "ownedRunning" || state === "stopping",
    externalListening: state === "externalListening",
    openAllowed: state === "ownedRunning",
    bind: "127.0.0.1",
    port: 8765,
    state,
    bindFailure: null,
    ...overrides,
  };
}

function mountMenu(opts: MenuFixtureOptions = {}) {
  const fake = new FakeTransport();
  let current = baseSettings(opts.settings);
  const st =
    opts.status ??
    makeStatus("stopped", { bind: current.webServerBind, port: current.webServerPort });

  fake.onInvoke("get_settings", () => current);
  fake.onInvoke("save_settings_draft", ({ draft }) => {
    current = { ...(draft as AppSettings) };
  });
  fake.onInvoke("get_web_server_owned_status", () => {
    if (st instanceof Error) throw st;
    return st;
  });
  fake.onInvoke("list_web_server_interfaces", () => []);
  fake.onInvoke("open_web_remote", () => opts.openRemote?.());
  fake.onInvoke("copy_web_remote_url", () => opts.copyUrl?.());
  fake.onInvoke(
    "get_web_remote_access_info",
    () =>
      opts.access?.() ??
      accessPayload({
        displayUrl: `http://${current.webServerBind}:${current.webServerPort}`,
        tailscaleState: "unavailable",
        bind: current.webServerBind,
        port: current.webServerPort,
      }),
  );

  const [open, setOpen] = createSignal(opts.initialOpen ?? false);
  const rendered = renderWithFakeTransport(
    () => <WebServerMenu open={open()} onOpenChange={setOpen} />,
    fake,
  );
  disposes.push(rendered.cleanup);

  const q = <T extends Element = HTMLElement>(id: string) =>
    rendered.root.querySelector<T>(`[data-ac-testid="${id}"]`);

  return { fake, root: rendered.root, open, setOpen, q };
}

afterEach(() => {
  while (disposes.length > 0) disposes.pop()?.();
  document.body.innerHTML = "";
  vi.useRealTimers();
  vi.restoreAllMocks();
});

describe("WebServerMenu Tailscale URL, Copy URL, and Serve hint", () => {
  it("never probes while closed and displays all three Tailscale states", async () => {
    const m = mountMenu({
      settings: { webServerEnabled: true, webServerBind: "127.0.0.1", webServerPort: 8765 },
      status: makeStatus("stopped"),
      access: () => accessPayload(),
    });

    await waitFor(() => {
      expect(m.fake.callsFor("get_settings")).toHaveLength(1);
    });
    expect(m.fake.callsFor("get_web_remote_access_info")).toHaveLength(0);

    m.setOpen(true);
    await waitFor(() => {
      expect(m.root.querySelector(".webserver-url")?.textContent).toBe(`https://${DNS_HOST}`);
    });
    expect(m.fake.callsFor("get_web_remote_access_info")).toHaveLength(1);
    expect(m.q("titlebar.webserver.tailscaleBadge")?.textContent).toBe(
      "Via Tailscale Serve (HTTPS)",
    );
    expect(m.q("titlebar.webserver.tailscaleHint")).toBeNull();
    expect(m.root.textContent).not.toContain("Localhost only. Not reachable from other devices.");
    expect(m.root.textContent).not.toContain("remoteToken");
    disposes.pop()?.();

    const direct = mountMenu({
      settings: { webServerEnabled: true, webServerBind: "0.0.0.0", webServerPort: 8765 },
      status: makeStatus("ownedRunning", { bind: "0.0.0.0" }),
      access: () =>
        accessPayload({
          displayUrl: `http://${DNS_HOST}:8765`,
          tailscaleState: "directReachable",
          bind: "0.0.0.0",
        }),
    });
    direct.setOpen(true);
    await waitFor(() => {
      expect(direct.root.querySelector(".webserver-url")?.textContent).toBe(
        `http://${DNS_HOST}:8765`,
      );
    });
    expect(direct.q("titlebar.webserver.tailscaleBadge")?.textContent).toBe(
      "Via Tailscale (HTTP)",
    );
    expect(direct.q("titlebar.webserver.tailscaleHint")).toBeNull();
    expect(direct.root.textContent).not.toContain("remoteToken");
    disposes.pop()?.();

    const offline = mountMenu({
      settings: { webServerEnabled: false, webServerBind: "127.0.0.1", webServerPort: 8765 },
      status: makeStatus("stopped"),
    });
    offline.setOpen(true);
    await waitFor(() => {
      expect(offline.root.querySelector(".webserver-url")?.textContent).toBe(
        "http://127.0.0.1:8765",
      );
      expect(offline.q("titlebar.webserver.tailscaleDiscreetTip")?.textContent).toContain(
        "Tailscale Serve",
      );
    });
    expect(offline.root.textContent).toContain("Localhost only. Not reachable from other devices.");
  });

  it("orders overlapping probes, keeps probes during clicks, and degrades silently", async () => {
    const slowFirst = makeGate<WebRemoteAccessInfo>();
    let probeIndex = 0;
    const m = mountMenu({
      settings: { webServerEnabled: true, webServerBind: "127.0.0.1", webServerPort: 8765 },
      status: makeStatus("ownedRunning"),
      access: () => {
        probeIndex += 1;
        if (probeIndex === 1) return slowFirst.promise;
        return Promise.resolve(accessPayload());
      },
    });

    await waitFor(() => expect(m.fake.callsFor("get_settings")).toHaveLength(1));
    m.setOpen(true);
    await waitFor(() => expect(probeIndex).toBe(1));
    expect(m.root.querySelector(".webserver-url")?.textContent).toBe("http://127.0.0.1:8765");

    m.setOpen(false);
    m.setOpen(true);
    await waitFor(() => {
      expect(m.root.querySelector(".webserver-url")?.textContent).toBe(`https://${DNS_HOST}`);
    });

    slowFirst.done(
      accessPayload({
        displayUrl: "http://127.0.0.1:8765",
        tailscaleState: "unavailable",
      }),
    );
    await Promise.resolve();
    await Promise.resolve();
    expect(m.root.querySelector(".webserver-url")?.textContent).toBe(`https://${DNS_HOST}`);
    disposes.pop()?.();

    const inFlight = makeGate<WebRemoteAccessInfo>();
    const duringClick = mountMenu({
      settings: { webServerEnabled: true, webServerBind: "127.0.0.1", webServerPort: 8765 },
      status: makeStatus("ownedRunning"),
      access: () => inFlight.promise,
    });
    duringClick.setOpen(true);
    await waitFor(() => {
      expect(duringClick.fake.callsFor("get_web_remote_access_info")).toHaveLength(1);
      expect(duringClick.q<HTMLButtonElement>("titlebar.webserver.open")?.disabled).toBe(false);
    });

    click(duringClick.q("titlebar.webserver.open")!);
    await waitFor(() => {
      expect(duringClick.fake.callsFor("open_web_remote")).toHaveLength(1);
      expect(duringClick.q<HTMLButtonElement>("titlebar.webserver.copyUrl")?.disabled).toBe(false);
    });
    click(duringClick.q("titlebar.webserver.copyUrl")!);
    await waitFor(() => expect(duringClick.fake.callsFor("copy_web_remote_url")).toHaveLength(1));

    inFlight.done(accessPayload());
    await waitFor(() => {
      expect(duringClick.root.querySelector(".webserver-url")?.textContent).toBe(
        `https://${DNS_HOST}`,
      );
    });
    disposes.pop()?.();

    const failing = mountMenu({
      settings: { webServerEnabled: true, webServerBind: "127.0.0.1", webServerPort: 8765 },
      status: makeStatus("ownedRunning"),
      access: () => Promise.reject(new Error("tailscale probe error")),
    });
    failing.setOpen(true);
    await waitFor(() => {
      expect(failing.fake.callsFor("get_web_remote_access_info")).toHaveLength(1);
    });
    await Promise.resolve();
    expect(failing.root.querySelector(".webserver-url")?.textContent).toBe("http://127.0.0.1:8765");
    expect(failing.q("titlebar.webserver.error")).toBeNull();
  });

  it("gates Copy URL, shows Copied/warning/errors, and ignores post-close resolve", async () => {
    const m = mountMenu({
      settings: { webServerEnabled: true },
      status: makeStatus("ownedRunning"),
      access: () => accessPayload(),
    });
    m.setOpen(true);
    await waitFor(() => {
      expect(m.q<HTMLButtonElement>("titlebar.webserver.copyUrl")?.disabled).toBe(false);
    });

    expect(m.q("titlebar.webserver.tokenWarning")?.textContent).toBe(
      "Copied URL includes your access token — treat it like a password.",
    );

    vi.useFakeTimers();
    click(m.q("titlebar.webserver.copyUrl")!);
    await vi.advanceTimersByTimeAsync(0);
    expect(m.fake.callsFor("copy_web_remote_url")).toHaveLength(1);
    expect(m.q("titlebar.webserver.copyUrl")?.textContent).toContain("Copied");
    expect(vi.getTimerCount()).toBe(1);

    m.setOpen(false);
    expect(vi.getTimerCount()).toBe(0);
    m.setOpen(true);
    expect(m.q("titlebar.webserver.copyUrl")?.textContent).toContain("Copy URL");
    expect(m.q("titlebar.webserver.copyUrl")?.textContent).not.toContain("Copied");

    click(m.q("titlebar.webserver.copyUrl")!);
    await vi.advanceTimersByTimeAsync(0);
    expect(m.q("titlebar.webserver.copyUrl")?.textContent).toContain("Copied");
    await vi.advanceTimersByTimeAsync(1500);
    expect(m.q("titlebar.webserver.copyUrl")?.textContent).toContain("Copy URL");
    vi.useRealTimers();
    disposes.pop()?.();

    const copyGate = makeGate<void>();
    const closedRace = mountMenu({
      settings: { webServerEnabled: true },
      status: makeStatus("ownedRunning"),
      copyUrl: () => copyGate.promise,
    });
    closedRace.setOpen(true);
    await waitFor(() => {
      expect(closedRace.q<HTMLButtonElement>("titlebar.webserver.copyUrl")?.disabled).toBe(false);
    });
    vi.useFakeTimers();
    click(closedRace.q("titlebar.webserver.copyUrl")!);
    await vi.advanceTimersByTimeAsync(0);
    expect(closedRace.fake.callsFor("copy_web_remote_url")).toHaveLength(1);
    expect(closedRace.q("titlebar.webserver.copyUrl")?.textContent).toContain("Copy URL");
    expect(closedRace.q("titlebar.webserver.copyUrl")?.textContent).not.toContain("Copied");
    closedRace.setOpen(false);
    copyGate.done();
    await Promise.resolve();
    await Promise.resolve();
    expect(vi.getTimerCount()).toBe(0);
    closedRace.setOpen(true);
    expect(closedRace.q("titlebar.webserver.copyUrl")?.textContent).toContain("Copy URL");
    expect(closedRace.q("titlebar.webserver.copyUrl")?.textContent).not.toContain("Copied");
    vi.useRealTimers();
    disposes.pop()?.();

    const negativeCases: Array<[string, MenuFixtureOptions]> = [
      ["stopped", { settings: { webServerEnabled: true }, status: makeStatus("stopped") }],
      ["disabled", { settings: { webServerEnabled: false }, status: makeStatus("ownedRunning") }],
      ["external", {
        settings: { webServerEnabled: true },
        status: makeStatus("externalListening"),
      }],
      ["starting", { settings: { webServerEnabled: true }, status: makeStatus("starting") }],
      ["stopping", { settings: { webServerEnabled: true }, status: makeStatus("stopping") }],
      ["unavailable", { settings: { webServerEnabled: true }, status: new Error("down") }],
    ];

    for (const [, opts] of negativeCases) {
      const blocked = mountMenu(opts);
      blocked.setOpen(true);
      await waitFor(() => {
        expect(blocked.fake.callsFor("get_settings")).toHaveLength(1);
        expect(blocked.fake.callsFor("get_web_server_owned_status")).toHaveLength(1);
        expect(blocked.root.querySelector(".webserver-url")?.textContent).toContain(":8765");
      });
      const btn = blocked.q<HTMLButtonElement>("titlebar.webserver.copyUrl")!;
      expect(btn.disabled).toBe(true);
      click(btn);
      expect(blocked.fake.callsFor("copy_web_remote_url")).toHaveLength(0);
      disposes.pop()?.();
    }

    const errored = mountMenu({
      settings: { webServerEnabled: true },
      status: makeStatus("ownedRunning"),
      copyUrl: () => Promise.reject(new Error("Failed to copy web remote URL: clipboard busy")),
    });
    errored.setOpen(true);
    await waitFor(() => {
      expect(errored.q<HTMLButtonElement>("titlebar.webserver.copyUrl")?.disabled).toBe(false);
    });
    click(errored.q("titlebar.webserver.copyUrl")!);
    await waitFor(() => {
      expect(errored.q("titlebar.webserver.error")?.textContent).toContain("clipboard busy");
    });
    expect(errored.q("titlebar.webserver.copyUrl")?.textContent).toContain("Copy URL");
  });

  it("renders needsServe command with port, copyServeCmd, and loopback note", async () => {
    const clipGate = makeGate<void>();
    const writeText = vi.fn(() => clipGate.promise);
    Object.defineProperty(navigator, "clipboard", {
      configurable: true,
      value: { writeText },
    });

    const m = mountMenu({
      settings: { webServerEnabled: false, webServerBind: "127.0.0.1", webServerPort: 9877 },
      status: makeStatus("stopped", { port: 9877 }),
      access: () =>
        accessPayload({
          displayUrl: "http://127.0.0.1:9877",
          tailscaleState: "needsServe",
          serveCommand: "tailscale serve --bg 9877",
          serveRequiresLoopbackBind: false,
          port: 9877,
        }),
    });
    m.setOpen(true);

    await waitFor(() => {
      expect(m.q("titlebar.webserver.tailscaleCommand")?.textContent).toBe(
        "tailscale serve --bg 9877",
      );
    });
    expect(m.q("titlebar.webserver.tailscaleHint")?.textContent).toContain(
      "Reach over HTTPS on your tailnet:",
    );
    expect(m.q("titlebar.webserver.tailscaleHint")?.textContent).not.toContain(
      "Switch bind to Localhost only (127.0.0.1) first.",
    );
    expect(m.root.textContent).toContain("Localhost only. Not reachable from other devices.");

    const copyBtn = m.q<HTMLButtonElement>("titlebar.webserver.copyServeCmd")!;
    expect(copyBtn.textContent).toBe("Copy");
    click(copyBtn);
    expect(writeText).toHaveBeenCalledWith("tailscale serve --bg 9877");
    expect(copyBtn.textContent).toBe("Copy");

    clipGate.done();
    await waitFor(() => expect(copyBtn.textContent).toBe("Copied"));
    disposes.pop()?.();

    const lanBind = mountMenu({
      settings: { webServerEnabled: false, webServerBind: "192.168.1.50", webServerPort: 9877 },
      status: makeStatus("stopped", { bind: "192.168.1.50", port: 9877 }),
      access: () =>
        accessPayload({
          displayUrl: "http://192.168.1.50:9877",
          tailscaleState: "needsServe",
          serveCommand: "tailscale serve --bg 9877",
          serveRequiresLoopbackBind: true,
          bind: "192.168.1.50",
          port: 9877,
        }),
    });
    lanBind.setOpen(true);
    await waitFor(() => {
      expect(lanBind.q("titlebar.webserver.tailscaleHint")?.textContent).toContain(
        "Switch bind to Localhost only (127.0.0.1) first.",
      );
    });
  });

  it("drops stale accessInfo immediately when port changes before probe lands", async () => {
    const nextProbe = makeGate<WebRemoteAccessInfo>();
    let calls = 0;
    const m = mountMenu({
      settings: { webServerEnabled: false, webServerBind: "127.0.0.1", webServerPort: 8765 },
      status: makeStatus("stopped", { port: 8765 }),
      access: () => {
        calls += 1;
        return calls === 1 ? Promise.resolve(accessPayload()) : nextProbe.promise;
      },
    });
    m.setOpen(true);
    await waitFor(() => {
      expect(m.root.querySelector(".webserver-url")?.textContent).toBe(`https://${DNS_HOST}`);
    });

    click(m.q("titlebar.webserver.editPort")!);
    await waitFor(() => {
      expect(m.q<HTMLInputElement>("titlebar.webserver.portInput")?.hidden).toBe(false);
    });
    input(m.q<HTMLInputElement>("titlebar.webserver.portInput")!, "9000");
    click(m.q("titlebar.webserver.savePort")!);

    await waitFor(() => {
      expect(m.root.querySelector(".webserver-url")?.textContent).toBe("http://127.0.0.1:9000");
    });
    expect(m.q("titlebar.webserver.tailscaleBadge")).toBeNull();
  });

  it("drops stale accessInfo immediately when bind changes with the same port", async () => {
    const afterBind = makeGate<WebRemoteAccessInfo>();
    let probeCount = 0;
    const m = mountMenu({
      settings: { webServerEnabled: false, webServerBind: "127.0.0.1", webServerPort: 8765 },
      status: makeStatus("stopped", { bind: "127.0.0.1", port: 8765 }),
      access: () => {
        probeCount += 1;
        return probeCount === 1 ? Promise.resolve(accessPayload()) : afterBind.promise;
      },
    });
    m.setOpen(true);
    await waitFor(() => {
      expect(m.root.querySelector(".webserver-url")?.textContent).toBe(`https://${DNS_HOST}`);
    });

    click(m.q("titlebar.webserver.editAddr")!);
    await waitFor(() => expect(m.q("titlebar.webserver.bindPanel")).toBeTruthy());
    input(m.q<HTMLInputElement>("titlebar.webserver.addrInput")!, "192.168.1.50");
    click(m.q("titlebar.webserver.addrUse")!);

    await waitFor(() => {
      expect(m.root.querySelector(".webserver-url")?.textContent).toBe(
        "http://192.168.1.50:8765",
      );
    });
    expect(m.q("titlebar.webserver.tailscaleBadge")).toBeNull();
  });

  it("clears Copied when a repeat Copy URL click fails within the feedback window", async () => {
    let copyAttempts = 0;
    const m = mountMenu({
      settings: { webServerEnabled: true },
      status: makeStatus("ownedRunning"),
      copyUrl: () => {
        copyAttempts += 1;
        if (copyAttempts === 1) return Promise.resolve();
        return Promise.reject(new Error("second copy failed"));
      },
    });
    m.setOpen(true);
    await waitFor(() => {
      expect(m.q<HTMLButtonElement>("titlebar.webserver.copyUrl")?.disabled).toBe(false);
    });

    click(m.q("titlebar.webserver.copyUrl")!);
    await waitFor(() => {
      const btn = m.q<HTMLButtonElement>("titlebar.webserver.copyUrl");
      expect(btn?.textContent).toContain("Copied");
      expect(btn?.disabled).toBe(false);
    });

    click(m.q("titlebar.webserver.copyUrl")!);
    await waitFor(() => {
      expect(m.q("titlebar.webserver.error")?.textContent).toContain("second copy failed");
    });
    expect(m.q("titlebar.webserver.copyUrl")?.textContent).toContain("Copy URL");
    expect(m.q("titlebar.webserver.copyUrl")?.textContent).not.toContain("Copied");
  });
});
