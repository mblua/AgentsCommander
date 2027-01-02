// The helper programs of a Coding Agent card that do not block response close.
// Controlled: the modal owns the list; each row keeps only the check of its own pattern.
import {
  type Component, Index, Show, createEffect, createMemo, createSignal, onCleanup,
} from "solid-js";
import { SettingsAPI } from "../../../shared/ipc";
import {
  MAX_HELPER_PATTERN_BYTES, MAX_RESPONSE_CLOSE_HELPERS, isResponseCloseHelper,
} from "../../../shared/response-close-helpers";
import type { ResponseCloseHelperEntry, ResponseCloseHelperPreview } from "../../../shared/types";

/** How long a pattern stays unchanged before the backend checks it. */
export const HELPER_CHECK_DEBOUNCE_MS = 300;

const BROAD_TEXT = "Very broad pattern: it also matches ordinary programs, such as shells or "
  + "interpreters. The session could close while they still work.";

const previewText = ({ error, broad }: ResponseCloseHelperPreview): string => {
  if (error !== null) return `This rule is ignored. ${error}`;
  return broad ? BROAD_TEXT : "";
};

interface HelperRowProps {
  entry: ResponseCloseHelperEntry;
  onChange: (next: ResponseCloseHelperEntry) => void;
  onRemove: () => void;
  testid: string;
}

const HelperRow: Component<HelperRowProps> = (props) => {
  const helper = () => (isResponseCloseHelper(props.entry) ? props.entry : null);
  const pattern = createMemo(() => helper()?.pattern ?? "");
  const [status, setStatus] = createSignal("");

  createEffect(() => {
    const checked = pattern();
    setStatus("");
    if (checked.trim() === "") return;
    // A late answer for an older pattern must not show next to the current one.
    let current = true;
    const show = (text: string) => {
      if (current) setStatus(text);
    };
    const timer = setTimeout(() => {
      SettingsAPI.previewResponseCloseHelper(checked).then(
        (preview) => show(previewText(preview)),
        (err: unknown) => show(
          `Could not check this pattern: ${err instanceof Error ? err.message : String(err)}`,
        ),
      );
    }, HELPER_CHECK_DEBOUNCE_MS);
    onCleanup(() => {
      current = false;
      clearTimeout(timer);
    });
  });

  const removeButton = () => (
    <button
      type="button"
      class="settings-row-btn"
      onClick={() => props.onRemove()}
      data-ac-testid={`${props.testid}.remove`}
      data-ac-role="button"
    >
      Remove
    </button>
  );

  return (
    <Show
      when={helper()}
      fallback={
        <div class="settings-field">
          <div class="settings-hint settings-hint-warning">
            This rule is not readable and is ignored: {JSON.stringify(props.entry)}
          </div>
          <div class="settings-checkbox-field">{removeButton()}</div>
        </div>
      }
    >
      {(rule) => (
        <div class="settings-field">
          <div class="settings-checkbox-field">
            <label class="settings-checkbox-field">
              <input
                type="checkbox"
                class="settings-checkbox"
                checked={rule().enabled}
                onChange={(e) => props.onChange({ ...rule(), enabled: e.currentTarget.checked })}
                data-ac-testid={`${props.testid}.enabled`}
                data-ac-role="checkbox"
                data-ac-state={rule().enabled ? "checked" : "unchecked"}
              />
              <span>Enabled</span>
            </label>
            {removeButton()}
          </div>
          <input
            class="settings-input"
            value={rule().pattern}
            onInput={(e) => props.onChange({ ...rule(), pattern: e.currentTarget.value })}
            maxLength={MAX_HELPER_PATTERN_BYTES}
            spellcheck={false}
            aria-label="Program name pattern"
            data-ac-testid={`${props.testid}.pattern`}
            data-ac-role="textbox"
          />
          <Show when={status()}>
            <div
              class="settings-hint settings-hint-warning"
              data-ac-testid={`${props.testid}.status`}
              data-ac-role="status"
            >
              {status()}
            </div>
          </Show>
        </div>
      )}
    </Show>
  );
};

export interface ResponseCloseHelpersFieldsProps {
  helpers: ResponseCloseHelperEntry[] | undefined;
  onChange: (next: ResponseCloseHelperEntry[]) => void;
  testid: string;
}

export const ResponseCloseHelpersFields: Component<ResponseCloseHelpersFieldsProps> = (props) => {
  const testid = () => `${props.testid}.responseCloseHelpers`;
  const entries = () => props.helpers ?? [];
  return (
    <div class="settings-field" data-ac-testid={testid()} data-ac-role="group">
      <span class="settings-label">Helpers that do not block response close (Linux)</span>
      {/* <Index>, not <For>: each key replaces the entry, and <For> would drop the focus. */}
      <Index each={entries()}>
        {(entry, n) => (
          <HelperRow
            entry={entry()}
            onChange={(next) => props.onChange(entries().map((old, i) => (i === n ? next : old)))}
            onRemove={() => props.onChange(entries().filter((_, i) => i !== n))}
            testid={`${testid()}.${n}`}
          />
        )}
      </Index>
      <button
        type="button"
        class="settings-add-btn"
        disabled={entries().length >= MAX_RESPONSE_CLOSE_HELPERS}
        onClick={() => props.onChange([...entries(), { pattern: "", enabled: true }])}
        data-ac-testid={`${testid()}.add`}
        data-ac-role="button"
      >
        Add helper
      </button>
      <Show when={entries().length > MAX_RESPONSE_CLOSE_HELPERS}>
        <div
          class="settings-hint settings-hint-warning"
          data-ac-testid={`${testid()}.tooMany`}
          data-ac-role="status"
        >
          More than {MAX_RESPONSE_CLOSE_HELPERS} rules: none of them is applied. Remove some.
        </div>
      </Show>
      <div class="settings-hint">
        Programs this agent starts and keeps open, such as an MCP server. Each pattern is a
        regular expression that must match the whole file name of the program. A helper is
        ignored only while it is a direct child of the agent, still connected to it, and has
        no child processes.
      </div>
    </div>
  );
};
