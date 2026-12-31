import {
  Match,
  Show,
  Switch,
  createEffect,
  createMemo,
  createSignal,
  onCleanup,
  type Component,
} from "solid-js";
import type { WebRemoteAccessInfo } from "../../shared/web-remote";

export interface WebServerTailscaleHintProps {
  info: WebRemoteAccessInfo | null;
  showDiscreetTip: boolean;
}

const COPIED_FEEDBACK_MS = 1500;

const WebServerTailscaleHint: Component<WebServerTailscaleHintProps> = (props) => {
  const [copied, setCopied] = createSignal(false);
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
    clearCopyTimer();
  });

  createEffect(() => {
    void props.info?.serveCommand;
    clearCopyTimer();
    setCopied(false);
  });

  const needsServeInfo = createMemo(() => {
    const info = props.info;
    return info?.tailscaleState === "needsServe" && info.serveCommand ? info : null;
  });

  const handleCopyServeCmd = async (cmd: string) => {
    if (!navigator.clipboard?.writeText) return;
    try {
      await navigator.clipboard.writeText(cmd);
    } catch {
      return;
    }
    if (disposed || props.info?.serveCommand !== cmd) return;
    clearCopyTimer();
    setCopied(true);
    copyTimer = window.setTimeout(() => {
      copyTimer = undefined;
      setCopied(false);
    }, COPIED_FEEDBACK_MS);
  };

  return (
    <Switch
      fallback={
        <Show when={props.showDiscreetTip}>
          <div
            class="webserver-tailscale-tip"
            data-ac-testid="titlebar.webserver.tailscaleDiscreetTip"
          >
            Tip: Tailscale Serve can share this port securely on your tailnet.
          </div>
        </Show>
      }
    >
      <Match when={props.info?.tailscaleState === "serveActive"}>
        <div
          class="webserver-tailscale-badge webserver-tailscale-badge-serve"
          data-ac-testid="titlebar.webserver.tailscaleBadge"
        >
          Via Tailscale Serve (HTTPS)
        </div>
      </Match>
      <Match when={props.info?.tailscaleState === "directReachable"}>
        <div
          class="webserver-tailscale-badge webserver-tailscale-badge-direct"
          data-ac-testid="titlebar.webserver.tailscaleBadge"
        >
          Via Tailscale (HTTP)
        </div>
      </Match>
      <Match when={needsServeInfo()}>
        {(info) => (
          <div
            class="webserver-tailscale-hint"
            data-ac-testid="titlebar.webserver.tailscaleHint"
          >
            <div class="webserver-tailscale-hint-title">
              Reach over HTTPS on your tailnet:
            </div>
            <div class="webserver-tailscale-cmd-row">
              <code
                class="webserver-tailscale-cmd"
                data-ac-testid="titlebar.webserver.tailscaleCommand"
                title={info().serveCommand!}
              >
                {info().serveCommand}
              </code>
              <button
                type="button"
                class="webserver-inline-btn"
                onClick={() => void handleCopyServeCmd(info().serveCommand!)}
                data-ac-testid="titlebar.webserver.copyServeCmd"
              >
                {copied() ? "Copied" : "Copy"}
              </button>
            </div>
            <Show when={info().serveRequiresLoopbackBind}>
              <div class="webserver-tailscale-loopback-note">
                Switch bind to Localhost only (127.0.0.1) first.
              </div>
            </Show>
          </div>
        )}
      </Match>
    </Switch>
  );
};

export default WebServerTailscaleHint;
