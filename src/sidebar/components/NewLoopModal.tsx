import { Component, For, Show, createEffect, createMemo, createSignal, onCleanup } from "solid-js";
import type { AcWorkgroup } from "../../shared/types";
import { LoopAPI } from "../../shared/ipc";
import { projectStore } from "../stores/project";
import {
  busyPolicyFromForceCheckbox,
  sessionStartFromAccumulateCheckbox,
  coordinatorOptionsFromWorkgroups,
  formatLoopNextDue,
  hasFiveCronFields,
  normalizeLoopError,
} from "./loop-modal-helpers";
import { LoopSchedule } from "./LoopSchedule";
import { scheduleSummary } from "./loop-schedule";

type Target = { roomPath: string; workgroup: string; coordinatorName: string };

type PreviewState =
  | { status: "idle"; message: string }
  | { status: "loading"; message: string }
  | { status: "ready"; message: string; value: string; dates: string[] }
  | { status: "error"; message: string };

const NewLoopModal: Component<{
  projectPath: string;
  workgroups: AcWorkgroup[];
  initial?: Target;
  onClose: () => void;
}> = (props) => {
  const coordinatorOptions = createMemo(() => coordinatorOptionsFromWorkgroups(props.workgroups));
  const [name, setName] = createSignal("");
  const [expr, setExpr] = createSignal("");
  const initial = props.initial;
  const [selection, setSelection] = createSignal<Target | string>(initial ?? "");
  const selectedWorkgroup = () => {
    const chosen = selection();
    return typeof chosen === "string" ? chosen : chosen.workgroup;
  };
  const [fixed, setFixed] = createSignal(!!initial);
  let roomSelect: HTMLSelectElement | undefined;
  const [promptBody, setPromptBody] = createSignal("");
  const [enabled, setEnabled] = createSignal(true);
  const [forceInject, setForceInject] = createSignal(false);
  const [accumulate, setAccumulate] = createSignal(false);
  const [error, setError] = createSignal("");
  const [creating, setCreating] = createSignal(false);
  const [preview, setPreview] = createSignal<PreviewState>({ status: "idle", message: "" });
  let previewRequestId = 0;

  function roomIdentity(workgroup: string): Target | undefined {
    const rooms = props.workgroups.filter((room) => room.name === workgroup);
    const room = rooms[0];
    const option = coordinatorOptions().find((item) => item.workgroup === workgroup);
    if (rooms.length !== 1 || !room || !option) return;
    return { roomPath: room.path, workgroup, coordinatorName: option.coordinatorName };
  }

  const selectedOption = createMemo(() =>
    coordinatorOptions().find((item) => item.workgroup === selectedWorkgroup())
  );

  function validSelection() {
    if (!selectedWorkgroup() || !selectedOption()) return false;
    if (!initial) return true;
    const chosen = selection();
    const live = roomIdentity(selectedWorkgroup());
    return typeof chosen !== "string" && !!live && chosen.workgroup === live.workgroup &&
      chosen.roomPath === live.roomPath && chosen.coordinatorName === live.coordinatorName;
  }

  function selectRoom(value: string) {
    setSelection(initial ? roomIdentity(value) ?? "" : value);
    if (roomSelect) roomSelect.value = selectedWorkgroup();
  }

  createEffect(() => {
    if (initial) {
      if (!validSelection()) {
        setFixed(false);
        selectRoom("");
      }
      return;
    }
    const options = coordinatorOptions();
    const only = options[0];
    if (!selectedWorkgroup() && options.length === 1 && only) {
      setSelection(only.workgroup);
    }
  });

  createEffect(() => {
    const value = expr().trim();
    const requestId = ++previewRequestId;
    if (!value) {
      setPreview({ status: "idle", message: "" });
      return;
    }
    if (!hasFiveCronFields(value)) {
      setPreview({
        status: "error",
        message: "Cron expression must have exactly five fields",
      });
      return;
    }

    setPreview({ status: "loading", message: "Checking schedule..." });
    const timer = window.setTimeout(async () => {
      try {
        const result = await LoopAPI.previewCron(value);
        if (requestId !== previewRequestId) return;
        const dates = result.upcoming.map(formatLoopNextDue).filter(Boolean).slice(0, 5);
        const formatted = dates[0];
        setPreview({
          status: "ready",
          value,
          dates,
          message: formatted ? `Next run: ${formatted}` : "No upcoming run found",
        });
      } catch (e) {
        if (requestId !== previewRequestId) return;
        setPreview({
          status: "error",
          message: normalizeLoopError(e, "Invalid cron expression"),
        });
      }
    }, 300);

    onCleanup(() => {
      window.clearTimeout(timer);
      ++previewRequestId;
    });
  });

  const ready = createMemo(() => {
    const state = preview();
    return state.status === "ready" && state.value === expr().trim() ? state : undefined;
  });

  const canCreate = createMemo(() =>
    !!name().trim() && !!promptBody().trim() && validSelection() && !!ready()
  );

  const handleCreate = async () => {
    if (!canCreate() || creating() || !validSelection()) return;
    setCreating(true);
    setError("");
    try {
      await LoopAPI.create(props.projectPath, {
        name: name().trim(),
        expr: expr().trim(),
        workgroup: selectedWorkgroup(),
        promptBody: promptBody(),
        busyCoordinator: busyPolicyFromForceCheckbox(forceInject()),
        sessionStart: sessionStartFromAccumulateCheckbox(accumulate()),
        enabled: enabled(),
      });
      await projectStore.reloadProject(props.projectPath);
      props.onClose();
    } catch (e) {
      console.error("create_loop failed:", e);
      setError(normalizeLoopError(e, "Failed to create Loop"));
      setCreating(false);
    }
  };

  const handleKeyDown = (e: KeyboardEvent) => {
    if (e.key === "Enter" && (e.ctrlKey || e.metaKey) && !e.isComposing) {
      e.preventDefault();
      void handleCreate();
    }
  };

  const handleDocumentKeyDown = (e: KeyboardEvent) => {
    if (e.key === "Escape") props.onClose();
  };

  document.addEventListener("keydown", handleDocumentKeyDown);
  onCleanup(() => document.removeEventListener("keydown", handleDocumentKeyDown));

  return (
    <div class="modal-overlay" role="none" onKeyDown={handleKeyDown}>
      <div class="agent-modal loop-modal">
        <div class="agent-modal-header">
          <span class="agent-modal-title">New Loop</span>
        </div>

        <div class="new-agent-form" style={{ "overflow-y": "auto", "overflow-wrap": "anywhere" }}>
          <div class="new-agent-field">
            <label class="new-agent-label" for="new-loop-name">Name</label>
            <input id="new-loop-name"
              type="text"
              class="entity-input"
              value={name()}
              onInput={(e) => setName(e.currentTarget.value)}
              placeholder="Weekday standup"
              autofocus
              data-ac-testid="loop.new.name"
            />
          </div>

          <div class="new-agent-field">
            <LoopSchedule expr={expr()} onExpr={setExpr} />
            <div aria-live="polite">
              <Show when={preview().message}>
                <div
                  class="loop-preview"
                  classList={{ "loop-preview-error": preview().status === "error" }}
                  data-ac-testid="loop.new.cronPreview"
                >
                  {preview().message}
                </div>
              </Show>
              <Show when={ready()}>
                {(state) => (
                  <div class="new-agent-field">
                    <Show when={scheduleSummary(state().value)}>
                      {(summary) => <span>{summary()}</span>}
                    </Show>
                    <span class="new-agent-label">
                      Próximas ejecuciones ({Intl.DateTimeFormat().resolvedOptions().timeZone})
                    </span>
                    <ol style={{ "padding-left": "1.5em" }}>
                      <For each={state().dates}>{(date) => <li>{date}</li>}</For>
                    </ol>
                  </div>
                )}
              </Show>
            </div>
          </div>

          <div class="new-agent-field">
            <Show when={fixed()} fallback={
              <>
                <label class="new-agent-label" for="new-loop-workgroup">Room Orchestrator</label>
                <select id="new-loop-workgroup"
                  ref={roomSelect}
                  class="entity-select"
                  value={selectedWorkgroup()}
                  onChange={(e) => selectRoom(e.currentTarget.value)}
                  disabled={coordinatorOptions().length === 0}
                  data-ac-testid="loop.new.workgroup"
                >
                  <option value="" disabled>Select an orchestrator...</option>
                  <For each={coordinatorOptions()}>
                    {(option) => (
                      <option value={option.workgroup}
                        selected={option.workgroup === selectedWorkgroup()}
                      >
                        {option.label}
                      </option>
                    )}
                  </For>
                </select>
                <Show when={initial && !selection()}>
                  <div class="new-agent-error">Orchestrator unavailable. Select another room.</div>
                </Show>
                <Show when={!initial && coordinatorOptions().length === 0}>
                  <div class="new-agent-error">
                    A room with a verified orchestrator is required.
                  </div>
                </Show>
              </>
            }>
              <span class="new-agent-label">Room Orchestrator</span>
              <div style={{ display: "flex", "flex-wrap": "wrap", gap: "var(--spacing-sm)" }}>
                <span>{selectedOption()?.label}</span>
                <button type="button" class="new-agent-browse-btn"
                  onClick={() => {
                    setFixed(false);
                    roomSelect?.focus();
                  }}
                >
                  Change room
                </button>
              </div>
            </Show>
          </div>

          <div class="new-agent-field">
            <label class="new-agent-label" for="new-loop-prompt">Prompt</label>
            <textarea id="new-loop-prompt"
              class="entity-textarea loop-prompt-textarea"
              value={promptBody()}
              onInput={(e) => setPromptBody(e.currentTarget.value)}
              placeholder="Prompt to inject into the orchestrator"
              data-ac-testid="loop.new.prompt"
            />
            <div class="entity-textarea-meta">
              <span class="entity-textarea-hint">Ctrl+Enter to create</span>
            </div>
          </div>

          <label class="loop-checkbox-field">
            <input
              type="checkbox"
              checked={enabled()}
              onChange={(e) => setEnabled(e.currentTarget.checked)}
              data-ac-testid="loop.new.enabled"
            />Enabled
          </label>

          <label class="loop-checkbox-field">
            <input
              type="checkbox"
              checked={forceInject()}
              onChange={(e) => setForceInject(e.currentTarget.checked)}
              data-ac-testid="loop.new.forceInject"
            />Force inject even if orchestrator is busy
          </label>

          <label class="loop-checkbox-field">
            <input
              type="checkbox"
              checked={accumulate()}
              onChange={(e) => setAccumulate(e.currentTarget.checked)}
              data-ac-testid="loop.new.accumulate"
            />Continue the previous conversation each run
          </label>

          <div class="entity-textarea-meta">
            <span class="entity-textarea-hint" data-ac-testid="loop.new.scheduleStart">
              The schedule starts when you create this Loop.{" "}
              The first run is counted from that moment.
            </span>
          </div>

          <Show when={creating()}>
            <div class="wizard-loading">Creating Loop...</div>
          </Show>

          <Show when={error()}>
            <div class="new-agent-error">{error()}</div>
          </Show>
        </div>

        <div class="new-agent-footer">
          <button
            type="button"
            class="new-agent-cancel-btn"
            onClick={() => props.onClose()}
            disabled={creating()}
          >
            Cancel
          </button>
          <button
            class="new-agent-create-btn"
            disabled={!canCreate() || creating()}
            onClick={handleCreate}
            data-ac-testid="loop.new.create"
          >
            {creating() ? "Creating..." : "Create"}
          </button>
        </div>
      </div>
    </div>
  );
};

export default NewLoopModal;
