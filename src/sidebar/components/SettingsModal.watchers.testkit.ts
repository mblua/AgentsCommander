import type { AgentConfig, WatcherReachRow } from "../../shared/types";

export const AGENT: AgentConfig = {
  id: "a1",
  label: "Claude",
  command: "claude",
  color: "#6366f1",
  envs: [],
  isolatedHome: false,
};

export function reachRow(id: string, allocated = true): WatcherReachRow {
  return {
    id,
    entries: [{ agentId: "a1", agentLabel: "Claude", commandStem: "claude", allocated }],
  };
}
