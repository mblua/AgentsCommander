import { createEffect, createSignal, For, Show } from "solid-js";
import {
  projectColors,
  projectColorStyle,
  type ProjectColor as Color,
} from "../../../../shared/project-color";

interface Props {
  id: string;
  color: Color | null;
  pending: boolean;
  failed: boolean;
  choose: (color: Color | null) => void;
  reclamp: () => void;
}

export function ProjectColor(props: Props) {
  const [open, setOpen] = createSignal(false);
  let trigger!: HTMLButtonElement;
  let palette!: HTMLDivElement;

  createEffect(() => {
    if (open()) {
      props.reclamp();
      const selected = palette.querySelector<HTMLButtonElement>('[aria-pressed="true"]');
      if (!props.pending) selected?.focus();
      else trigger.focus();
    } else {
      props.reclamp();
    }
  });

  return (
    <div
      onKeyDown={(event) => {
        if (event.key !== "Escape" || !open()) return;
        event.preventDefault();
        event.stopPropagation();
        setOpen(false);
        trigger.focus();
      }}
    >
      <button
        type="button"
        ref={trigger}
        class="session-context-option"
        data-ac-testid={props.id}
        aria-expanded={open()}
        onClick={() => setOpen(!open())}
      >
        Project color...
      </button>
      <Show when={open()}>
        <div ref={palette} role="group" aria-label="Project color">
          <div
            style={{
              display: "grid",
              "grid-template-columns": "repeat(4, minmax(0, 1fr))",
              gap: "var(--spacing-xs)",
              padding: "var(--spacing-sm)",
            }}
          >
            <For each={Object.keys(projectColors) as Color[]}>
              {(token) => (
                <button
                  type="button"
                  title={token}
                  aria-label={token}
                  aria-pressed={props.color === token}
                  data-ac-testid={`${props.id}.${token}`}
                  disabled={props.pending}
                  style={{
                    ...projectColorStyle(token),
                    height: "28px",
                    border: "1px solid var(--sidebar-border)",
                    "border-radius": "var(--radius-sm)",
                    cursor: props.pending ? "wait" : "pointer",
                  }}
                  onClick={() => props.choose(token)}
                >
                  {props.color === token ? "✓" : ""}
                </button>
              )}
            </For>
          </div>
          <button
            type="button"
            class="session-context-option"
            aria-label="No color"
            aria-pressed={props.color === null}
            disabled={props.pending}
            data-ac-testid={`${props.id}.reset`}
            onClick={() => props.choose(null)}
          >
            No color{props.color === null ? " ✓" : ""}
          </button>
          <Show when={props.failed}>
            <div role="alert" class="session-context-option" style={{ "white-space": "normal" }}>
              Could not save color. Try again.
            </div>
          </Show>
        </div>
      </Show>
    </div>
  );
}
