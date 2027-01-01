import { Show, createEffect, createSignal, onCleanup, type Component } from "solid-js";
import {
  WebRemoteAPI,
  type WebRemoteTelegramSendResult,
} from "../../shared/web-remote";

export interface WebServerTelegramActionProps {
  open: boolean;
  canSend: boolean;
  busy: boolean;
}

interface TelegramFeedback {
  tone: "ok" | "err";
  text: string;
}

const TELEGRAM_FEEDBACK_MS = 3000;

function formatSuccess(result: WebRemoteTelegramSendResult): string {
  const noun = result.sent === 1 ? "bot" : "bots";
  if (result.skipped > 0) {
    return (
      `Sent to ${result.sent} Telegram ${noun} ` +
      `(${result.skipped} incomplete skipped).`
    );
  }
  return result.sent === 1
    ? "Sent to 1 Telegram bot."
    : `Sent to ${result.sent} Telegram bots.`;
}

function formatPartialFailure(result: WebRemoteTelegramSendResult): string {
  const total = result.sent + result.failed;
  if (result.skipped > 0) {
    return (
      `Sent to ${result.sent} of ${total} bots ` +
      `(${result.failed} failed, ${result.skipped} incomplete).`
    );
  }
  return `Sent to ${result.sent} of ${total} bots (${result.failed} failed).`;
}

const WebServerTelegramAction: Component<WebServerTelegramActionProps> = (props) => {
  const [sending, setSending] = createSignal(false);
  const [feedback, setFeedback] = createSignal<TelegramFeedback | null>(null);
  let sendSeq = 0;
  let feedbackTimer: number | undefined;
  let disposed = false;

  const clearFeedbackTimer = () => {
    if (feedbackTimer !== undefined) {
      window.clearTimeout(feedbackTimer);
      feedbackTimer = undefined;
    }
  };

  const resetState = () => {
    sendSeq += 1;
    clearFeedbackTimer();
    setSending(false);
    setFeedback(null);
  };

  createEffect(() => {
    const isOpen = props.open;
    const isAllowed = props.canSend;
    if (!isOpen || !isAllowed) {
      resetState();
    }
  });

  onCleanup(() => {
    disposed = true;
    sendSeq += 1;
    clearFeedbackTimer();
  });

  const handleSend = async () => {
    if (props.busy || !props.canSend || sending()) return;
    const seq = ++sendSeq;
    clearFeedbackTimer();
    setFeedback(null);
    setSending(true);
    try {
      const result = await WebRemoteAPI.sendUrlToTelegram();
      if (disposed || !props.open || !props.canSend || seq !== sendSeq) return;
      if (result.failed === 0) {
        setFeedback({ tone: "ok", text: formatSuccess(result) });
        feedbackTimer = window.setTimeout(() => {
          feedbackTimer = undefined;
          if (!disposed && seq === sendSeq) setFeedback(null);
        }, TELEGRAM_FEEDBACK_MS);
      } else {
        setFeedback({ tone: "err", text: formatPartialFailure(result) });
      }
    } catch (err) {
      if (disposed || !props.open || !props.canSend || seq !== sendSeq) return;
      clearFeedbackTimer();
      setFeedback({
        tone: "err",
        text: err instanceof Error ? err.message : String(err),
      });
    } finally {
      if (!disposed && seq === sendSeq) setSending(false);
    }
  };

  return (
    <>
      <button
        type="button"
        class="layout-option"
        onClick={() => void handleSend()}
        disabled={props.busy || !props.canSend || sending()}
        data-ac-testid="titlebar.webserver.sendTelegram"
      >
        <span class="layout-option-icon">&#x27A4;</span>
        {sending() ? "Sending…" : "Send URL to Telegram"}
      </button>
      <Show when={feedback()}>
        {(item) => (
          <div
            class={
              item().tone === "ok"
                ? "webserver-telegram-status ok"
                : "webserver-telegram-status err"
            }
            data-ac-testid="titlebar.webserver.telegramStatus"
            role="status"
          >
            {item().text}
          </div>
        )}
      </Show>
    </>
  );
};

export default WebServerTelegramAction;
