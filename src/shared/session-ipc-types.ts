export interface SessionRepoInput {
  label: string;
  sourcePath: string;
}

export interface CreateSessionOptions {
  shell?: string;
  shellArgs?: string[];
  cwd?: string;
  sessionName?: string;
  agentId?: string;
  requestedProfile?: string | null;
  gitRepos?: SessionRepoInput[];
  skipAutoResume?: boolean;
  activateAfter?: boolean;
}

export interface RestartSessionOptions {
  agentId?: string;
  requestedProfile?: string | null;
  skipAutoResume?: boolean;
  activateAfter?: boolean;
}

export interface CreateRootAgentOptions {
  agentId?: string;
  requestedProfile?: string | null;
  activateAfter?: boolean;
}
