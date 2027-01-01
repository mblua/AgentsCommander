import type { TeamConfigResult, TeamAgentSource, TeamWizardAgentEntry } from "../types";
import type { IpcTransport } from "./ipc-transport";

function isUnknownRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function isStringArray(value: unknown): value is string[] {
  return Array.isArray(value) && value.every((item) => typeof item === "string");
}

const INVALID_REPOS_MESSAGE = "Invalid get_team_config response: " +
  "repos must be an array of { url: string; agents: string[] }";

function normalizeTeamConfigResult(value: unknown): TeamConfigResult {
  if (!isUnknownRecord(value)) {
    throw new Error("Invalid get_team_config response: expected an object");
  }

  const agents = value.agents;
  if (!isStringArray(agents)) {
    throw new Error(
      "Invalid get_team_config response: agents must be an array of strings",
    );
  }

  const coordinator = value.coordinator;
  if (typeof coordinator !== "string") {
    throw new TypeError("Invalid get_team_config response: coordinator must be a string");
  }

  const rawRepos = value.repos;
  if (!Array.isArray(rawRepos)) {
    throw new TypeError(
      INVALID_REPOS_MESSAGE,
    );
  }
  const repos: { url: string; agents: string[] }[] = [];
  for (const rawRepo of rawRepos) {
    if (
      !isUnknownRecord(rawRepo)
      || typeof rawRepo.url !== "string"
      || !isStringArray(rawRepo.agents)
    ) {
      throw new Error(
        INVALID_REPOS_MESSAGE,
      );
    }
    repos.push({ url: rawRepo.url, agents: [...rawRepo.agents] });
  }

  const rawContextAlertPercentages = value.contextAlertPercentages;
  let contextAlertPercentages: number[];
  if (rawContextAlertPercentages === undefined) {
    contextAlertPercentages = [];
  } else if (
    Array.isArray(rawContextAlertPercentages)
    && rawContextAlertPercentages.every(
      (percentage) => typeof percentage === "number" && Number.isFinite(percentage),
    )
  ) {
    contextAlertPercentages = [...rawContextAlertPercentages];
  } else {
    throw new Error(
      "Invalid get_team_config response: " +
        "contextAlertPercentages must be an array of finite numbers",
    );
  }

  return {
    agents: [...agents],
    coordinator,
    repos,
    contextAlertPercentages,
  };
}

export const createEntityAPI = (transport: IpcTransport) => ({
  createAgentMatrix: (
    projectPath: string,
    name: string,
    description: string,
    roleTemplateId?: string | null,
  ) =>
    transport.invoke<void>("create_agent_matrix", {
      projectPath,
      name,
      description,
      roleTemplateId: roleTemplateId ?? null,
    }),

  deleteAgentMatrix: (projectPath: string, agentPath: string) =>
    transport.invoke<void>("delete_agent_matrix", { projectPath, agentPath }),

  listAllAgents: (projectPaths: string[], destinationProjectPath?: string) =>
    transport.invoke<(TeamWizardAgentEntry & { description: string })[]>(
      "list_all_agents",
      { projectPaths, ...(destinationProjectPath !== undefined ? { destinationProjectPath } : {}) }
    ),

  createTeam: (
    projectPath: string,
    name: string,
    agents: string[],
    coordinator: string,
    repos: { url: string; agents: string[] }[],
    contextAlertPercentages: number[],
    agentSources?: TeamAgentSource[],
  ) =>
    transport.invoke<void>("create_team", {
      projectPath,
      name,
      agents,
      coordinator,
      repos,
      contextAlertPercentages,
      ...(agentSources !== undefined ? { agentSources } : {}),
    }),

  deleteTeam: (projectPath: string, teamName: string) =>
    transport.invoke<void>("delete_team", { projectPath, teamName }),

  updateTeam: (
    projectPath: string,
    teamName: string,
    agents: string[],
    coordinator: string,
    repos: { url: string; agents: string[] }[],
    contextAlertPercentages: number[],
  ) =>
    transport.invoke<void>("update_team", {
      projectPath,
      teamName,
      agents,
      coordinator,
      repos,
      contextAlertPercentages,
    }),

  getTeamConfig: (projectPath: string, teamName: string) =>
    transport.invoke<unknown>("get_team_config", { projectPath, teamName })
      .then(normalizeTeamConfigResult),

  createWorkgroup: (projectPath: string, teamName: string, taskTitle?: string) =>
    transport.invoke<void>("create_workgroup", {
      projectPath,
      teamName,
      taskTitle: taskTitle ?? "",
    }),

  deleteWorkgroup: (projectPath: string, workgroupName: string, force?: boolean) =>
    transport.invoke<void>("delete_workgroup", {
      projectPath,
      workgroupName,
      force: force ?? false,
    }),
});
