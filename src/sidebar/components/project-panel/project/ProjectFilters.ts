import { createMemo } from "solid-js";
import type {
  AcWorkgroup, AcAgentReplica, AcTeam, AcLoopSummary, Session,
} from "../../../../shared/types";
import { stripFrontmatter } from "../../../../shared/markdown";
import { joinSearchText, sidebarFilter } from "../../../stores/sidebar-filter";
import { sessionsStore } from "../../../stores/sessions";
import { settingsStore } from "../../../../shared/stores/settings";
import { sessionProfileBadge } from "../../../../shared/profile-utils";
import { formatReplicaRepoBadgeLabel } from "../../replica-repo-badges";
import {
  configuredReplicaRepoBadgesLive,
  findReplicaSession as replicaSession,
} from "../../room-session";
import {
  compileWorkgroupGroups, groupMatchesWorkgroup, isUngroupedWorkgroup, nonStopMatchesWorkgroup,
  workgroupGroupsStore,
} from "../../../stores/workgroup-groups";
import {
  agentDisplayName, teamMemberDisplayLabel, sessionEffectiveStatusSearchText,
} from "../rows/Identity";
import type { ProjectState } from "../../../stores/project";

export function createProjectFilters(proj: ProjectState) {
  const filterActive = sidebarFilter.active;
  const matchesFilterText = sidebarFilter.matches;
  const sessionSearchText = (session: Session | undefined) => {
    if (!session) return "";
    return joinSearchText(
      session.name,
      session.agentLabel,
      sessionEffectiveStatusSearchText(
        session,
        sessionsStore.comanagedBySessionId[session.id] ?? false
      )
    );
  };
  const sessionRepoSearchText = (session: Session | undefined) => {
    if (!session || !session.isCoordinator || session.id.startsWith("inactive-")) return "";
    return session.gitRepos.map((repo) => formatReplicaRepoBadgeLabel(repo)).join(" ");
  };
  const liveAgentLabel = (session: Session | undefined) => {
    if (!session) return null;
    if (session.agentLabel) return session.agentLabel;
    if (!session.agentId) return null;
    return settingsStore.current?.agents?.find((a) => a.id === session.agentId)?.label ?? null;
  };
  const resolveReplicaAgentLabel = (
    session: Session | undefined,
    replica: AcAgentReplica
  ): string | null => {
    if (session) return liveAgentLabel(session);
    const agentId = replica.currentCodingAgentId ?? replica.preferredAgentId;
    if (!agentId) return null;
    return settingsStore.current?.agents?.find((a) => a.id === agentId)?.label ?? null;
  };
  const resolveReplicaAgentId = (
    session: Session | undefined,
    replica: AcAgentReplica
  ): string | null => {
    if (session) return session.agentId ?? null;
    return replica.currentCodingAgentId ?? replica.preferredAgentId ?? null;
  };
  const resolveReplicaProfileBadge = (
    session: Session | undefined,
    replica: AcAgentReplica
  ): string | null => {
    if (session) return sessionProfileBadge(session);
    return replica.currentProfile ?? null;
  };
  const replicaSearchText = (
    replica: AcAgentReplica,
    wg: AcWorkgroup,
    extraBadge?: string,
    taskTitle?: string | null
  ) => {
    const session = replicaSession(wg, replica);
    const repos =
      session && session.gitRepos.length > 0
        ? session.gitRepos
        : configuredReplicaRepoBadgesLive(replica, wg);
    return joinSearchText(
      taskTitle,
      stripFrontmatter(taskTitle ?? ""),
      replica.originProject ? `${replica.name}@${replica.originProject}` : replica.name,
      replica.isCoordinator
        ? repos.map((repo) => formatReplicaRepoBadgeLabel(repo)).join(" ")
        : null,
      resolveReplicaAgentLabel(session, replica),
      resolveReplicaProfileBadge(session, replica),
      replica.isCoordinator ? "orchestrator" : null,
      extraBadge,
      sessionSearchText(session)
    );
  };
  const replicaMatches = (
    replica: AcAgentReplica,
    wg: AcWorkgroup,
    extraBadge?: string,
    taskTitle?: string | null
  ) => matchesFilterText(replicaSearchText(replica, wg, extraBadge, taskTitle));
  const workgroupOwnMatches = (wg: AcWorkgroup, sectionLabel?: string) =>
    matchesFilterText(sectionLabel, wg.name, wg.taskTitle, stripFrontmatter(wg.taskTitle ?? ""));
  const workgroupMatches = (wg: AcWorkgroup, sectionLabel?: string) =>
    workgroupOwnMatches(wg, sectionLabel) ||
    wg.agents.some((replica) => replicaMatches(replica, wg));
  const filteredReplicasForWorkgroup = (wg: AcWorkgroup, rowContext: string) => {
    let sectionLabel: string | undefined;
    if (rowContext === "selected") sectionLabel = "Selected Room";
    else if (rowContext === "workgroups") sectionLabel = "Rooms";
    if (
      !filterActive() ||
      matchesFilterText(sectionLabel) ||
      workgroupOwnMatches(wg, sectionLabel)
    ) {
      return wg.agents;
    }
    return wg.agents.filter((replica) => replicaMatches(replica, wg));
  };
  const agentMatches = (agent: { name: string; path: string; preferredAgentId?: string }) => {
    const session = sessionsStore.findSessionByName(agent.name);
    const repoText = sessionRepoSearchText(session);
    const codingAgentLabel = liveAgentLabel(session);
    // The profile badge is passed unconditionally. This call used to
    // gate it on `!!codingAgentLabel || repoText !== ""`, a second copy of the
    // meta-strip gate SessionItem.tsx used to carry. That gate is gone,
    // so every session row now carries this badge's data, and the filter has
    // to find it. Do not re-add a gate here: replicaSearchText above never had
    // one, and a voice transient hiding the strip is not a rule about the data.
    return matchesFilterText(
      agentDisplayName(agent.name),
      sessionSearchText(session),
      codingAgentLabel,
      repoText,
      session ? sessionProfileBadge(session) : null
    );
  };
  const teamMemberMatches = (team: AcTeam, agentName: string) =>
    matchesFilterText(
      teamMemberDisplayLabel(agentName),
      agentName === team.coordinator ? "orchestrator" : null
    );
  const teamOwnMatches = (team: AcTeam) => matchesFilterText(team.name);
  const teamMatches = (team: AcTeam) =>
    teamOwnMatches(team) || team.agents.some((agentName) => teamMemberMatches(team, agentName));
  const filteredTeamMembers = (team: AcTeam) => {
    if (!filterActive() || matchesFilterText("Teams") || teamOwnMatches(team)) return team.agents;
    return team.agents.filter((agentName) => teamMemberMatches(team, agentName));
  };
  const groupsConfig = () => workgroupGroupsStore.config(proj.path);
  const selectedGroup = () => workgroupGroupsStore.selection(proj.path);
  const compiledGroups = createMemo(() => compileWorkgroupGroups(groupsConfig().groups));
  const groupPredicate = (wg: AcWorkgroup) => {
    const selected = selectedGroup();
    if (selected.kind === "all") return true;
    if (selected.kind === "ungrouped")
      return isUngroupedWorkgroup(compiledGroups(), groupsConfig().nonStop, wg);
    if (selected.kind === "nonstop") {
      const ns = groupsConfig().nonStop;
      return !!ns && nonStopMatchesWorkgroup(ns, wg);
    }
    return groupMatchesWorkgroup(compiledGroups(), selected.id, wg);
  };
  const groupVisibleWorkgroups = createMemo(() => proj.workgroups.filter(groupPredicate));
  const filteredWorkgroups = createMemo(() => {
    const base = groupVisibleWorkgroups();
    if (!filterActive() || matchesFilterText("Rooms")) return base;
    return base.filter((wg) => workgroupMatches(wg, "Rooms"));
  });
  const filteredAgents = createMemo(() => {
    if (!filterActive() || matchesFilterText("Agents")) return proj.agents;
    return proj.agents.filter((agent) => agentMatches(agent));
  });
  const filteredTeams = createMemo(() => {
    if (!filterActive() || matchesFilterText("Teams")) return proj.teams;
    return proj.teams.filter((team) => teamMatches(team));
  });
  const selectedWorkgroupVisible = (wg: AcWorkgroup | null) => {
    if (!wg || !groupPredicate(wg)) return false;
    return (
      !filterActive() ||
      matchesFilterText("Selected Room") ||
      workgroupMatches(wg, "Selected Room")
    );
  };
  const loopStatusText = (loop: AcLoopSummary) =>
    loop.lastResult?.message ??
    (loop.nextDueAt ? `Next: ${new Date(loop.nextDueAt).toLocaleString()}` : "No runs yet");
  const loopSearchText = (loop: AcLoopSummary) =>
    joinSearchText(
      loop.name,
      loop.workgroup,
      loop.expr,
      loopStatusText(loop),
      loop.enabled ? null : "disabled",
      loop.pendingDueAt ? "pending" : null
    );
  const loopMatches = (loop: AcLoopSummary) => matchesFilterText(loopSearchText(loop));
  const filteredLoops = createMemo(() => {
    if (!filterActive() || matchesFilterText("Loops")) return proj.loops;
    return proj.loops.filter((loop) => loopMatches(loop));
  });

  return {
    resolveReplicaAgentLabel, resolveReplicaAgentId, resolveReplicaProfileBadge,
    filteredReplicasForWorkgroup, filteredTeamMembers, filteredWorkgroups, filteredAgents,
    filteredTeams, selectedWorkgroupVisible, filteredLoops, loopStatusText,
    coordinators: {
      groupVisibleWorkgroups, filterActive, matchesFilterText, workgroupOwnMatches,
      replicaMatches,
    },
    groups: { compiledGroups, groupsConfig },
  };
}

export type CoordinatorFilters = ReturnType<typeof createProjectFilters>["coordinators"];
export type GroupFilters = ReturnType<typeof createProjectFilters>["groups"];
