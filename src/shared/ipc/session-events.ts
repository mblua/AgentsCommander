import type { IpcTransport } from "./ipc-transport";
import type { UnlistenFn } from "../transport";
import type {
  RemoteActivityUpdate,
  SessionRepo,
  SessionAgentMessagePayload,
  SessionContextPayload,
  AgentQuotaPayload,
  SessionEnvWarningPayload,
  BridgeInfo,
  AcProjectRefreshRequestedPayload,
  ProjectGroupsUpdatedPayload,
  LoopEventPayload,
  WatcherMatchBatch,
} from "../types";

interface DiscoveryBranchUpdate {
  replicaPath: string;
  branch: string | null;
  repoBranches: (string | null)[];
  repoPaths: string[];
  repoDirty: (boolean | null)[];
}

export function createSessionEvents(transport: IpcTransport) {
  function onPtyResized(
    callback: (data: { sessionId: string; rows: number; cols: number }) => void,
  ): Promise<UnlistenFn> {
    return transport.listen<{ sessionId: string; rows: number; cols: number }>(
      "pty_resized",
      callback,
    );
  }

  function onTerminalDetached(
    callback: (data: { sessionId: string; windowLabel: string }) => void,
  ): Promise<UnlistenFn> {
    return transport.listen<{ sessionId: string; windowLabel: string }>(
      "terminal_detached",
      callback,
    );
  }

  function onTerminalAttached(
    callback: (data: { sessionId: string }) => void,
  ): Promise<UnlistenFn> {
    return transport.listen<{ sessionId: string }>("terminal_attached", callback);
  }

  function onSessionGitRepos(
    callback: (data: { sessionId: string; repos: SessionRepo[] }) => void,
  ): Promise<UnlistenFn> {
    return transport.listen<{ sessionId: string; repos: SessionRepo[] }>(
      "session_git_repos",
      callback,
    );
  }

  function onSessionCoordinatorChanged(
    callback: (data: { sessionId: string; isCoordinator: boolean }) => void,
  ): Promise<UnlistenFn> {
    return transport.listen<{ sessionId: string; isCoordinator: boolean }>(
      "session_coordinator_changed",
      callback,
    );
  }

  function onDiscoveryBranchUpdated(
    callback: (data: DiscoveryBranchUpdate) => void,
  ): Promise<UnlistenFn> {
    return transport.listen<DiscoveryBranchUpdate>("ac_discovery_branch_updated", callback);
  }

  /** The repo-keyed remote-activity sweep (CI state and base staleness): the
   *  repo-level sibling of the discovery branch event above, emitted by the Rust
   *  remote sweeper for the complete live set of repos on every round. */
  function onRemoteActivityUpdated(
    callback: (data: RemoteActivityUpdate) => void,
  ): Promise<UnlistenFn> {
    return transport.listen<RemoteActivityUpdate>("ac_remote_activity_updated", callback);
  }

  function onCoordinatorClockUpdated(
    callback: (data: { replicaPath: string; lastUserMessageAt: string }) => void,
  ): Promise<UnlistenFn> {
    return transport.listen<{ replicaPath: string; lastUserMessageAt: string }>(
      "coordinator_clock_updated",
      callback,
    );
  }

  function onCoordinatorAutoCloseChanged(
    callback: (data: { replicaPath: string; autoClosedAt: string | null }) => void,
  ): Promise<UnlistenFn> {
    return transport.listen<{ replicaPath: string; autoClosedAt: string | null }>(
      "coordinator_auto_close_changed",
      callback,
    );
  }

  function onCoordinatorManualCloseChanged(
    callback: (data: { replicaPath: string; manuallyClosedAt: string | null }) => void,
  ): Promise<UnlistenFn> {
    return transport.listen<{ replicaPath: string; manuallyClosedAt: string | null }>(
      "coordinator_manual_close_changed",
      callback,
    );
  }

  function onAcProjectRefreshRequested(
    callback: (data: AcProjectRefreshRequestedPayload) => void,
  ): Promise<UnlistenFn> {
    return transport.listen<AcProjectRefreshRequestedPayload>(
      "ac_project_refresh_requested",
      callback,
    );
  }

  function onProjectGroupsUpdated(
    callback: (data: ProjectGroupsUpdatedPayload) => void,
  ): Promise<UnlistenFn> {
    return transport.listen<ProjectGroupsUpdatedPayload>("project_groups_updated", callback);
  }

  function onLoopEvent(callback: (data: LoopEventPayload) => void): Promise<UnlistenFn> {
    return transport.listen<LoopEventPayload>("loop_event", callback);
  }

  function onSessionIdle(
    callback: (data: { id: string; comanaged?: boolean }) => void,
  ): Promise<UnlistenFn> {
    // `comanaged` is additive: an older payload that carries only `{ id }`
    // is still valid and is treated as false by the consumer.
    return transport.listen<{ id: string; comanaged?: boolean }>("session_idle", callback);
  }

  function onSessionBusy(callback: (data: { id: string }) => void): Promise<UnlistenFn> {
    return transport.listen<{ id: string }>("session_busy", callback);
  }

  /**
   * The Co-managed transitions that do NOT coincide with the idle edge:
   * trigger (b) (a record arriving while already idle), cycle end, and exit or
   * disable mid-cycle. Emitted with `emit` to every window, like `session_idle`,
   * so a detached terminal receives it too. `reason` is null when `active` is true.
   */
  function onSessionComanagedState(
    callback: (data: { id: string; active: boolean; reason: string | null }) => void,
  ): Promise<UnlistenFn> {
    return transport.listen<{ id: string; active: boolean; reason: string | null }>(
      "session_comanaged_state",
      callback,
    );
  }

  function onSessionContext(callback: (data: SessionContextPayload) => void): Promise<UnlistenFn> {
    return transport.listen<SessionContextPayload>("session_context", callback);
  }

  /** Registered UNSCOPED, exactly like `onSessionContext`: the backend emits to
   *  every window so a detached terminal receives it too. */
  function onAgentQuota(callback: (data: AgentQuotaPayload) => void): Promise<UnlistenFn> {
    return transport.listen<AgentQuotaPayload>("agent_quota", callback);
  }

  /**
   * The busy->idle edge the backend judged an agent turn, after the write
   * to disk landed. Registered UNSCOPED, exactly like `onSessionContext` and
   * `onSessionIdle`: the backend emits it to every window and a detached terminal
   * window must receive it too.
   */
  function onSessionAgentMessage(
    callback: (data: SessionAgentMessagePayload) => void,
  ): Promise<UnlistenFn> {
    return transport.listen<SessionAgentMessagePayload>("session_agent_message", callback);
  }

  /**
   * One tick's watcher matches for one session.
   *
   * Delivery is directed at the `watchers` window label and coalesced into one batch per
   * `(session, tick)`, and nothing is emitted at all while that window does not exist. The
   * ring still records, so opening the window later shows the history.
   */
  function onWatcherMatches(callback: (data: WatcherMatchBatch) => void): Promise<UnlistenFn> {
    return transport.listen<WatcherMatchBatch>("watcher_matches", callback);
  }

  /**
   * Re-scope an already-open watcher window.
   *
   * The window is a singleton, so its `?sessionId=` query parameter is only read on first
   * creation; every later open focuses the existing window and arrives through here instead.
   */
  function onWatchersScopeRequest(
    callback: (data: { sessionId: string }) => void,
  ): Promise<UnlistenFn> {
    return transport.listen<{ sessionId: string }>("watchers_scope_request", callback);
  }

  function onTelegramBridgeAttached(callback: (data: BridgeInfo) => void): Promise<UnlistenFn> {
    return transport.listen<BridgeInfo>("telegram_bridge_attached", callback);
  }

  function onTelegramBridgeDetached(
    callback: (data: { sessionId: string }) => void,
  ): Promise<UnlistenFn> {
    return transport.listen<{ sessionId: string }>("telegram_bridge_detached", callback);
  }

  function onTelegramBridgeError(
    callback: (data: { sessionId: string; error: string }) => void,
  ): Promise<UnlistenFn> {
    return transport.listen<{ sessionId: string; error: string }>(
      "telegram_bridge_error",
      callback,
    );
  }

  function onSessionEnvWarning(
    callback: (data: SessionEnvWarningPayload) => void,
  ): Promise<UnlistenFn> {
    return transport.listen<SessionEnvWarningPayload>("session_env_warning", callback);
  }

  return {
    onPtyResized,
    onTerminalDetached,
    onTerminalAttached,
    onSessionGitRepos,
    onSessionCoordinatorChanged,
    onDiscoveryBranchUpdated,
    onRemoteActivityUpdated,
    onCoordinatorClockUpdated,
    onCoordinatorAutoCloseChanged,
    onCoordinatorManualCloseChanged,
    onAcProjectRefreshRequested,
    onProjectGroupsUpdated,
    onLoopEvent,
    onSessionIdle,
    onSessionBusy,
    onSessionComanagedState,
    onSessionContext,
    onAgentQuota,
    onSessionAgentMessage,
    onWatcherMatches,
    onWatchersScopeRequest,
    onTelegramBridgeAttached,
    onTelegramBridgeDetached,
    onTelegramBridgeError,
    onSessionEnvWarning,
  };
}
