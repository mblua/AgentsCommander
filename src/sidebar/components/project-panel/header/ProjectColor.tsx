import { createEffect, createMemo, createSignal, For, on, onCleanup, Show } from "solid-js";
import {
  editProjectColorPalette,
  getProjectColorPalette,
  listenProjectColorPalette,
  pendingProjectColorCount,
  projectColorStyle,
  validColor,
  validHex,
  type ProjectColor as Color,
  type ProjectColorPalette,
} from "../../../../shared/project-color";

interface Props {
  id: string;
  color: Color | null;
  pending: boolean;
  failed: boolean;
  choose: (color: Color | null) => void;
  reclamp: () => void;
  close: () => void;
}

export function ProjectColor(props: Props) {
  const [open, setOpen] = createSignal(false);
  let trigger!: HTMLButtonElement;

  createEffect(() => {
    props.reclamp();
    if (!open()) return;
    const collapse = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return;
      event.preventDefault();
      event.stopPropagation();
      setOpen(false);
      trigger.focus();
    };
    document.addEventListener("keydown", collapse);
    onCleanup(() => document.removeEventListener("keydown", collapse));
  });

  return (
    <div data-project-color="">
      <style>{`
        [data-project-color] :is(button, input):focus-visible {
          outline: 2px solid var(--sidebar-accent);
          outline-offset: -2px;
        }
        [data-project-color] button:disabled { cursor: not-allowed; }
        [data-project-color] [data-color-actions] {
          display: flex;
          align-items: center;
          flex-wrap: wrap;
        }
        [data-project-color] [data-color-actions] button { width: auto; flex-grow: 1; }
        [data-project-color] [data-color-grid] {
          display: grid;
          grid-template-columns: repeat(4, minmax(0, 1fr));
          gap: var(--spacing-sm);
          padding: var(--spacing-sm);
          max-height: 35vh;
          overflow-y: auto;
        }
        [data-project-color] [data-color-grid] button {
          position: relative;
          width: 100%;
          height: 28px;
          border: 1px solid var(--sidebar-border);
          border-radius: var(--radius-sm);
        }
        [data-project-color] [data-color-grid] .session-context-option {
          justify-content: center;
          padding: 0;
          border-style: dashed;
        }
        [data-project-color] [data-color-grid] button:enabled { cursor: pointer; }
        [data-project-color] [data-color-grid] button:focus-visible {
          outline-color: currentColor;
          outline-offset: -4px;
        }
        [data-project-color] [data-color-badge] {
          position: absolute;
          top: -5px;
          right: -5px;
          padding: 0 3px;
          border-radius: 8px;
          border: 1px solid var(--sidebar-border);
          background: var(--sidebar-surface);
          color: var(--sidebar-fg);
          font: bold 10px/14px var(--font-ui);
        }
        [data-project-color] [data-color-grid] button:disabled { pointer-events: none; }
        [data-project-color] [data-color-grid] button:disabled [data-color-badge] { opacity: 0.7; }
        [data-project-color] [data-color-add] {
          display: flex;
          gap: var(--spacing-xs);
          align-items: center;
          padding: var(--spacing-sm);
        }
        [data-project-color] [data-color-add] input[type=text] { min-width: 0; flex: 1; }
        [data-project-color] [data-color-add] input[type=color] { width: 32px; }
      `}</style>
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
        <Palette {...props} />
      </Show>
    </div>
  );
}

// A palette edit can outlive the menu that started it. Only the lock survives closing.
const [saving, setSaving] = createSignal(false);

function Palette(props: Props) {
  const [snapshot, setSnapshot] = createSignal<ProjectColorPalette>();
  const [loading, setLoading] = createSignal(true);
  const [loadFailed, setLoadFailed] = createSignal(false);
  const [listenFailed, setListenFailed] = createSignal(false);
  const [attempt, setAttempt] = createSignal(0);
  const [editing, setEditing] = createSignal(false);
  const [draft, setDraft] = createSignal<string>();
  const [editError, setEditError] = createSignal("");
  const counts = createMemo(() => new Map(snapshot()?.colors.map(({ color, count }) =>
    [color, count] as const)));
  const busy = () => props.pending || saving();
  const fresh = () => snapshot()?.complete && !loading() && !loadFailed() && !listenFailed()
    && !busy();
  let group!: HTMLDivElement;
  let addButton!: HTMLButtonElement;
  let doneButton!: HTMLButtonElement;
  let closeButton!: HTMLButtonElement;
  let generation = 0;
  let ready = false;
  let disposed = false;
  onCleanup(() => {
    disposed = true;
  });

  const focusSelected = () => {
    group.querySelector<HTMLButtonElement>('[aria-pressed="true"], [aria-label="No color"]')
      ?.focus();
  };

  const refresh = async () => {
    if (!ready || disposed) return;
    const current = ++generation;
    setLoading(true);
    try {
      const next = await getProjectColorPalette();
      if (disposed || current !== generation) return;
      const initialFocus = !snapshot() && !editing()
        && document.activeElement === group.querySelector('[aria-label="No color"]');
      setSnapshot(next);
      setLoadFailed(false);
      if (initialFocus) focusSelected();
    } catch {
      if (!disposed && current === generation) setLoadFailed(true);
    } finally {
      if (!disposed && current === generation) setLoading(false);
    }
  };

  createEffect(on(attempt, () => {
    ready = false;
    setLoading(true);
    setListenFailed(false);
    const stops: (() => void)[] = [];
    let stopped = false;
    onCleanup(() => {
      stopped = true;
      for (const stop of stops) stop();
    });
    const register = async (registration: Promise<() => void>) => {
      try {
        const stop = await registration;
        if (stopped) stop();
        else stops.push(stop);
      } catch {
        if (!stopped) setListenFailed(true);
      }
    };
    void Promise.all(listenProjectColorPalette(refresh).map(register)).then(() => {
      if (stopped) return;
      ready = true;
      void refresh();
    });
  }));

  // Any project can change usage. A local write may settle without a backend event.
  createEffect(on(pendingProjectColorCount, (count, previous) => {
    if (previous !== undefined && count < previous) void refresh();
  }));
  createEffect(on(saving, (pending, previous) => {
    if (!pending && previous) void refresh();
  }));

  const focusEditor = () => (addButton.disabled ? doneButton : addButton).focus();
  createEffect(on(busy, (pending, previous) => {
    if (pending || !previous || document.activeElement !== document.body) return;
    if (editing()) focusEditor();
    else focusSelected();
  }));

  createEffect(on([snapshot, loading, editing, draft, editError], () => props.reclamp()));
  createEffect(on(editing, (edit) => {
    if (edit) focusEditor();
    else if (busy()) closeButton.focus();
    else focusSelected();
  }));

  const edit = async (action: "add" | "remove", color: Color) => {
    if (busy() || !snapshot()) return;
    if (action === "remove" && (!fresh() || counts().get(color) !== 0)) return;
    const current = ++generation;
    setSaving(true);
    setEditError("");
    try {
      const next = await editProjectColorPalette(action, color);
      if (disposed) return;
      if (current === generation) setSnapshot(next);
      if (action === "add") setDraft(undefined);
    } catch {
      if (!disposed) setEditError("Could not " + action + " color. Try again.");
    } finally {
      setSaving(false);
    }
  };

  const add = () => {
    const hex = draft()?.toLowerCase() ?? "";
    if (!validHex(hex)) return setEditError("Use #rrggbb.");
    const color = validColor(hex)!;
    if (counts().has(color)) return setEditError("That color is already in the list.");
    void edit("add", hex);
  };

  return (
    <div ref={group} role="group" aria-label="Project color">
      <Show when={loading() && !snapshot()}>
        <div class="session-context-note" role="status">Loading colors…</div>
      </Show>
      <div data-color-grid="" data-ac-testid={`${props.id}.grid`}>
        <For each={Array.from(counts().keys())}>
          {(token) => {
            const count = () => counts().get(token);
            const plural = () => count() === 1 ? "" : "s";
            const usage = () => fresh()
              ? `Used by ${count()} project${plural()}`
              : "Usage unavailable";
            const title = () => token + " · " + usage();
            const blocked = () => !fresh() || count() !== 0;
            return (
              <div title={title()}>
                <button
                  type="button"
                  title={editing() ? undefined : title()}
                  aria-label={editing() ? "Remove " + token : token}
                  aria-description={usage()}
                  aria-pressed={editing() ? undefined : props.color === token}
                  data-ac-testid={`${props.id}.${token}`}
                  disabled={editing() ? blocked() : busy()}
                  style={projectColorStyle(token)}
                  onClick={() => {
                    if (editing()) void edit("remove", token);
                    else props.choose(token);
                  }}
                >
                  {props.color === token ? "✓" : ""}
                  <Show when={editing() || (fresh() && count())}>
                    <span
                      data-color-badge=""
                      data-ac-testid={`${props.id}.${token}.badge`}
                      aria-hidden="true"
                    >
                      {editing() ? "×" : count()}
                    </span>
                  </Show>
                </button>
              </div>
            );
          }}
        </For>
        <Show when={editing()}>
          <button
            type="button"
            data-ac-testid={`${props.id}.addColor`}
            ref={addButton}
            aria-label="Add color"
            class="session-context-option"
            disabled={saving() || !snapshot()}
            onClick={() => {
              if (draft() === undefined) setDraft("#e11d48");
              group.querySelector<HTMLInputElement>('input[type="text"]')?.focus();
            }}
          >
            +
          </button>
        </Show>
      </div>
      <Show when={loadFailed() || listenFailed() || snapshot()?.complete === false}>
        <div role="alert" class="session-context-error">
          <span>Could not verify color usage.</span>
          <button
            type="button"
            data-ac-testid={`${props.id}.retry`}
            disabled={loading()}
            onClick={() => listenFailed() ? setAttempt(attempt() + 1) : void refresh()}
          >
            Retry
          </button>
        </div>
      </Show>
      <Show when={editing()} fallback={
        <>
          <div data-color-actions="">
            <button
              type="button"
              class="session-context-option"
              aria-label="No color"
              aria-pressed={props.color === null}
              disabled={busy()}
              data-ac-testid={`${props.id}.reset`}
              onClick={() => props.choose(null)}
            >
              No color{props.color === null ? " ✓" : ""}
            </button>
            <button
              type="button"
              data-ac-testid={`${props.id}.close`}
              ref={closeButton}
              class="session-context-option"
              onClick={props.close}
            >
              Close
            </button>
          </div>
          <button
            type="button"
            class="session-context-option"
            data-ac-testid={`${props.id}.edit`}
            onClick={() => setEditing(true)}
          >
            Edit Colors...
          </button>
        </>
      }>
        <Show when={draft() !== undefined}>
          <form data-color-add="" onSubmit={(e) => { e.preventDefault(); add(); }}>
            <input
              type="color"
              data-ac-testid={`${props.id}.picker`}
              aria-label="Color"
              value={projectColorStyle(draft())?.background ?? "#e11d48"}
              disabled={saving()}
              onInput={(e) => { setEditError(""); setDraft(e.currentTarget.value); }}
            />
            <input
              type="text"
              data-ac-testid={`${props.id}.hex`}
              aria-label="Hex"
              size={7}
              value={draft()}
              disabled={saving()}
              onInput={(e) => { setEditError(""); setDraft(e.currentTarget.value); }}
            />
            <button type="submit" data-ac-testid={`${props.id}.add`} disabled={busy()}>
              Add
            </button>
          </form>
        </Show>
        <div class="session-context-note">Colors in use can't be removed.</div>
        <button
          type="button"
          data-ac-testid={`${props.id}.done`}
          ref={doneButton}
          class="session-context-option"
          onClick={() => {
            setDraft(undefined);
            setEditError("");
            setEditing(false);
          }}
        >
          Done
        </button>
      </Show>
      <Show when={editError()}>
        <div role="alert" class="session-context-error">{editError()}</div>
      </Show>
      <Show when={props.failed}>
        <div role="alert" class="session-context-error">Could not save color. Try again.</div>
      </Show>
    </div>
  );
}
