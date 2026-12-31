import { For, Show, createMemo, createSignal } from "solid-js";
import { intervals, pad, parseSchedule, presets, scheduleExpr, weekdays } from "./loop-schedule";
import type { Schedule } from "./loop-schedule";

const tabs = ["Presets", "Frequency", "Custom cron"] as const;
const kinds = ["Every", "Daily", "Weekly", "Monthly"] as const;
const minutes = Array.from({ length: 12 }, (_, i) => i * 5);
const monthDays = Array.from({ length: 31 }, (_, i) => i + 1);
const row = {
  display: "flex",
  "flex-wrap": "wrap",
  "align-items": "end",
  "max-width": "100%",
  gap: "var(--spacing-sm)",
} as const;

function buttonClass(active: boolean) {
  return active ? "new-agent-create-btn" : "new-agent-cancel-btn";
}

function NumberField(props: {
  label: string;
  choices: number[];
  value: number;
  padded?: boolean;
  onChange: (n: number) => void;
}) {
  return (
    <label class="new-agent-field">
      <span class="new-agent-label">{props.label}</span>
      <select
        class="entity-select"
        value={props.value}
        onChange={(e) => props.onChange(Number(e.currentTarget.value))}
      >
        <For each={props.choices}>
          {(n) => <option value={n}>{props.padded ? pad(n) : n}</option>}
        </For>
      </select>
    </label>
  );
}

function every(unit: "minutes" | "hours"): Schedule {
  return { kind: "Every", unit, count: unit === "hours" ? 2 : 15, minute: 0 };
}

export function LoopSchedule(props: { expr: string; onExpr: (value: string) => void }) {
  const [tab, setTab] = createSignal<typeof tabs[number]>("Custom cron");
  const [draft, setDraft] = createSignal<Schedule>(every("minutes"));
  const buttons: HTMLButtonElement[] = [];
  const represented = createMemo(() => {
    const parsed = parseSchedule(props.expr);
    if (parsed?.kind === "Every" && !minutes.includes(parsed.minute)) return null;
    return parsed;
  });
  const preserved = () => !!props.expr.trim() && !represented();

  function selectTab(index: number) {
    const next = tabs[index];
    if (!next) return;
    const parsed = represented();
    if (next === "Frequency" && parsed) setDraft(parsed);
    setTab(next);
    buttons[index]?.focus();
  }

  function navigate(event: KeyboardEvent, index: number) {
    const keys: Record<string, number> = {
      ArrowLeft: (index + tabs.length - 1) % tabs.length,
      ArrowRight: (index + 1) % tabs.length,
      Home: 0,
      End: tabs.length - 1,
    };
    const next = keys[event.key];
    if (typeof next !== "number") return;
    event.preventDefault();
    selectTab(next);
  }

  function edit(next: Schedule) {
    setDraft(next);
    if (!preserved()) props.onExpr(scheduleExpr(next));
  }

  function changeKind(kind: string) {
    const current = draft();
    const time = current.kind === "Every" ? "09:00" : current.time;
    switch (kind) {
      case "Every": return edit(every("minutes"));
      case "Daily": return edit({ kind, time });
      case "Weekly": return edit({ kind, time, days: [1, 2, 3, 4, 5] });
      case "Monthly": return edit({ kind, time, day: 1 });
    }
  }

  function toggleDay(day: number) {
    const current = draft();
    if (current.kind !== "Weekly") return;
    const days = current.days.includes(day)
      ? current.days.filter((d) => d !== day)
      : [...current.days, day];
    if (days.length) edit({ ...current, days });
  }

  function controls<K extends Schedule["kind"]>(kind: K) {
    const current = draft();
    return current.kind === kind ? current as Extract<Schedule, { kind: K }> : null;
  }

  return (
    <div class="new-agent-field">
      <span class="new-agent-label" id="new-loop-schedule">Schedule</span>
      <div role="tablist" aria-labelledby="new-loop-schedule" style={row}>
        <For each={tabs}>
          {(label, i) => (
            <button
              type="button"
              role="tab"
              ref={(button) => { buttons[i()] = button; }}
              id={`schedule-tab-${i()}`}
              aria-selected={tab() === label}
              aria-controls={`schedule-panel-${i()}`}
              class={buttonClass(tab() === label)}
              tabIndex={tab() === label ? 0 : -1}
              onClick={() => selectTab(i())}
              onKeyDown={(e) => navigate(e, i())}
            >
              {label}
            </button>
          )}
        </For>
      </div>

      <div role="tabpanel" id="schedule-panel-0" aria-labelledby="schedule-tab-0"
        hidden={tab() !== "Presets"}
      >
        <div style={row}>
          <For each={presets}>
            {(preset) => (
              <button
                type="button"
                class={buttonClass(props.expr === preset.expr)}
                aria-pressed={props.expr === preset.expr}
                onClick={() => props.onExpr(preset.expr)}
              >
                {preset.label}
              </button>
            )}
          </For>
        </div>
      </div>

      <div role="tabpanel" id="schedule-panel-1" aria-labelledby="schedule-tab-1"
        hidden={tab() !== "Frequency"}
      >
        <div style={row}>
          <label class="new-agent-field">
            <span class="new-agent-label">Frequency</span>
            <select class="entity-select" value={draft().kind}
              onChange={(e) => changeKind(e.currentTarget.value)}
            >
              <For each={kinds}>{(kind) => <option>{kind}</option>}</For>
            </select>
          </label>

          <Show when={controls("Every")}>
            {(current) => (
              <>
                <NumberField label="Interval" choices={intervals[current().unit]}
                  value={current().count} onChange={(count) => edit({ ...current(), count })}
                />
                <label class="new-agent-field">
                  <span class="new-agent-label">Unit</span>
                  <select class="entity-select" value={current().unit}
                    onChange={(e) => edit(every(e.currentTarget.value === "hours"
                      ? "hours" : "minutes"))}
                  >
                    <option>minutes</option>
                    <option>hours</option>
                  </select>
                </label>
                <Show when={current().unit === "hours"}>
                  <NumberField label="Minute" choices={minutes} padded
                    value={current().minute} onChange={(minute) => edit({ ...current(), minute })}
                  />
                </Show>
              </>
            )}
          </Show>

          <Show when={controls("Weekly")}>
            {(current) => (
              <div style={row} role="group" aria-label="Days">
                <For each={weekdays}>
                  {({ day, label }) => (
                    <button
                      type="button"
                      class={buttonClass(current().days.includes(day))}
                      aria-pressed={current().days.includes(day)}
                      onClick={() => toggleDay(day)}
                    >
                      {label}
                    </button>
                  )}
                </For>
              </div>
            )}
          </Show>

          <Show when={controls("Monthly")}>
            {(current) => (
              <NumberField label="Day" choices={monthDays} value={current().day}
                onChange={(day) => edit({ ...current(), day })}
              />
            )}
          </Show>
          <Show when={draft().kind !== "Every"}>
            <label class="new-agent-field">
              <span class="new-agent-label">Time</span>
              <input type="time" class="entity-input"
                value={controls("Daily")?.time ?? controls("Weekly")?.time
                  ?? controls("Monthly")?.time ?? ""}
                onInput={(e) => {
                  const current = draft();
                  if (current.kind !== "Every") edit({ ...current, time: e.currentTarget.value });
                }}
              />
            </label>
          </Show>
          <Show when={!represented()}>
            <Show when={preserved()}><span>Custom cron preserved</span></Show>
            <button type="button" class="new-agent-browse-btn"
              disabled={!scheduleExpr(draft())}
              onClick={() => props.onExpr(scheduleExpr(draft()))}
            >
              Use frequency
            </button>
          </Show>
        </div>
      </div>

      <div role="tabpanel" id="schedule-panel-2" aria-labelledby="schedule-tab-2"
        hidden={tab() !== "Custom cron"}
      >
        <div class="new-agent-field">
          <label class="new-agent-label" for="new-loop-cron">Cron</label>
          <input id="new-loop-cron"
            type="text"
            class="entity-input"
            value={props.expr}
            onInput={(e) => props.onExpr(e.currentTarget.value)}
            placeholder="0 9 * * 1-5"
            data-ac-testid="loop.new.cron"
          />
        </div>
      </div>
      <Show when={tab() !== "Custom cron"}>
        <div style={row}>
          <label class="new-agent-label" for="new-loop-expression">Cron</label>
          <output id="new-loop-expression" style={{ "overflow-wrap": "anywhere" }}>
            {props.expr}
          </output>
        </div>
      </Show>
    </div>
  );
}
