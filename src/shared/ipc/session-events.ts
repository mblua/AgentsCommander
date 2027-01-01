import type { UnlistenFn } from "../transport";
import type {
  Session,
  SessionCommunication,
  SessionRepo,
  SessionAgentMessagePayload,
  SessionContextPayload,
  AgentQuotaPayload,
  SessionEnvWarningPayload,
  WatcherMatchBatch,
} from "../types";
import type { IpcTransport } from "./ipc-transport";

export const createSessionEvents = (transport: IpcTransport) => ({
  onSessionCreated: (
    callback: (session: Session) => void
  ): Promise<UnlistenFn> =>
    transport.listen<Session>("session_created", callback),

  onSessionDestroyed: (
    callback: (data: { id: string }) => void
  ): Promise<UnlistenFn> =>
    transport.listen<{ id: string }>("session_destroyed", callback),

  onSessionViewRequested: (
    callback: (data: { id: string }) => void
  ): Promise<UnlistenFn> =>
    transport.listen<{ id: string }>("session_view_requested", callback),

  onSessionRenamed: (
    callback: (data: { id: string; name: string }) => void
  ): Promise<UnlistenFn> =>
    transport.listen<{ id: string; name: string }>(
      "session_renamed",
      callback
    ),

  onSessionCommunicationChanged: (
    callback: (data: { sessionId: string; communication: SessionCommunication | null }) => void
  ): Promise<UnlistenFn> =>
    transport.listen<{ sessionId: string; communication: SessionCommunication | null }>(
      "session_communication_changed",
      callback
    ),

  onPtyResized: (
    callback: (data: { sessionId: string; rows: number; cols: number }) => void
  ): Promise<UnlistenFn> =>
    transport.listen<{ sessionId: string; rows: number; cols: number }>(
      "pty_resized",
      callback
    ),

  onTerminalDetached: (
    callback: (data: { sessionId: string; windowLabel: string }) => void
  ): Promise<UnlistenFn> =>
    transport.listen<{ sessionId: string; windowLabel: string }>(
      "terminal_detached",
      callback
    ),

  onTerminalAttached: (
    callback: (data: { sessionId: string }) => void
  ): Promise<UnlistenFn> =>
    transport.listen<{ sessionId: string }>("terminal_attached", callback),

  onSessionGitRepos: (
    callback: (data: { sessionId: string; repos: SessionRepo[] }) => void
  ): Promise<UnlistenFn> =>
    transport.listen<{ sessionId: string; repos: SessionRepo[] }>(
      "session_git_repos",
      callback
    ),

  onSessionCoordinatorChanged: (
    callback: (data: { sessionId: string; isCoordinator: boolean }) => void
  ): Promise<UnlistenFn> =>
    transport.listen<{ sessionId: string; isCoordinator: boolean }>(
      "session_coordinator_changed",
      callback
    ),

  onSessionIdle: (
    callback: (data: { id: string; comanaged?: boolean }) => void
  ): Promise<UnlistenFn> => {
    // `comanaged` is additive: an older payload that carries only `{ id }`
    // is still valid and is treated as false by the consumer.
    return transport.listen<{ id: string; comanaged?: boolean }>("session_idle", callback);
  },

  onSessionBusy: (
    callback: (data: { id: string }) => void
  ): Promise<UnlistenFn> =>
    transport.listen<{ id: string }>("session_busy", callback),

  /**
   * The Co-managed transitions that do NOT coincide with the idle edge:
   * trigger (b) (a record arriving while already idle), cycle end, and exit or
   * disable mid-cycle. Emitted with `emit` to every window, like `session_idle`,
   * so a detached terminal receives it too. `reason` is null when `active` is true.
   */
  onSessionComanagedState: (
    callback: (data: { id: string; active: boolean; reason: string | null }) => void
  ): Promise<UnlistenFn> =>
    transport.listen<{ id: string; active: boolean; reason: string | null }>(
      "session_comanaged_state",
      callback
    ),

  onSessionContext: (
    callback: (data: SessionContextPayload) => void
  ): Promise<UnlistenFn> =>
    transport.listen<SessionContextPayload>("session_context", callback),

  /** Registered UNSCOPED, exactly like `onSessionContext`: the backend emits to
   *  every window so a detached terminal receives it too. */
  onAgentQuota: (
    callback: (data: AgentQuotaPayload) => void
  ): Promise<UnlistenFn> =>
    transport.listen<AgentQuotaPayload>("agent_quota", callback),

  /**
   * The busy->idle edge the backend judged an agent turn, after the write
   * to disk landed. Registered UNSCOPED, exactly like `onSessionContext` and
   * `onSessionIdle`: the backend emits it to every window and a detached terminal
   * window must receive it too.
   */
  onSessionAgentMessage: (
    callback: (data: SessionAgentMessagePayload) => void
  ): Promise<UnlistenFn> =>
    transport.listen<SessionAgentMessagePayload>("session_agent_message", callback),

  /**
   * One tick's watcher matches for one session.
   *
   * Delivery is directed at the `watchers` window label and coalesced into one batch per
   * `(session, tick)`, and nothing is emitted at all while that window does not exist. The
   * ring still records, so opening the window later shows the history.
   */
  onWatcherMatches: (
    callback: (data: WatcherMatchBatch) => void
  ): Promise<UnlistenFn> =>
    transport.listen<WatcherMatchBatch>("watcher_matches", callback),

  /**
   * Re-scope an already-open watcher window.
   *
   * The window is a singleton, so its `?sessionId=` query parameter is only read on first
   * creation; every later open focuses the existing window and arrives through here instead.
   */
  onWatchersScopeRequest: (
    callback: (data: { sessionId: string }) => void
  ): Promise<UnlistenFn> =>
    transport.listen<{ sessionId: string }>("watchers_scope_request", callback),

  onSessionEnvWarning: (
    callback: (data: SessionEnvWarningPayload) => void
  ): Promise<UnlistenFn> =>
    transport.listen<SessionEnvWarningPayload>(
      "session_env_warning",
      callback
    ),

  onLastPrompt: (
    callback: (data: { sessionId: string; text: string }) => void
  ): Promise<UnlistenFn> =>
    transport.listen<{ sessionId: string; text: string }>(
      "last_prompt",
      callback
    ),
});
