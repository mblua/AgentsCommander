import { Show, createEffect, onCleanup, untrack } from "solid-js";
import { Portal } from "solid-js/web";
import { SessionAPI } from "../../shared/ipc";
import { launchErrorMessage } from "../../shared/launch-errors";
import { toastStore } from "../../shared/stores/toasts";
import type { AcAgentReplica, AcWorkgroup, Session } from "../../shared/types";
import { projectStore } from "../stores/project";
import { normalizeProjectPathForCompare } from "../stores/project-refresh";
import { unleashedReplicasStore, type UnleashInit } from "../stores/unleashed-replicas";
import AgentPickerModal, { type AgentPickerSelection } from "./AgentPickerModal";
import UnleashConfirmModal from "./UnleashConfirmModal";
import { buildGitRepos, replicaScopeContext, showSessionTerminal } from "./replica-launch";
import { automationIdPart } from "./replica-repo-badges";
import {
  findReplicaSession,
  hasSessionInFolder,
  replicaSessionName,
} from "./room-session-source";

const fail = (message: string) => toastStore.error(message);
const warn = (message: string) => toastStore.warning(message);
const detail = (e: unknown) => launchErrorMessage(e);

const failUnavailable = (name: string) =>
  warn(
    `${name} is no longer available. ` +
      "This action did not change Unleash or create a session."
  );

const failBusy = (name: string) =>
  warn(
    `Another Unleash or Leash action is in progress for ${name}. ` +
      "This action did not change Unleash or create a session. " +
      "Try again when it finishes."
  );

/** Clears the flag of a replica whose folder has no listed session. Never throws. */
async function leashWithoutSession(path: string, name: string): Promise<void> {
  if (!unleashedReplicasStore.beginChange(path)) {
    failBusy(name);
    return;
  }
  try {
    let sessions: Session[];
    try {
      // Always a fresh backend read: the sidebar cache can be stale.
      sessions = await SessionAPI.list();
    } catch (e) {
      fail(
        `Could not check whether ${name} has a session: ${detail(e)}. ` +
          "This action did not change Unleash."
      );
      return;
    }
    if (hasSessionInFolder(path, sessions)) {
      warn(
        `A session was found in ${name}'s folder. This action did not change Unleash. ` +
          "If the row's menu offers Restart Session and Leash, choose Leash there; " +
          "it also restarts the session. Otherwise, close that session and try again."
      );
      return;
    }
    // No await between the check above and this call.
    try {
      await unleashedReplicasStore.set(path, false);
    } catch (e) {
      fail(`Could not confirm that Leash was saved for ${name}: ${detail(e)}`);
    }
  } finally {
    unleashedReplicasStore.endChange(path);
  }
}

/** Plain function, not a memo: `startUnleashed` outlives the dialog and picker. */
function resolveInit(i: UnleashInit): { room: AcWorkgroup; replica: AcAgentReplica } | null {
  const same = (a: string, b: string) =>
    normalizeProjectPathForCompare(a) === normalizeProjectPathForCompare(b);
  const project = projectStore.projects.find((p) => same(p.path, i.projectPath));
  const room = project?.workgroups.find((w) => same(w.path, i.roomPath));
  const replica = room?.agents.find((a) => same(a.path, i.replicaPath));
  return room && replica ? { room, replica } : null;
}

async function hasSession(target: UnleashInit): Promise<boolean> {
  const sessions = await SessionAPI.list();
  // Resolve again after the await; callers have handled a missing replica.
  const now = resolveInit(target);
  return !!now && !!findReplicaSession(now.room, now.replica, sessions);
}

/** Stores the flag, runs check 2 and creates once. The caller holds the guard. */
async function storeAndCreate(
  attempt: UnleashInit,
  selection: AgentPickerSelection
): Promise<Session | null> {
  const name = attempt.replicaName;
  try {
    await unleashedReplicasStore.set(attempt.replicaPath, true);
  } catch (e) {
    fail(
      `Could not confirm that Unleash was turned on for ${name}: ${detail(e)}. ` +
        "This action did not create a session."
    );
    return null;
  }
  let found: boolean;
  try {
    found = await hasSession(attempt);
  } catch (e) {
    fail(
      `Unleash was turned on for ${name}, but its sessions could not be checked: ` +
        `${detail(e)}. This action did not create a session.`
    );
    return null;
  }
  const now = resolveInit(attempt);
  if (!now) {
    warn(
      `${name} is no longer available. ` +
        "Unleash was turned on earlier, but this action did not create a session."
    );
    return null;
  }
  if (found) {
    warn(
      `Unleash was turned on for ${name}, but a session was then found. ` +
        "This action did not create another one. If the row still shows the " +
        "Unleash halo, use Restart Session to apply Unleash."
    );
    return null;
  }
  // No await between check 2 and this call. Never retried.
  try {
    return await SessionAPI.create({
      cwd: now.replica.path,
      sessionName: replicaSessionName(now.room, now.replica),
      agentId: selection.agent.id,
      requestedProfile: selection.requestedProfile,
      gitRepos: buildGitRepos(now.replica),
    });
  } catch (e) {
    fail(`Unleash was turned on for ${name}, but starting it returned an error: ${detail(e)}`);
    return null;
  }
}

/** Runs after the picker saved the selection. Never throws to the picker. */
async function startUnleashed(
  attempt: UnleashInit,
  selection: AgentPickerSelection
): Promise<void> {
  const isCurrent = () => unleashedReplicasStore.init() === attempt;
  const { replicaName: name, replicaPath: path } = attempt;
  if (!isCurrent()) return;
  let found: boolean;
  try {
    found = await hasSession(attempt);
  } catch (e) {
    if (!isCurrent()) return;
    unleashedReplicasStore.closeInit();
    fail(
      `Could not check whether ${name} already has a session: ${detail(e)}. ` +
        "This action did not change Unleash or create a session."
    );
    return;
  }
  // Keep everything from here to the store call free of awaits.
  if (!isCurrent()) return;
  const available = resolveInit(attempt) !== null;
  unleashedReplicasStore.closeInit();
  if (found) {
    warn(
      `A session was found for ${name}. ` +
        "This action did not change Unleash or create a session. " +
        "Use that session's menu instead."
    );
    return;
  }
  if (!available) {
    failUnavailable(name);
    return;
  }
  if (!unleashedReplicasStore.beginChange(path)) {
    failBusy(name);
    return;
  }
  let created: Session | null;
  try {
    created = await storeAndCreate(attempt, selection);
  } finally {
    unleashedReplicasStore.endChange(path);
  }
  if (!created) return;
  // The guard is already free: a slow focus must not block Leash.
  try {
    await showSessionTerminal(created.id);
  } catch (e) {
    fail(`${name} was started, but its terminal could not be shown: ${detail(e)}`);
  }
}

/** The Unleash/Leash item at the end of the menu of a replica without a session. */
export function UnleashInitItem(props: {
  projectPath: string;
  roomPath: string;
  replica: AcAgentReplica;
  close: () => void;
}) {
  const unleashed = () => unleashedReplicasStore.isUnleashed(props.replica);
  return (
    <button
      class="session-context-option context-option-danger"
      data-ac-testid={`replica.inactive.${automationIdPart(props.replica.path)}.menu.unleash`}
      data-ac-role="menuitem"
      data-ac-state={unleashed() ? "unleashed" : "leashed"}
      onClick={() => {
        // Copied first: closing the menu disposes these props.
        const { projectPath, roomPath, replica } = props;
        props.close();
        if (unleashedReplicasStore.isUnleashed(replica)) {
          void leashWithoutSession(replica.path, replica.name);
        } else {
          unleashedReplicasStore.openInit({
            projectPath,
            roomPath,
            replicaPath: replica.path,
            replicaName: replica.name,
            stage: "confirm",
          });
        }
      }}
    >
      <span class="session-context-option-icon" aria-hidden="true">&#x26D3;</span>{" "}
      {unleashed() ? "Leash" : "Unleash"}
    </button>
  );
}

/** The dialog and picker, mounted once at the stable ProjectPanel root. */
export function UnleashInitHost() {
  const { init, openInit, closeInit } = unleashedReplicasStore;
  const atStage = (stage: UnleashInit["stage"]) => {
    const current = init();
    return current?.stage === stage ? current : null;
  };
  const pickerTarget = () => {
    const current = atStage("picker");
    return current && resolveInit(current);
  };

  createEffect(() => {
    const current = init();
    if (!current || resolveInit(current)) return;
    closeInit();
    untrack(() => failUnavailable(current.replicaName));
  });
  onCleanup(closeInit);

  return (
    <>
      <Show when={atStage("confirm")}>
        {(current) => (
          <Portal>
            <UnleashConfirmModal
              replicaName={current().replicaName}
              startsAgent
              busy={false}
              onCancel={closeInit}
              onConfirm={() => {
                const confirmed = init();
                if (confirmed) openInit({ ...confirmed, stage: "picker" });
              }}
            />
          </Portal>
        )}
      </Show>
      {/* Not keyed: a refresh updates the props without remounting the picker. */}
      <Show when={pickerTarget()}>
        {(target) => {
          const attempt = untrack(init)!;
          return (
            <Portal>
              <AgentPickerModal
                sessionName={replicaSessionName(target().room, target().replica)}
                agentPath={target().replica.path}
                currentAgentId={
                  target().replica.currentCodingAgentId ?? target().replica.preferredAgentId
                }
                currentRequestedProfile={target().replica.currentProfile ?? null}
                scopeContext={replicaScopeContext(target().room, target().replica)}
                onSelect={(selection) => startUnleashed(attempt, selection)}
                onClose={closeInit}
              />
            </Portal>
          );
        }}
      </Show>
    </>
  );
}
