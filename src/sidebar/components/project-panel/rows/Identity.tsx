import { Accessor, Component } from "solid-js";
import type {
  AcWorkgroup,
  AcAgentReplica,
  Session,
  SessionRepo,
  BlockerReport,
  AppSettings,
  CoManagedState,
  OffReason,
} from "../../../../shared/types";
import { projectStore } from "../../../stores/project";
import { remoteActivityStore } from "../../../stores/remote-activity";
import { normalizeProjectPathForCompare } from "../../../stores/project-refresh";
import { PROJECT_PANEL_COLLAPSE_KEY_SEP } from "../../../stores/project-collapse";
import { settingsStore } from "../../../../shared/stores/settings";
import { isWgReplicaPath, profileDisplayLabel } from "../../../../shared/profile-utils";
import { type AgentPickerScopeContext } from "../../AgentPickerModal";
import { normalizeBlockerReport } from "../../workgroup-delete-diagnostics";
import { sessionDotClass } from "../../session-status";
import {
  configuredReplicaRepoBadgesLive,
  findReplicaSession as replicaSession,
  isReplicaWorking,
} from "../../room-session";

export const isTaskClean = (t?: string | null): boolean => !t?.trim() || t.trim() === "Clean";

export function agentDisplayName(name: string): string {
  const normalized = name.replaceAll("\\", "/");
  return normalized.slice(normalized.lastIndexOf("/") + 1).replace(/^__?agent_/, "");
}

export function teamMemberDisplayLabel(agentName: string): string {
  const parts = agentName.replaceAll("\\", "/").split("/");
  const agent = (parts.at(-1) ?? "").replace(/^__?agent_/, "");
  const project = parts[0];
  return project && project !== agent ? `${agent}@${project}` : agent;
}

function sessionStatusSearchText(status: Session["status"]): string {
  return typeof status === "string" ? status : `exited ${status.exited}`;
}

// The dot class doubles as this row's search text, so the sidecar flag
// must be threaded in here or a Co-managed replica would stay searchable as
// `waiting` (epic.md 5.5).
export function sessionEffectiveStatusSearchText(session: Session, comanaged: boolean): string {
  const dotClass = sessionDotClass(session, { comanaged });
  return dotClass === "exited" ? sessionStatusSearchText(session.status) : dotClass;
}

// The enablement UI's reason wording. `RoomFlagOff` and `Ready`
// have no line: the control alone shows those states. `UnsupportedProvider`
// names the agent, because round 1 rendered such a room as ready and it then
// silently never acted (plan section 6).
export function coManagedReasonTextOf(reason: OffReason): string | null {
  if (typeof reason !== "string") {
    return `${reason.UnsupportedProvider.agent} has no transcript reader, ` +
      "so nothing can be captured.";
  }
  switch (reason) {
    case "GlobalSwitchOff":
      return 'Co-managed is off for the whole app while the feature is in development. ' +
        'Set "coManagedEnabled": true in settings.30.instance.no-git.json and restart.';
    case "NotAnOrchestrator":
      return "Only this room's orchestrator can be co-managed.";
    case "RoomFlagOff":
      return null;
    case "NoApiKey":
      return "Add a Jev API key in Settings.";
    case "NoCatalogFile":
      return "Set a category catalog file for this room.";
    case "CatalogUnreadable":
      return "The category catalog could not be read.";
    default:
      return null;
  }
}

/** The transport payload is untrusted: anything that is not the pinned serde
 *  shape answers "no reason", never a throw and never a guessed reason. */
export function coManagedReasonFromState(
  state: CoManagedState | null | undefined,
): OffReason | null {
  if (!state || typeof state === "string") return null;
  return (state as { Off?: { reason?: OffReason } }).Off?.reason ?? null;
}

/** Off by default: the feature is in development. Absent or `false` hides the
 *  item; only an explicit `true` in settings.30.instance.no-git.json shows it. */
export const coManagedGloballyEnabled = () => settingsStore.current?.coManagedEnabled === true;

export function coManagedErrorText(err: unknown): string {
  return err instanceof Error ? err.message : String(err);
}

function hasValidRepoSourcePath(repo: Pick<SessionRepo, "sourcePath">): boolean {
  return typeof repo.sourcePath === "string" && repo.sourcePath.trim().length > 0;
}

/** Lock chip label: the tooltip and, since the chip became
 *  icon-only, the accessible name. Reads the SAVED pair, never the session's
 *  launch-time pair, and falls back to the stored identifier when the provider
 *  is no longer configured instead of dropping the fact. */
export function selectionLockChipTitle(
  replica: AcAgentReplica,
  settings: AppSettings | null,
): string {
  const saved = replica.savedPair ?? null;
  const agents = settings?.agents ?? [];
  const provider = saved?.codingAgentId
    ? (agents.find((a) => a.id === saved.codingAgentId)?.label ?? saved.codingAgentId)
    : null;
  const profiles = settings?.codingAgentProfiles;
  let profile: string | null = null;
  if (saved?.requestedProfile) {
    profile = profiles
      ? profileDisplayLabel(profiles, agents, saved.codingAgentId, saved.requestedProfile)
      : saved.requestedProfile;
  }
  const pair = [provider, profile ? `Profile ${profile}` : null].filter(Boolean).join(" · ");
  return `Protected from bulk changes · ${pair || "saved pair unavailable"}`;
}

export function deriveScopeContextFromSession(
  session: Session | undefined,
  sessionName: string,
): AgentPickerScopeContext | undefined {
  if (!session) return undefined;
  const replicaPath = session.workingDirectory;
  if (!isWgReplicaPath(replicaPath)) {
    return {
      targetReplicaPath: replicaPath,
      currentCodingAgentId: session.agentId,
      currentProfile: session.requestedProfile,
    };
  }
  const dirMatch = /^(.*)[\\/][^\\/]+[\\/]?$/.exec(replicaPath);
  const slash = sessionName.indexOf("/");
  const wgName = slash >= 0 ? sessionName.slice(0, slash) : "";
  const replicaName = slash >= 0 ? sessionName.slice(slash + 1) : sessionName;
  return {
    workgroupPath: dirMatch?.[1] ?? "",
    workgroupName: wgName,
    targetReplicaPath: replicaPath,
    targetReplicaName: replicaName,
    currentCodingAgentId: session.agentId,
    currentProfile: session.requestedProfile,
  };
}

export const CONTEXT_MENU_VIEWPORT_MARGIN = 8;
export const CONTEXT_MENU_CLOSE_GRACE_MS = 250;

export function workgroupCollapseId(wg: AcWorkgroup, rowContext: string): string {
  return [rowContext, normalizeProjectPathForCompare(wg.path || wg.name)].join(
    PROJECT_PANEL_COLLAPSE_KEY_SEP,
  );
}

export const RESTART_TIMEOUT_MS = 30_000;

export function replicaRepoMenuEntries(wg: AcWorkgroup, replica: AcAgentReplica): SessionRepo[] {
  if (!replica.isCoordinator) return [];
  const session = replicaSession(wg, replica);
  const repos =
    session && session.gitRepos.length > 0
      ? session.gitRepos
      : configuredReplicaRepoBadgesLive(replica, wg);
  return repos.filter(hasValidRepoSourcePath);
}

export function isSessionLive(session: Session | undefined): boolean {
  if (!session) return false;
  if (typeof session.status === "object" && "exited" in session.status) return false;
  return true;
}

export function MatrixFolderIcon() {
  return (
    <svg class="session-context-matrix-icon" viewBox="0 0 16 16" aria-hidden="true">
      <path
        fill="currentColor"
        d={
          "M1.75 4.25A1.75 1.75 0 0 1 3.5 2.5h3.1c.46 0 .9.18 1.22.5l.9.9h3.78" +
          "A1.75 1.75 0 0 1 14.25 5.65v5.1a1.75 1.75 0 0 1-1.75 1.75h-9" +
          "A1.75 1.75 0 0 1 1.75 10.75v-6.5Z"
        }
      />
    </svg>
  );
}

export function TrashIcon() {
  return (
    <svg class="session-context-trash-icon" viewBox="0 0 16 16" aria-hidden="true">
      <path
        fill="currentColor"
        d={
          "M5.25 2.5h5.5l.5 1.25h2v1.5H2.75v-1.5h2l.5-1.25Zm.75 4h1.25v5H6v-5Z" +
          "m2.375 0h1.25v5h-1.25v-5Zm2.375 0H12v5h-1.25v-5ZM4.25 5.75h7.5l-.45 7.1" +
          "A1.75 1.75 0 0 1 9.55 14.5h-3.1a1.75 1.75 0 0 1-1.75-1.65l-.45-7.1Z"
        }
      />
    </svg>
  );
}

export const AGENT_DELETE_PARTIAL_REMOVAL_PREFIX =
  "Agent was removed, but hidden cleanup dir(s) remain:";

export function formatAgentDeletePartialRemovalWarning(message: string): string {
  const details = message.slice(AGENT_DELETE_PARTIAL_REMOVAL_PREFIX.length).trim();
  return details
    ? `Agent was removed. A hidden cleanup folder remains on disk: ${details}`
    : "Agent was removed. A hidden cleanup folder remains on disk.";
}

export function formatAgentDeleteBlockerError(report: BlockerReport): string {
  const normalized = normalizeBlockerReport(report);
  const liveSessions = normalized.liveSessions.map(
    (session) => `${session.agentName} at ${session.cwd}`,
  );
  const externalProcesses = normalized.externalProcesses.map((process) => {
    const cwd = process.cwd ? ` at ${process.cwd}` : "";
    const files = process.files.length > 0 ? ` using ${process.files.join(", ")}` : "";
    return `${process.name} (PID ${process.pid})${cwd}${files}`;
  });
  const details: string[] = [];
  if (liveSessions.length > 0) details.push(`Live AC sessions: ${liveSessions.join("; ")}`);
  if (externalProcesses.length > 0)
    details.push(`External processes: ${externalProcesses.join("; ")}`);
  if (details.length === 0) {
    return `Agent delete is blocked. Raw delete error: ${normalized.rawDeleteError}`;
  }
  return `Agent delete is blocked. ${details.join(" ")} ` +
    "Close the listed sessions or processes, then try again.";
}

export function coordinatorItemKey(item: { replica: AcAgentReplica; wg: AcWorkgroup }): string {
  return `${item.wg.path}\u0000${item.replica.path}`;
}

export function getActiveReplicasForWg(wg: AcWorkgroup): AcAgentReplica[] {
  return (wg.agents ?? []).filter((replica) => isSessionLive(replicaSession(wg, replica)));
}

export function runningCoordinatorPeers(
  wg: AcWorkgroup,
  replica: AcAgentReplica,
): AcAgentReplica[] {
  return (wg.agents ?? []).filter(
    (peer) => peer.name !== replica.name && isReplicaWorking(wg, peer),
  );
}

/** The additive CI and staleness classes for one repo chip, in the fixed
 *  order `ci-running` then `stale` so the className string is deterministic and
 *  assertable. `unknown`, `idle` and `current` carry NO class: a user without `gh`,
 *  or with the feature off, sees exactly today's UI, and a marker for "we do not
 *  know" would be permanent noise on most rows. */
export function remoteActivityClasses(sourcePath: string): string {
  const activity = remoteActivityStore.forPath(sourcePath);
  if (!activity) return "";
  return `${activity.ci === "running" ? " ci-running" : ""}${
    activity.staleness === "stale" ? " stale" : ""
  }`;
}

export const SidebarTaskLabel: Component<{
  text: string;
  class: string;
  testId?: string;
  state?: string;
}> = (props) => (
  <span
    class={props.class + " sidebar-task-label"}
    tabIndex={0}
    title={props.text}
    data-ac-testid={props.testId}
    data-ac-role={props.testId ? "text" : undefined}
    data-ac-state={props.state}
  >
    {props.text}
  </span>
);

export function taskCleanDisabled(room: string): boolean {
  const snapshot = projectStore.taskSnapshot(room);
  if (!snapshot || snapshot.statusRecord?.kind === "status" || !isTaskClean(snapshot.taskTitle))
    return false;
  if (snapshot.status !== null) return false;
  if (snapshot.description === "") return true;
  const description = snapshot.description.replaceAll("\r\n", "\n").replace(/\n$/, "");
  return description === "Ready to start a new topic";
}

export type RowMenuPosition = { x: number; y: number };

export interface RowSection {
  proj: { path: string };
  projectAutomationId: Accessor<string>;
  isPanelCollapsed: (key: string, defaultCollapsed?: boolean) => boolean;
  togglePanelCollapsed: (key: string, defaultCollapsed?: boolean) => void;
  filterActive: Accessor<boolean>;
  matchesFilterText: (text: string) => boolean;
  openRowMenu: <T>(e: MouseEvent, setMenu: (value: T | null) => void, value: T) => void;
}
