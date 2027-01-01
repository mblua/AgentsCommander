import { isBrowser } from "../platform";
import { decodeSessionSelection } from "../session-selection";
import { measurePtyViewport, rememberSpawnViewport } from "../terminal-viewport";
import type { Session, SessionWarning, CoordinatorCloseOutcome, SessionSelection } from "../types";
import type {
  CreateRootAgentOptions,
  CreateSessionOptions,
  RestartSessionOptions,
} from "../session-ipc-types";
import type { IpcTransport } from "./ipc-transport";

export const createSessionAPI = (transport: IpcTransport) => ({
  /** The stored last-agent-message instant for a session, for a terminal
   *  that just mounted and missed the `session_agent_message` event. `null`
   *  covers every unavailable case and never means "now". Rejects in browser
   *  mode, where the command has no dispatcher entry; callers must catch. */
  getLastAgentMessage: (sessionId: string) =>
    transport.invoke<string | null>("get_last_agent_message", { sessionId }),

  create: async (opts?: CreateSessionOptions): Promise<Session> => {
    const viewport = isBrowser ? null : measurePtyViewport();

    const session = await transport.invoke<Session>("create_session", {
      shell: opts?.shell ?? null,
      shellArgs: opts?.shellArgs ?? null,
      cwd: opts?.cwd ?? null,
      sessionName: opts?.sessionName ?? null,
      agentId: opts?.agentId ?? null,
      requestedProfile: opts?.requestedProfile ?? null,
      gitRepos: opts?.gitRepos ?? null,
      skipAutoResume: opts?.skipAutoResume ?? null,
      cols: viewport?.cols ?? null,
      rows: viewport?.rows ?? null,
      ...(opts?.activateAfter !== undefined ? { activateAfter: opts.activateAfter } : {}),
    });

    if (viewport) {
      rememberSpawnViewport(session.id, viewport);
    }

    return session;
  },

  destroy: (id: string) => transport.invoke<void>("destroy_session", { id }),

  closeCoordinator: (id: string, confirmed: boolean) =>
    transport.invoke<CoordinatorCloseOutcome>("close_coordinator", { id, confirmed }),

  restart: (id: string, opts?: RestartSessionOptions): Promise<Session> =>
    transport.invoke<Session>("restart_session", {
      id,
      agentId: opts?.agentId ?? null,
      requestedProfile: opts?.requestedProfile ?? null,
      skipAutoResume: opts?.skipAutoResume ?? null,
      ...(opts?.activateAfter !== undefined ? { activateAfter: opts.activateAfter } : {}),
    }),

  switch: (id: string) => transport.invoke<void>("switch_session", { id }),

  rename: (id: string, name: string) =>
    transport.invoke<void>("rename_session", { id, name }),

  list: () => transport.invoke<Session[]>("list_sessions"),

  getSelection: async (): Promise<SessionSelection> => {
    const value = await transport.invoke<unknown>("get_active_session");
    return decodeSessionSelection(value);
  },

  drainWarnings: (sessionId?: string | null) =>
    transport.invoke<SessionWarning[]>("drain_session_warnings", {
      sessionId: sessionId ?? null,
    }),

  setLastPrompt: (id: string, text: string) =>
    transport.invoke<void>("set_last_prompt", { id, text }),

  createRootAgent: (opts?: CreateRootAgentOptions) =>
    transport.invoke<Session>("create_root_agent_session", {
      agentId: opts?.agentId ?? null,
      requestedProfile: opts?.requestedProfile ?? null,
      ...(opts?.activateAfter !== undefined ? { activateAfter: opts.activateAfter } : {}),
    }),
});
