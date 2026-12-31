import {
  Show,
  createEffect,
  createMemo,
  createSignal,
  onCleanup,
  type Component,
} from "solid-js";
import { SettingsAPI } from "../../../shared/ipc";
import {
  WebRemoteAPI,
  localBrowserUrl,
  type WebRemoteAccessInfo,
} from "../../../shared/web-remote";

export interface WebRemoteSettingsSectionProps {
  enabled: boolean;
  bind: string;
  port: number;
  running: boolean;
  onEnabledChange: (enabled: boolean) => void;
  onRunningChange: (running: boolean) => void;
}

const COPY_FEEDBACK_MS = 1500;

const WebRemoteSettingsSection: Component<WebRemoteSettingsSectionProps> = (props) => {
  const [accessInfo, setAccessInfo] = createSignal<WebRemoteAccessInfo | null>(null);
  const [copying, setCopying] = createSignal(false);
  const [copied, setCopied] = createSignal(false);
  const [copyError, setCopyError] = createSignal("");
  let accessInfoSeq = 0;
  let copySeq = 0;
  let copyTimer: number | undefined;
  let disposed = false;

  const clearCopyTimer = () => {
    if (copyTimer !== undefined) {
      window.clearTimeout(copyTimer);
      copyTimer = undefined;
    }
  };

  onCleanup(() => {
    disposed = true;
    accessInfoSeq += 1;
    copySeq += 1;
    clearCopyTimer();
  });

  createEffect(() => {
    if (!props.enabled) {
      accessInfoSeq += 1;
      copySeq += 1;
      setAccessInfo(null);
      clearCopyTimer();
      setCopying(false);
      setCopied(false);
      setCopyError("");
      return;
    }
    void props.bind;
    void props.port;
    void props.running;
    const seq = ++accessInfoSeq;
    void WebRemoteAPI.getAccessInfo()
      .then((info) => {
        if (!disposed && seq === accessInfoSeq) {
          setAccessInfo(info);
        }
      })
      .catch(() => {
        if (!disposed && seq === accessInfoSeq) {
          setAccessInfo(null);
        }
      });
  });

  const matchingInfo = createMemo(() => {
    const info = accessInfo();
    return info && info.bind === props.bind && info.port === props.port
      ? info
      : null;
  });

  const displayUrl = createMemo(
    () => matchingInfo()?.displayUrl ?? localBrowserUrl(props.bind, props.port),
  );

  const needsServeCommand = createMemo(() => {
    const info = matchingInfo();
    return info?.tailscaleState === "needsServe" && info.serveCommand
      ? info.serveCommand
      : null;
  });

  const tailscaleBadgeText = createMemo(() => {
    const state = matchingInfo()?.tailscaleState;
    if (state === "serveActive") return "Via Tailscale Serve (HTTPS)";
    if (state === "directReachable") return "Via Tailscale (HTTP)";
    return null;
  });

  const handleToggle = async () => {
    try {
      const running = await SettingsAPI.getWebServerStatus();
      if (running) {
        await SettingsAPI.stopWebServer();
        props.onRunningChange(false);
      } else {
        // #1453 - start_web_server returns false when the bind
        // fails, so ignoring it reported a running server that
        // never bound.
        const ok = await SettingsAPI.startWebServer();
        props.onRunningChange(ok);
      }
    } catch (err) {
      console.error("Web server toggle failed:", err);
    }
  };

  const handleOpen = () => {
    SettingsAPI.openWebRemote().catch((err) =>
      console.error("Failed to open web remote:", err),
    );
  };

  const handleCopyUrl = async () => {
    if (!props.running || copying()) return;
    const seq = ++copySeq;
    clearCopyTimer();
    setCopied(false);
    setCopyError("");
    setCopying(true);
    try {
      await WebRemoteAPI.copyUrl();
      if (disposed || !props.enabled || seq !== copySeq) return;
      clearCopyTimer();
      setCopied(true);
      copyTimer = window.setTimeout(() => {
        copyTimer = undefined;
        setCopied(false);
      }, COPY_FEEDBACK_MS);
    } catch (err) {
      if (!disposed && props.enabled && seq === copySeq) {
        clearCopyTimer();
        setCopied(false);
        setCopyError(err instanceof Error ? err.message : String(err));
      }
    } finally {
      if (!disposed && seq === copySeq) setCopying(false);
    }
  };

  return (
    <div class="settings-section">
      <div class="settings-section-title">Web Remote Access</div>
      <label data-ac-setting="webServerEnabled" class="settings-checkbox-field">
        <input
          type="checkbox"
          class="settings-checkbox"
          checked={props.enabled}
          onChange={(e) => props.onEnabledChange(e.currentTarget.checked)}
        />
        <span>Enable web server</span>
      </label>
      <Show when={props.enabled}>
        <div class="settings-web-remote-body">
          <div class="settings-web-remote-url-row">
            <div
              class="settings-web-remote-url"
              data-ac-testid="settings.webRemote.url"
              title={displayUrl()}
            >
              {displayUrl()}
            </div>
            <Show when={tailscaleBadgeText()}>
              {(label) => (
                <span class="settings-web-remote-badge">{label()}</span>
              )}
            </Show>
          </div>
          <div class="settings-web-remote-actions">
            <button
              type="button"
              class="settings-add-btn"
              onClick={() => void handleToggle()}
            >
              {props.running ? "Stop Server" : "Start Server"}
            </button>
            <button
              type="button"
              class="settings-add-btn"
              disabled={!props.running}
              onClick={handleOpen}
            >
              Open in Browser
            </button>
            <button
              type="button"
              class="settings-add-btn"
              disabled={!props.running || copying()}
              onClick={() => void handleCopyUrl()}
              data-ac-testid="settings.webRemote.copyUrl"
            >
              {copied() ? "Copied" : "Copy URL"}
            </button>
            <span class="settings-web-remote-status">
              {props.running ? "● Running" : "○ Stopped"}
            </span>
          </div>
          <div
            class="settings-web-remote-warning"
            data-ac-testid="settings.webRemote.tokenWarning"
          >
            Copied URL includes your access token — treat it like a password.
          </div>
          <Show when={copyError()}>
            <div
              class="settings-web-remote-error"
              data-ac-testid="settings.webRemote.copyError"
            >
              {copyError()}
            </div>
          </Show>
          <Show when={needsServeCommand()}>
            {(cmd) => (
              <div class="settings-web-remote-tailscale">
                <span>Reach over HTTPS on your tailnet:</span>
                <code
                  class="settings-web-remote-cmd"
                  data-ac-testid="settings.webRemote.tailscaleCommand"
                >
                  {cmd()}
                </code>
                <Show when={matchingInfo()?.serveRequiresLoopbackBind}>
                  <span class="settings-web-remote-loopback">
                    Switch bind to Localhost only (127.0.0.1) first.
                  </span>
                </Show>
              </div>
            )}
          </Show>
        </div>
      </Show>
    </div>
  );
};

export default WebRemoteSettingsSection;
