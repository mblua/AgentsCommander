import { createEffect, createSignal } from "solid-js";
import type { AcWorkgroup } from "../../../../shared/types";
import { TaskAPI } from "../../../../shared/ipc";
import { projectStore } from "../../../stores/project";
import { findReplicaSession as replicaSession } from "../../room-session";
import { isSessionLive } from "../rows/Identity";
import type { TitlePosition } from "../menus/MenuPosition";

interface TaskTitleProps {
  position: TitlePosition;
  resolveWorkgroupSessionId: (wg: AcWorkgroup) => string | null;
}

export function createTaskTitle({ resolveWorkgroupSessionId, position }: TaskTitleProps) {
  const { replicaCtxMenu, closeReplicaCtxMenu, reclampReplicaCtxMenu } = position;

  // Inline TASK-title editor state (shared by both menu branches;
  // only one menu is ever open). titleEdit pins the raw wg.path + the
  // resolved live-session id at click time, so guards compare strings,
  // never menu/room object identity (positionReplicaCtxMenu rewrites the
  // menu object on every reclamp; store events replace room objects).
  const [titleEdit, setTitleEdit] = createSignal<{
    wgPath: string;
    sessionId: string | null;
  } | null>(null);
  const [titleDraft, setTitleDraft] = createSignal("");
  const [titleBusy, setTitleBusy] = createSignal(false);
  const [titleError, setTitleError] = createSignal<string | null>(null);
  // Monotonic invocation epoch (the invocation token): every
  // startReplicaTitleEdit captures the current value after setting state;
  // resetTitleEditState() bumps it, so menu close, menu replacement, and
  // cancel invalidate every in-flight getTitle continuation SYNCHRONOUSLY
  // (no microtask window). A stale continuation must never touch shared
  // editor state that a newer editor owns.
  let titleEditEpoch = 0;
  const resetTitleEditState = () => {
    titleEditEpoch += 1;
    setTitleEdit(null);
    setTitleDraft("");
    setTitleBusy(false);
    setTitleError(null);
  };
  // The reset effect fires on menu CLOSE (the null
  // transition). Menu REPLACEMENT (never through null) is covered by
  // the resetTitleEditState() calls in both menu-open handlers; the render
  // guard in the editor JSX is the structural third net.
  createEffect(() => {
    if (!replicaCtxMenu()) resetTitleEditState();
  });

  const clearReplicaTaskTitle = async (wg: AcWorkgroup) => {
    closeReplicaCtxMenu();
    const sessionId = resolveWorkgroupSessionId(wg);
    try {
      if (sessionId) {
        await TaskAPI.clean(sessionId);
      } else {
        await TaskAPI.cleanAt(wg.path);
      }
      await projectStore.refreshTaskSnapshot(wg.path);
    } catch (e) {
      console.error("Failed to clear task title:", e);
    }
  };

  // Liveness-aware session resolution for the EDITOR only. The
  // broom keeps the existing resolveWorkgroupSessionId (first non-inactive
  // id, live or not). An exited/dropped session would make the
  // session-based commands reject with "session not found", so the editor
  // falls through to the path-based task_set_title_at for those workgroups.
  const resolveLiveWorkgroupSessionId = (wg: AcWorkgroup): string | null => {
    for (const peer of wg.agents) {
      const s = replicaSession(wg, peer);
      if (s && !s.id.startsWith("inactive-") && isSessionLive(s)) return s.id;
    }
    return null;
  };

  const startReplicaTitleEdit = async (wg: AcWorkgroup) => {
    const sessionId = resolveLiveWorkgroupSessionId(wg);
    setTitleError(null);
    setTitleDraft(wg.taskTitle ?? "");
    setTitleEdit({ wgPath: wg.path, sessionId });
    // Invocation token. Each start bumps the epoch; any
    // later resetTitleEditState() (menu close, replacement, cancel) or
    // newer start bumps it again, so this invocation detects staleness
    // with zero microtask window - including same-room-same-session
    // double-clicks.
    const epoch = ++titleEditEpoch;
    const stillCurrent = () =>
      titleEditEpoch === epoch &&
      !!titleEdit() &&
      titleEdit()!.wgPath === wg.path &&
      titleEdit()!.sessionId === sessionId;
    if (sessionId) {
      setTitleBusy(true);
      try {
        const fromBackend = await TaskAPI.getTitle(sessionId);
        // Stale: bail BEFORE any shared-state mutation.
        if (!stillCurrent()) return;
        if (fromBackend !== null && fromBackend !== undefined) {
          setTitleDraft(fromBackend);
        }
      } catch (err) {
        // Stale: never reset a newer editor's state.
        if (!stillCurrent()) return;
        resetTitleEditState();
        setTitleError(String(err));
        return;
      } finally {
        // Busy belongs to the CURRENT invocation only; a stale continuation
        // must not clear a newer invocation's busy flag.
        if (stillCurrent()) setTitleBusy(false);
      }
    }
    if (!stillCurrent()) return;
    // The editor grows the menu: re-clamp so it stays inside the viewport.
    reclampReplicaCtxMenu();
  };

  const saveReplicaTitle = async () => {
    const target = titleEdit();
    if (!target) return;
    const title = titleDraft().trim();
    if (!title) {
      setTitleError("Title cannot be empty.");
      return;
    }
    setTitleBusy(true);
    setTitleError(null);
    try {
      if (target.sessionId) {
        await TaskAPI.setTitle(target.sessionId, title);
      } else {
        await TaskAPI.setTitleAt(target.wgPath, title);
      }
      await projectStore.refreshTaskSnapshot(target.wgPath);
      // Close only if the same workgroup's menu is still open (raw path
      // equality - store events replace room objects, so reference identity
      // would fail right after the save event lands).
      if (replicaCtxMenu() && replicaCtxMenu()!.wg.path === target.wgPath) {
        closeReplicaCtxMenu();
      }
    } catch (e) {
      console.error("Failed to edit task title:", e);
      setTitleError(String(e));
    } finally {
      setTitleBusy(false);
    }
  };

  const cancelReplicaTitleEdit = () => {
    resetTitleEditState();
  };

  const renderReplicaTaskTitleEditor = ({
    presentationRole,
    testIdPrefix,
  }: {
    presentationRole?: "presentation";
    testIdPrefix: () => string;
  }) => (
    <div
      class="session-context-title-edit"
      role={presentationRole}
      onClick={(e) => e.stopPropagation()}
    >
      <input
        data-ac-testid={`${testIdPrefix()}.editTaskTitle.input`}
        ref={(el) =>
          requestAnimationFrame(() => {
            el.focus();
            el.select();
          })
        }
        class="session-context-title-input"
        value={titleDraft()}
        onInput={(e) => setTitleDraft(e.currentTarget.value)}
        onKeyDown={(e) => {
          // Strictly required: keydown is not covered by the
          // container's onClick, and the window keydown dismiss
          // fires on Escape. Escape must cancel the editor, not
          // close the whole menu.
          e.stopPropagation();
          if (e.key === "Enter") {
            e.preventDefault();
            if (!titleBusy()) void saveReplicaTitle();
          } else if (e.key === "Escape") {
            e.preventDefault();
            cancelReplicaTitleEdit();
          }
        }}
        placeholder="Title"
        disabled={titleBusy()}
      />
      <button
        data-ac-testid={`${testIdPrefix()}.editTaskTitle.save`}
        class="session-context-title-btn save"
        onClick={(e) => {
          e.stopPropagation();
          void saveReplicaTitle();
        }}
        disabled={titleBusy() || !titleDraft().trim()}
        type="button"
      >
        Save
      </button>
      <button
        data-ac-testid={`${testIdPrefix()}.editTaskTitle.cancel`}
        class="session-context-title-btn cancel"
        onClick={(e) => {
          e.stopPropagation();
          cancelReplicaTitleEdit();
        }}
        disabled={titleBusy()}
        type="button"
      >
        Cancel
      </button>
    </div>
  );

  return {
    resetTitleEditState,
    titleEdit,
    startReplicaTitleEdit,
    renderReplicaTaskTitleEditor,
    titleError,
    clearReplicaTaskTitle,
  };
}

export type TaskTitle = ReturnType<typeof createTaskTitle>;
