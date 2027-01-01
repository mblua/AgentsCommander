import {
  Component,
  For,
  Show,
  createEffect,
  createMemo,
  createSignal,
  onCleanup,
  onMount,
} from "solid-js";
import { SettingsAPI } from "../../shared/ipc";
import { settingsStore } from "../../shared/stores/settings";
import {
  WebRemoteAPI,
  localBrowserUrl,
  type WebRemoteAccessInfo,
} from "../../shared/web-remote";
import type {
  AppSettings,
  WebServerInterfaceInfo,
  WebServerOwnedStatus,
} from "../../shared/types";
import WebServerTailscaleHint from "./WebServerTailscaleHint";
import WebServerTelegramAction from "./WebServerTelegramAction";

interface WebServerMenuProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
}

const PORT_MIN = 1;
const PORT_MAX = 65535;
const RESTART_POLL_DELAY_MS = 100;
const POST_INVOKE_POLL_ATTEMPTS = 15;
const COPY_FEEDBACK_MS = 1500;

const ALL_INTERFACES = "0.0.0.0";
const LOCALHOST = "127.0.0.1";

// Strict IPv4 shape (0-255 per octet), the same regex as the approved
// prototype. It rejects leading zeros exactly like Rust's parser, so a string
// that passes is already canonical and safe to cross-check against the
// canonical addresses reported by list_web_server_interfaces.
const IPV4_RE = /^(25[0-5]|2[0-4]\d|1\d\d|[1-9]?\d)(\.(25[0-5]|2[0-4]\d|1\d\d|[1-9]?\d)){3}$/;

const sleep = (ms: number) => new Promise((resolve) => window.setTimeout(resolve, ms));

const errorMessage = (err: unknown): string =>
  err instanceof Error ? err.message : String(err);

interface BindOptionProps {
  address: string;
  label: string;
  iface: string;
  note?: string;
  noteClass?: string;
  nested?: boolean;
  selected: boolean;
  disabled: boolean;
  onSelect: (address: string) => void;
}

/** One selectable address row of the bind chooser. Presets, detected
 *  adapters and the revealed virtual adapters all share this markup. */
const BindOption: Component<BindOptionProps> = (props) => (
  <button
    class={
      `webserver-bind-option${props.selected ? " selected" : ""}${props.nested ? " nested" : ""}`
    }
    onClick={() => props.onSelect(props.address)}
    disabled={props.disabled}
    data-ac-testid="titlebar.webserver.addrOption"
    data-addr={props.address}
  >
    <span class="webserver-bind-radio">{props.selected ? "●" : "○"}</span>
    <span>
      <span class="webserver-bind-main">
        <span class="webserver-bind-addr">{props.label}</span>
        <span class="webserver-bind-iface" title={props.iface}>
          {props.iface}
        </span>
      </span>
      <Show when={props.note}>
        <span class={["webserver-bind-note", props.noteClass].filter(Boolean).join(" ")}>
          {props.note}
        </span>
      </Show>
    </span>
  </button>
);

const WebServerMenu: Component<WebServerMenuProps> = (props) => {
  const [settings, setSettings] = createSignal<AppSettings | null>(null);
  const [status, setStatus] = createSignal<WebServerOwnedStatus | null>(null);
  const [statusUnavailable, setStatusUnavailable] = createSignal(false);
  const [busy, setBusy] = createSignal(false);
  const [error, setError] = createSignal("");
  const [editingPort, setEditingPort] = createSignal(false);
  const [portDraft, setPortDraft] = createSignal("");
  const [interfaces, setInterfaces] = createSignal<WebServerInterfaceInfo[] | null>(null);
  const [editingAddr, setEditingAddr] = createSignal(false);
  const [addrDraft, setAddrDraft] = createSignal("");
  // User override of the collapsed virtual group; null = untouched.
  const [virtualExpandedOverride, setVirtualExpandedOverride] =
    createSignal<boolean | null>(null);
  const [accessInfo, setAccessInfo] = createSignal<WebRemoteAccessInfo | null>(null);
  const [urlCopied, setUrlCopied] = createSignal(false);
  let busyDepth = 0;
  let webServerIntentRevision = 0;
  let accessInfoSeq = 0;
  let copyFeedbackTimer: number | undefined;
  let menuDisposed = false;
  let webSettingsWriteTail: Promise<void> = Promise.resolve();
  const isCurrentWebServerIntent = (revision: number) => revision === webServerIntentRevision;
  const clearCopyFeedback = () => {
    if (copyFeedbackTimer !== undefined) {
      window.clearTimeout(copyFeedbackTimer);
      copyFeedbackTimer = undefined;
    }
    setUrlCopied(false);
  };

  const hasSettings = createMemo(() => settings() !== null);
  const configuredPort = createMemo(() => settings()?.webServerPort ?? 0);
  const configuredBind = createMemo(() => settings()?.webServerBind || "127.0.0.1");
  const webServerEnabled = createMemo(() => settings()?.webServerEnabled ?? false);
  const baseUrl = createMemo(() => localBrowserUrl(configuredBind(), configuredPort()));
  const matchingAccessInfo = createMemo(() => {
    const info = accessInfo();
    return info && info.bind === configuredBind() && info.port === configuredPort()
      ? info
      : null;
  });
  const displayedUrl = createMemo(() => matchingAccessInfo()?.displayUrl ?? baseUrl());
  const running = createMemo(() => status()?.listening ?? false);
  const ownedActive = createMemo(() => status()?.owned ?? false);
  const ownedRunning = createMemo(() => status()?.state === "ownedRunning");
  const starting = createMemo(() => status()?.state === "starting");
  const stopping = createMemo(() => status()?.state === "stopping");
  const ownershipAmbiguous = createMemo(() =>
    statusUnavailable() || status()?.externalListening === true
  );
  const canOpenBrowser = createMemo(() =>
    webServerEnabled() && status()?.openAllowed === true
  );
  const replacementDisabled = createMemo(() => busy() || starting() || stopping());

  const bindFailure = createMemo(() => status()?.bindFailure ?? null);
  const physicalInterfaces = createMemo(() => (interfaces() ?? []).filter((i) => !i.isVirtual));
  const virtualInterfaces = createMemo(() => (interfaces() ?? []).filter((i) => i.isVirtual));
  // If the stored bind IS one of the virtual addresses the group must
  // open expanded, or the chooser would hide the only selected row. A memo and
  // not a signal: the list resolves asynchronously and the chooser can open
  // before it arrives, so this has to re-evaluate when the list lands.
  const virtualExpanded = createMemo(
    () =>
      virtualExpandedOverride() ??
      virtualInterfaces().some((i) => i.address === configuredBind())
  );
  const bindIsPreset = createMemo(
    () => configuredBind() === ALL_INTERFACES || configuredBind() === LOCALHOST
  );
  // An empty list is ABSENCE OF EVIDENCE, not evidence of absence. It
  // covers the failed fetch (null) and the successful fetch with zero rows
  // ([], a machine whose only addresses are loopback and link-local) alike.
  // Every memo that ASSERTS something about availability gates on this.
  const hasDetection = createMemo(() => (interfaces()?.length ?? 0) > 0);
  const storedUnavailable = createMemo(
    () =>
      hasDetection() &&
      !bindIsPreset() &&
      IPV4_RE.test(configuredBind()) &&
      !interfaces()!.some((i) => i.address === configuredBind())
  );
  // Decides whether a row is rendered; asserts nothing. Deliberately over
  // `interfaces() ?? []`, because with no list the Stored row is the only
  // representation of the persisted value and must still appear.
  const storedCustom = createMemo(
    () => !bindIsPreset() && !(interfaces() ?? []).some((i) => i.address === configuredBind())
  );
  const addrDraftValid = createMemo(() => IPV4_RE.test(addrDraft().trim()));
  const addrDraftUndetected = createMemo(() => {
    const draft = addrDraft().trim();
    return (
      addrDraftValid() &&
      hasDetection() &&
      draft !== ALL_INTERFACES &&
      draft !== LOCALHOST &&
      !interfaces()!.some((i) => i.address === draft)
    );
  });
  // Plain accessors (not memos): read lazily from JSX, exactly like the
  // inline ternaries they replace.
  const addrInputTone = () => {
    if (addrDraft().trim() === "") return "";
    return addrDraftValid() ? " valid" : " invalid";
  };
  const addrValidationText = () => {
    if (!addrDraftValid()) return "Not a valid IPv4 address.";
    return addrDraftUndetected()
      ? "Not detected on this machine. The bind may fail."
      : "Valid IPv4 address.";
  };
  const showBindAlert = createMemo(
    () => bindFailure() !== null && !ownedActive() && status()?.externalListening !== true
  );
  // The IPV4_RE gate is mandatory. Without it every InvalidAddr failure
  // (whose bind, by construction, is not an address) would print the confident
  // "Address no longer on this machine" headline over a value that is not an
  // address at all.
  const alertAddressMissing = createMemo(() => {
    const failure = bindFailure();
    return (
      failure !== null &&
      hasDetection() &&
      IPV4_RE.test(failure.bind) &&
      failure.bind !== ALL_INTERFACES &&
      failure.bind !== LOCALHOST &&
      !interfaces()!.some((i) => i.address === failure.bind)
    );
  });

  const buttonTitle = createMemo(() => {
    if (starting()) return `Web server starting on port ${configuredPort()}`;
    if (stopping()) return `Web server stopping on port ${configuredPort()}`;
    if (ownedRunning()) return `Web server running on port ${configuredPort()}`;
    if (status()?.externalListening) return `Port ${configuredPort()} is in use`;
    if (statusUnavailable()) return "Web server status unavailable";
    if (bindFailure()) return "Web server bind failed";
    return "Web server stopped";
  });
  const buttonState = createMemo(() => {
    if (statusUnavailable()) return "unknown";
    if (starting() || stopping()) return "ambiguous";
    if (ownedRunning()) return "running";
    if (status()?.externalListening) return "ambiguous";
    if (bindFailure()) return "ambiguous";
    return "stopped";
  });
  const statusLabel = createMemo(() => {
    if (starting()) return "Starting";
    if (stopping()) return "Stopping";
    if (ownedRunning()) return "Running";
    if (status()?.externalListening) return "Port in use";
    if (statusUnavailable()) return "Unknown";
    if (bindFailure()) return "Stopped · bind failed";
    return running() ? "Listening" : "Stopped";
  });

  const parsePortDraft = (): number | null => {
    const text = portDraft().trim();
    if (!/^\d+$/.test(text)) return null;
    const value = Number(text);
    if (!Number.isInteger(value) || value < PORT_MIN || value > PORT_MAX) return null;
    return value;
  };

  const loadOwnedStatus = async (
    expectedRevision = webServerIntentRevision,
  ): Promise<WebServerOwnedStatus | null> => {
    try {
      const nextStatus = await SettingsAPI.getWebServerOwnedStatus();
      if (!isCurrentWebServerIntent(expectedRevision)) return null;
      setStatusUnavailable(false);
      setStatus(nextStatus);
      return nextStatus;
    } catch {
      if (!isCurrentWebServerIntent(expectedRevision)) return null;
      setStatusUnavailable(true);
      setStatus(null);
      return null;
    }
  };

  // The catch has a LIVE production path and a defensive one.
  // LIVE, on the desktop today: list_web_server_interfaces returns Err when
  // if_addrs::get_if_addrs() fails (config.rs:2179), so this is what turns an
  // enumeration failure into interfaces() === null, the designed degradation
  // hasDetection() at :119 exists to consume (D3, D8). Do not delete it as
  // dead: that Err would escape refreshState's Promise.all, unhandled on mount,
  // and inside applyBind it would throw after the bind was saved and the start
  // attempted, so the convergence gate that keeps the chooser open would never
  // run.
  // DEFENSIVE: no browser reaches this, because the menu renders solely in the
  // desktop titlebar (Titlebar.tsx:228 under `isTauri` at :225, and the served
  // page passes `embedded` so it gets no titlebar at all); the WS bridge routes
  // no web server commands, so a future non-Tauri render site would throw here
  // too. Neither path is anything a browser user can observe: there is no
  // chooser in a browser to degrade, and documenting it as one was the false
  // claim since removed from docs/features/remote-web-ui.md.
  const loadInterfaces = async (expectedRevision = webServerIntentRevision) => {
    try {
      const nextInterfaces = await SettingsAPI.listWebServerInterfaces();
      if (isCurrentWebServerIntent(expectedRevision)) setInterfaces(nextInterfaces);
    } catch {
      if (isCurrentWebServerIntent(expectedRevision)) setInterfaces(null);
    }
  };

  const loadAccessInfo = async (): Promise<void> => {
    const seq = ++accessInfoSeq;
    try {
      const info = await WebRemoteAPI.getAccessInfo();
      if (seq === accessInfoSeq && props.open && !menuDisposed) {
        setAccessInfo(info);
      }
    } catch {
      if (seq === accessInfoSeq && !menuDisposed) {
        setAccessInfo(null);
      }
    }
  };

  const refreshState = async (expectedRevision = webServerIntentRevision): Promise<boolean> => {
    const [nextSettings] = await Promise.all([
      SettingsAPI.get(),
      loadOwnedStatus(expectedRevision),
      loadInterfaces(expectedRevision),
    ]);
    if (!isCurrentWebServerIntent(expectedRevision)) return false;
    setSettings(nextSettings);
    setPortDraft(String(nextSettings.webServerPort));
    return true;
  };

  const saveWebSettings = async (
    patch: Partial<Pick<AppSettings, "webServerEnabled" | "webServerPort" | "webServerBind">>,
    expectedRevision?: number,
  ): Promise<boolean> => {
    const write = webSettingsWriteTail.then(async () => {
      if (
        expectedRevision !== undefined &&
        !isCurrentWebServerIntent(expectedRevision)
      ) return false;
      const latest = await SettingsAPI.get();
      if (
        expectedRevision !== undefined &&
        !isCurrentWebServerIntent(expectedRevision)
      ) return false;
      await SettingsAPI.saveDraft({ ...latest, ...patch });
      if (
        expectedRevision !== undefined &&
        !isCurrentWebServerIntent(expectedRevision)
      ) return false;
      settingsStore.refresh();
      return true;
    });
    webSettingsWriteTail = write.then(() => undefined, () => undefined);
    return write;
  };

  const waitForOwnedStatus = async (
    expectedRevision: number,
    predicate: (nextStatus: WebServerOwnedStatus) => boolean,
    invokeSettled: () => boolean,
  ): Promise<WebServerOwnedStatus | null> => {
    let attemptsAfterInvoke = 0;
    while (isCurrentWebServerIntent(expectedRevision)) {
      if (!isCurrentWebServerIntent(expectedRevision)) return null;
      const nextStatus = await loadOwnedStatus(expectedRevision);
      if (!isCurrentWebServerIntent(expectedRevision)) return null;
      if (nextStatus && predicate(nextStatus)) return nextStatus;
      if (invokeSettled()) {
        attemptsAfterInvoke += 1;
        if (attemptsAfterInvoke >= POST_INVOKE_POLL_ATTEMPTS) return null;
      }
      await sleep(RESTART_POLL_DELAY_MS);
      if (!isCurrentWebServerIntent(expectedRevision)) return null;
    }
    return null;
  };

  const startAndWaitForRunning = async (
    revision: number,
    failureMessage: string,
  ): Promise<boolean> => {
    let invokeSettled = false;
    const invokePromise = Promise.resolve()
      .then(() => SettingsAPI.startWebServer())
      .then(
        (value) => {
          invokeSettled = true;
          return { ok: true as const, value };
        },
        (reason: unknown) => {
          invokeSettled = true;
          return { ok: false as const, reason };
        },
      );
    const pollPromise = waitForOwnedStatus(
      revision,
      (nextStatus) =>
        nextStatus.state === "ownedRunning" ||
        nextStatus.state === "externalListening" ||
        nextStatus.state === "stopping" ||
        (nextStatus.state === "stopped" && invokeSettled),
      () => invokeSettled,
    );
    const [invokeResult, observed] = await Promise.all([invokePromise, pollPromise]);
    if (!isCurrentWebServerIntent(revision)) return false;
    if (!invokeResult.ok) {
      if (errorMessage(invokeResult.reason) === "Web server start cancelled by stop") return false;
      throw invokeResult.reason;
    }
    if (invokeResult.value && observed?.state === "ownedRunning") return true;
    if (observed?.state === "externalListening") {
      setError("Port is already in use");
    } else {
      setError(failureMessage);
    }
    return false;
  };

  const stopAndWaitForStopped = async (revision: number): Promise<boolean> => {
    let invokeSettled = false;
    const invokePromise = Promise.resolve()
      .then(() => SettingsAPI.stopWebServer())
      .then(
        (value) => {
          invokeSettled = true;
          return { ok: true as const, value };
        },
        (reason: unknown) => {
          invokeSettled = true;
          return { ok: false as const, reason };
        },
      );
    const pollPromise = waitForOwnedStatus(
      revision,
      (nextStatus) =>
        nextStatus.state === "stopped" || nextStatus.state === "externalListening",
      () => invokeSettled,
    );
    const [invokeResult, observed] = await Promise.all([invokePromise, pollPromise]);
    if (!isCurrentWebServerIntent(revision)) return false;
    if (!invokeResult.ok) throw invokeResult.reason;
    if (observed?.state === "stopped" || observed?.state === "externalListening") return true;
    setError("Port is still in use");
    return false;
  };

  const restartServer = async (revision: number, failureMessage: string): Promise<boolean> => {
    if (!(await stopAndWaitForStopped(revision))) return false;
    if (!isCurrentWebServerIntent(revision)) return false;
    return startAndWaitForRunning(revision, failureMessage);
  };

  const runExclusive = (
    action: (revision: number) => Promise<void>,
    allowWhileBusy = false,
  ): void => {
    if (busyDepth > 0 && !allowWhileBusy) return;
    webServerIntentRevision += 1;
    const revision = webServerIntentRevision;
    busyDepth += 1;
    setBusy(busyDepth > 0);
    setError("");
    void action(revision)
      .catch((err: unknown) => {
        if (isCurrentWebServerIntent(revision)) setError(errorMessage(err));
      })
      .finally(() => {
        busyDepth -= 1;
        setBusy(busyDepth > 0);
      });
  };

  const handleToggle = () => {
    const stopRequested = ownedActive();
    runExclusive(async (revision) => {
      if (stopRequested) {
        if (!(await stopAndWaitForStopped(revision))) return;
        if (!isCurrentWebServerIntent(revision)) return;
        if (!(await saveWebSettings({ webServerEnabled: false }, revision))) return;
        if (!isCurrentWebServerIntent(revision)) return;
        await refreshState(revision);
        return;
      }
      if (!(await startAndWaitForRunning(revision, "Server did not start"))) return;
      if (!isCurrentWebServerIntent(revision)) return;
      if (!(await saveWebSettings({ webServerEnabled: true }, revision))) return;
      if (!isCurrentWebServerIntent(revision)) return;
      await refreshState(revision);
    }, stopRequested);
  };

  // The single path for presets, detected rows and manual entry.
  const applyBind = (nextBind: string) => {
    const wasOwnedActive = ownedActive();
    const shouldStart = !wasOwnedActive && webServerEnabled();
    runExclusive(async (revision) => {
      await saveWebSettings({ webServerBind: nextBind });
      if (!isCurrentWebServerIntent(revision)) return;
      let converged = true;
      if (wasOwnedActive) {
        converged = await restartServer(revision, "Server did not restart");
      } else if (shouldStart) {
        converged = await startAndWaitForRunning(revision, "Server did not start");
      }
      if (!isCurrentWebServerIntent(revision)) return;
      await refreshState(revision);
      if (converged && isCurrentWebServerIntent(revision)) {
        setEditingAddr(false);
        setAddrDraft("");
      }
    });
  };

  const handleRestart = () => {
    if (busy() || !ownedRunning()) return;
    runExclusive(async (revision) => {
      await restartServer(revision, "Server did not restart");
      if (!isCurrentWebServerIntent(revision)) return;
      await refreshState(revision);
    });
  };

  const handleSavePort = () => {
    const nextPort = parsePortDraft();
    if (nextPort === null) {
      setError("Port must be 1 to 65535");
      return;
    }

    const wasOwnedActive = ownedActive();
    const shouldStart = !wasOwnedActive && webServerEnabled();
    runExclusive(async (revision) => {
      await saveWebSettings({ webServerPort: nextPort });
      if (!isCurrentWebServerIntent(revision)) return;
      let converged = true;
      if (wasOwnedActive) {
        converged = await restartServer(revision, "Server did not restart");
      } else if (shouldStart) {
        converged = await startAndWaitForRunning(revision, "Server did not start");
      }
      if (!isCurrentWebServerIntent(revision)) return;
      await refreshState(revision);
      if (converged && isCurrentWebServerIntent(revision)) setEditingPort(false);
    });
  };

  const handleOpenBrowser = () => {
    if (busy() || !canOpenBrowser()) return;
    runExclusive(async () => {
      if (!canOpenBrowser()) return;
      await SettingsAPI.openWebRemote();
    });
  };

  const handleCopyUrl = () => {
    if (busy() || !canOpenBrowser()) return;
    clearCopyFeedback();
    runExclusive(async (revision) => {
      if (!canOpenBrowser()) return;
      await WebRemoteAPI.copyUrl();
      if (menuDisposed || !props.open || !isCurrentWebServerIntent(revision)) {
        return;
      }
      clearCopyFeedback();
      setUrlCopied(true);
      copyFeedbackTimer = window.setTimeout(() => {
        copyFeedbackTimer = undefined;
        setUrlCopied(false);
      }, COPY_FEEDBACK_MS);
    });
  };

  onMount(() => {
    void refreshState();
  });

  onCleanup(() => {
    menuDisposed = true;
    accessInfoSeq += 1;
    clearCopyFeedback();
  });

  createEffect(() => {
    if (!props.open) {
      clearCopyFeedback();
      setEditingPort(false);
      setEditingAddr(false);
      // null, not false: false would freeze the group collapsed even when the
      // stored bind is one of the virtual addresses.
      setVirtualExpandedOverride(null);
      setAddrDraft("");
    }
  });

  createEffect(() => {
    if (!props.open) {
      accessInfoSeq += 1;
      return;
    }
    if (!hasSettings()) return;
    void configuredBind();
    void configuredPort();
    void loadAccessInfo();
  });

  return (
    <div class="webserver-menu-wrapper">
      <button
        class={`titlebar-btn titlebar-btn-webserver ${props.open ? "open" : ""}`}
        onClick={(event) => {
          event.stopPropagation();
          const nextOpen = !props.open;
          props.onOpenChange(nextOpen);
          if (nextOpen) void refreshState();
        }}
        title={buttonTitle()}
        data-ac-testid="titlebar.webserver.button"
        data-ac-state={buttonState()}
      >
        <span class="webserver-menu-icon">&#x1F310;</span>
        <span class={`webserver-status-dot ${buttonState()}`} />
      </button>
      <Show when={props.open}>
        <div
          class="webserver-dropdown"
          role="none"
          onClick={(event) => event.stopPropagation()}
          // `on:keydown`, not `onKeyDown`: the delegated form would register a
          // document-level keydown listener, and Titlebar.zoom.test.tsx asserts
          // that no component in the mounted tree does that, because its
          // zoom-listener scrub depends on it. This binds the element directly.
          on:keydown={(event) => {
            // This change adds ~10 focusable buttons plus a text input
            // to a popover that only closed on outside click, so keyboard users
            // would otherwise have no way out.
            if (event.key !== "Escape") return;
            event.stopPropagation();
            if (editingAddr()) setEditingAddr(false);
            else props.onOpenChange(false);
          }}
          data-ac-testid="titlebar.webserver.menu"
        >
          <div class="webserver-status-row">
            <span class={`webserver-status-dot inline ${buttonState()}`} />
            <span>{statusLabel()}</span>
          </div>
          <div class="webserver-url" title={displayedUrl()}>
            {displayedUrl()}
          </div>
          <Show when={!showBindAlert() && !editingAddr() && !editingPort()}>
            <WebServerTailscaleHint
              info={matchingAccessInfo()}
              showDiscreetTip={configuredBind() === LOCALHOST && !showBindAlert()}
            />
          </Show>

          <Show when={showBindAlert()}>
            <div class="webserver-alert" data-ac-testid="titlebar.webserver.bindAlert">
              <div class="webserver-alert-title">
                <span>{"⚠"}</span>
                <span>
                  {alertAddressMissing()
                    ? "Address no longer on this machine"
                    : "Could not start the web server"}
                </span>
              </div>
              <div class="webserver-alert-body">
                <Show
                  when={alertAddressMissing()}
                  fallback={
                    <>
                      The server could not bind to{" "}
                      <b>
                        {bindFailure()!.bind}:{bindFailure()!.port}
                      </b>
                      . Pick a different address or port, then start again.
                    </>
                  }
                >
                  <b>{bindFailure()!.bind}</b> is not assigned to any adapter, so the server
                  cannot bind to it. Pick a current address to start.
                </Show>
              </div>
              <div class="webserver-alert-detail">{bindFailure()!.detail}</div>
              <div class="webserver-alert-actions">
                <button
                  class="webserver-inline-btn primary"
                  onClick={() => {
                    setEditingPort(false);
                    setEditingAddr(true);
                  }}
                  disabled={replacementDisabled()}
                  data-ac-testid="titlebar.webserver.bindAlertAction"
                >
                  Change address
                </button>
              </div>
            </div>
          </Show>

          <div class="layout-section-label">Bind</div>
          <div class="webserver-bind-row">
            <span class="webserver-port-label">Addr</span>
            <span
              class={`webserver-bind-value${alertAddressMissing() ? " invalid" : ""}`}
              title={configuredBind()}
            >
              {configuredBind()}
            </span>
            <button
              class={`webserver-inline-btn${editingAddr() ? " primary" : ""}`}
              onClick={() => {
                const nextEditing = !editingAddr();
                // Mutual exclusion with the PORT editor: the same idiom the
                // titlebar already uses for its two dropdowns, and it bounds
                // the worst-case height of the popover.
                if (nextEditing) setEditingPort(false);
                setEditingAddr(nextEditing);
              }}
              disabled={replacementDisabled()}
              data-ac-testid="titlebar.webserver.editAddr"
            >
              {editingAddr() ? "Close" : "Edit"}
            </button>
          </div>

          <Show when={editingAddr()}>
            <div class="webserver-bind-panel" data-ac-testid="titlebar.webserver.bindPanel">
              <div class="webserver-bind-group">Presets</div>
              <BindOption
                address={LOCALHOST}
                label="Localhost only"
                iface={LOCALHOST}
                note="This machine only."
                selected={configuredBind() === LOCALHOST}
                disabled={replacementDisabled()}
                onSelect={applyBind}
              />
              <BindOption
                address={ALL_INTERFACES}
                label="All interfaces"
                iface={ALL_INTERFACES}
                note="Any device on your network can reach this server. Survives a DHCP address change."
                noteClass="bad"
                selected={configuredBind() === ALL_INTERFACES}
                disabled={replacementDisabled()}
                onSelect={applyBind}
              />

              <Show when={physicalInterfaces().length > 0}>
                <div class="webserver-bind-group">Detected on this machine</div>
                <For each={physicalInterfaces()}>
                  {(iface) => (
                    <BindOption
                      address={iface.address}
                      label={iface.address}
                      iface={iface.interfaceName}
                      selected={configuredBind() === iface.address}
                      disabled={replacementDisabled()}
                      onSelect={applyBind}
                    />
                  )}
                </For>
              </Show>

              <Show when={virtualInterfaces().length > 0}>
                <button
                  class="webserver-bind-group-toggle"
                  onClick={() => setVirtualExpandedOverride(!virtualExpanded())}
                  data-ac-testid="titlebar.webserver.virtualToggle"
                >
                  <span class="webserver-bind-radio">
                    {virtualExpanded() ? "▾" : "▸"}
                  </span>
                  <span class="webserver-bind-main">
                    <span class="webserver-bind-addr">Virtual &amp; tunnel</span>
                    <span class="webserver-bind-iface">({virtualInterfaces().length})</span>
                  </span>
                </button>
                <Show when={virtualExpanded()}>
                  <For each={virtualInterfaces()}>
                    {(iface) => (
                      <BindOption
                        address={iface.address}
                        label={iface.address}
                        iface={iface.interfaceName}
                        nested
                        selected={configuredBind() === iface.address}
                        disabled={replacementDisabled()}
                        onSelect={applyBind}
                      />
                    )}
                  </For>
                </Show>
              </Show>

              <Show when={storedCustom()}>
                <div class="webserver-bind-group">Stored</div>
                <button
                  class="webserver-bind-option"
                  disabled
                  data-ac-testid="titlebar.webserver.storedRow"
                >
                  <span class="webserver-bind-radio">{"●"}</span>
                  <span>
                    <span class="webserver-bind-main">
                      <span class="webserver-bind-addr">{configuredBind()}</span>
                      <span class="webserver-bind-iface">stored</span>
                    </span>
                    <Show when={storedUnavailable()}>
                      <span class="webserver-bind-note bad">
                        Unavailable &middot; not on this machine
                      </span>
                    </Show>
                  </span>
                </button>
              </Show>

              <div class="webserver-bind-group">Other address</div>
              <div class="webserver-bind-manual">
                <input
                  class={`webserver-port-input${addrInputTone()}`}
                  value={addrDraft()}
                  onInput={(event) => setAddrDraft(event.currentTarget.value)}
                  data-ac-testid="titlebar.webserver.addrInput"
                />
                <button
                  class="webserver-inline-btn"
                  onClick={() => applyBind(addrDraft().trim())}
                  disabled={replacementDisabled() || !addrDraftValid()}
                  data-ac-testid="titlebar.webserver.addrUse"
                >
                  Use
                </button>
              </div>
              <Show when={addrDraft().trim() !== ""}>
                <div
                  class={`webserver-validation${
                    addrDraftValid() && !addrDraftUndetected() ? " ok" : ""
                  }`}
                >
                  {addrValidationText()}
                </div>
              </Show>
            </div>
          </Show>

          <Show when={editingAddr()}>
            <div class="webserver-divider" />
          </Show>

          <div class={editingPort() ? "webserver-port-row" : "webserver-bind-row"}>
            <span class="webserver-port-label">Port</span>
            <span class="webserver-bind-value" hidden={editingPort()}>
              {configuredPort()}
            </span>
            <button
              class="webserver-inline-btn"
              onClick={() => {
                setPortDraft(String(configuredPort()));
                setEditingAddr(false);
                setEditingPort(true);
              }}
              disabled={replacementDisabled()}
              hidden={editingPort()}
              data-ac-testid="titlebar.webserver.editPort"
            >
              Edit
            </button>
            <input
              class="webserver-port-input"
              value={portDraft()}
              onInput={(event) => setPortDraft(event.currentTarget.value)}
              hidden={!editingPort()}
              data-ac-testid="titlebar.webserver.portInput"
            />
            <button
              class="webserver-inline-btn"
              onClick={handleSavePort}
              disabled={replacementDisabled()}
              hidden={!editingPort()}
              data-ac-testid="titlebar.webserver.savePort"
            >
              Save
            </button>
          </div>

          <Show
            when={ownedActive()}
            fallback={
              <Show
                when={
                  configuredBind() === LOCALHOST &&
                  !showBindAlert() &&
                  matchingAccessInfo()?.tailscaleState !== "serveActive"
                }
              >
                <div class="webserver-bind-hint">
                  Localhost only. Not reachable from other devices.
                </div>
              </Show>
            }
          >
            <div class="webserver-bind-hint">Changing either value restarts the server.</div>
          </Show>

          <Show when={status()?.externalListening}>
            <div class="webserver-error">Port is already in use</div>
          </Show>
          <Show when={ownershipAmbiguous() && statusUnavailable()}>
            <div class="webserver-error">Ownership status unavailable</div>
          </Show>
          {/* Suppressed while the alert is up: the alert already carries
              the verbatim reason, and two stacked amber blocks in a 236px column
              add noise, not information. */}
          <Show when={error() && !showBindAlert()}>
            <div class="webserver-error" data-ac-testid="titlebar.webserver.error">{error()}</div>
          </Show>

          <div class="layout-section-label">Actions</div>
          <button
            class="layout-option"
            onClick={handleToggle}
            disabled={busy() && !ownedActive()}
            data-ac-testid="titlebar.webserver.toggle"
          >
            <span class="layout-option-icon">
              {ownedActive() ? "○" : "●"}
            </span>
            {ownedActive() ? "Stop Server" : "Start Server"}
          </button>
          <button
            class="layout-option"
            onClick={handleRestart}
            disabled={busy() || !ownedRunning()}
            data-ac-testid="titlebar.webserver.restart"
          >
            <span class="layout-option-icon">&#x21BB;</span>Restart Server
          </button>
          <button
            class="layout-option"
            onClick={handleOpenBrowser}
            disabled={busy() || !canOpenBrowser()}
            data-ac-testid="titlebar.webserver.open"
          >
            <span class="layout-option-icon">&#x2197;</span>Open in Browser
          </button>
          <button
            class="layout-option"
            onClick={handleCopyUrl}
            disabled={busy() || !canOpenBrowser()}
            data-ac-testid="titlebar.webserver.copyUrl"
          >
            <span class="layout-option-icon">&#x29C9;</span>
            {urlCopied() ? "Copied" : "Copy URL"}
          </button>
          <div
            class="webserver-token-warning"
            data-ac-testid="titlebar.webserver.tokenWarning"
          >
            Copied URL includes your access token — treat it like a password.
          </div>
          <WebServerTelegramAction
            open={props.open}
            canSend={canOpenBrowser()}
            busy={busy()}
          />
        </div>
      </Show>
    </div>
  );
};

export default WebServerMenu;
