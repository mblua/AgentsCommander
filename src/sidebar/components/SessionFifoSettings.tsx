import { createMemo, createSignal, For, Show } from "solid-js";
import type { SessionAction, SessionFifo, SessionTiming } from "../../shared/session-fifo";
import { sessionFifoOf } from "./settings-save";

const actions: Record<SessionAction, string> = {
  message: "Message",
  handoff: "Handoff",
  close: "Close",
  purge: "Purge",
};
const fields: Record<keyof SessionTiming, string> = {
  queueTimeoutSeconds: "queue timeout",
  inactivityRequiredTime: "required inactivity",
};
const rows = (Object.keys(actions) as SessionAction[]).map((action) =>
  (Object.keys(fields) as (keyof SessionTiming)[]).map((field) => ({
    action, field, key: `sessionFifo.${action}.${field}`,
    label: `${actions[action]} ${fields[field]} (seconds)`,
  })),
);
type Control = (typeof rows)[number][number];

function seconds(text: string): number | null {
  if (!/^\d+$/.test(text)) return null;
  const value = Number(text);
  return value <= 4294967295 ? value : null;
}

export function createSessionFifoDraft(
  read: () => SessionFifo | undefined,
  write: (value: SessionFifo) => void,
  markDirty: () => void,
) {
  // Untouched fields follow the loaded snapshot. Even an empty edit owns its text until commit.
  const [edits, setEdits] = createSignal<Record<string, string>>({});
  const values = createMemo(() => sessionFifoOf(read()));
  const text = ({ key, action, field }: Control) =>
    edits()[key] ?? String(values()[action][field]);
  const error = (control: Control) => seconds(text(control)) === null
    ? `${control.label} must be a whole number from 0 to 4294967295`
    : null;
  const validationError = createMemo(() => {
    for (const row of rows) {
      for (const control of row) {
        const message = error(control);
        if (message) return message;
      }
    }
    return null;
  });
  function edit({ key, action, field }: Control, raw: string) {
    setEdits((previous) => ({ ...previous, [key]: raw }));
    const value = seconds(raw);
    if (value === null) return markDirty();
    const next = sessionFifoOf(read());
    next[action][field] = value;
    write(next);
  }
  return { text, error, validationError, edit, reset: () => setEdits({}) };
}

export function SessionFifoSettings(props: {
  draft: ReturnType<typeof createSessionFifoDraft>;
  disabled: boolean;
}) {
  return (
    <div class="settings-section">
      <div class="settings-section-title">Session FIFO</div>
      <div class="settings-hint">
        Actions run in order within each session. The queue timeout runs from acceptance until
        the action starts, including the inactivity wait. Set it to 0 for no timeout.
        Inactivity starts counting when the action is first in line and restarts after activity.
        Set it to 0 to skip the extra wait.
      </div>
      <For each={rows}>{(row) => (
        <div style={{ display: "flex", "flex-wrap": "wrap", gap: "12px" }}>
          <For each={row}>{(control) => {
            const id = `settings.general.${control.key}`;
            const error = () => props.draft.error(control);
            return (
              <div data-ac-setting={control.key} style={{ flex: "1 1 14rem" }}>
                <label class="settings-field" for={id}>
                  <span class="settings-label">{control.label}</span>
                  <input
                    id={id}
                    data-ac-testid={id}
                    data-ac-role="textbox"
                    class="settings-input"
                    type="text"
                    inputmode="numeric"
                    value={props.draft.text(control)}
                    disabled={props.disabled}
                    aria-invalid={!!error()}
                    aria-describedby={error() ? `${id}.error` : undefined}
                    onInput={(event) => props.draft.edit(control, event.currentTarget.value)}
                  />
                </label>
                <Show when={error()}>
                  <div
                    id={`${id}.error`}
                    data-ac-testid={`${id}.error`}
                    class="settings-hint settings-hint-error"
                  >
                    {error()}
                  </div>
                </Show>
              </div>
            );
          }}</For>
        </div>
      )}</For>
    </div>
  );
}
