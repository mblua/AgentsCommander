import { createMemo, createSignal, For, onCleanup, onMount, Show } from "solid-js";
import type { Component } from "solid-js";
import type { TeamAgentSource } from "../../shared/types";
import { EntityAPI } from "../../shared/ipc";
import { trimTrailingSeparators } from "../../shared/path-extractors";
import { repoDisplayName } from "../../shared/repo-display-name";
import { projectStore } from "../stores/project";
import { TeamContextAlertsEditor } from "./TeamContextAlertsEditor";
import type { ContextAlertThresholdDraft } from "./team-context-alerts";
import { validateContextAlertThresholdDrafts } from "./team-context-alerts";

interface AgentEntry {
  name: string;
  path: string;
  projectName: string;
  projectPath: string;
  isLocal: boolean;
}

interface RepoEntry {
  url: string;
  agents: Set<string>;
}

type Step = 1 | 2 | 3;

function normalizeCaughtError(error: unknown, fallback: string): string {
  if (typeof error === "string") return error;
  if (error instanceof Error && error.message) return error.message;
  return fallback;
}

const NewTeamModal: Component<{
  projectPath: string;
  onClose: () => void;
}> = (props) => {
  const [step, setStep] = createSignal<Step>(1);
  const [teamName, setTeamName] = createSignal("");
  const [allAgents, setAllAgents] = createSignal<AgentEntry[]>([]);
  const [selectedAgents, setSelectedAgents] = createSignal<Set<string>>(new Set());
  const [coordinator, setCoordinator] = createSignal<string>("");
  const [repos, setRepos] = createSignal<RepoEntry[]>([]);
  const [repoInput, setRepoInput] = createSignal("");
  const [contextAlertDrafts, setContextAlertDrafts] =
    createSignal<ContextAlertThresholdDraft[]>([]);
  const [repoError, setRepoError] = createSignal("");
  const [createError, setCreateError] = createSignal("");
  const [creating, setCreating] = createSignal(false);
  const [loadingAgents, setLoadingAgents] = createSignal(false);
  const [agentFilter, setAgentFilter] = createSignal("");
  let nameRef!: HTMLInputElement;

  const contextAlertValidation = createMemo(() =>
    validateContextAlertThresholdDrafts(contextAlertDrafts()),
  );

  const currentProjectName = createMemo(() => {
    const path = trimTrailingSeparators(props.projectPath);
    const separatorIndex = Math.max(path.lastIndexOf("/"), path.lastIndexOf("\\"));
    return separatorIndex >= 0 ? path.slice(separatorIndex + 1) : path;
  });

  const agentsByProject = createMemo(() => {
    const filter = agentFilter().toLowerCase();
    const filtered = filter
      ? allAgents().filter((agent) => agent.name.toLowerCase().includes(filter))
      : allAgents();

    const grouped = new Map<string, AgentEntry[]>();
    for (const agent of filtered) {
      const entries = grouped.get(agent.projectName) ?? [];
      entries.push(agent);
      grouped.set(agent.projectName, entries);
    }

    const current = currentProjectName();
    const entries = Array.from(grouped.entries());
    entries.sort((left, right) => {
      if (left[0] === current) return -1;
      if (right[0] === current) return 1;
      return left[0].localeCompare(right[0]);
    });
    return new Map(entries);
  });

  const agentIndexByPath = createMemo(
    () =>
      new Map(
        Array.from(agentsByProject().values())
          .flat()
          .map((agent, i) => [agent.path, i]),
      ),
  );
  const agentDetail = (agent: AgentEntry) =>
    agent.isLocal ? agent.name : `${agent.name}@${agent.projectName}`;

  const selectedAgentList = createMemo(() =>
    allAgents().filter((agent) => selectedAgents().has(agent.path)),
  );

  const portableAgentRef = (path: string): string => {
    const last = path.replaceAll("\\", "/").split("/").findLast(Boolean) ?? path;
    return last.startsWith("_agent_") ? last : `_agent_${last}`;
  };

  const agentLabel = (agent: AgentEntry) => (
    <>
      {agent.name}
      <Show when={!agent.isLocal}>
        <span class="wizard-agent-project">@{agent.projectName}</span>
      </Show>
    </>
  );

  const canNext1 = createMemo(() => {
    const name = teamName().trim();
    return name.length > 0 && !name.includes("/") && !name.includes("\\") && !name.includes(" ");
  });

  const canNext2 = createMemo(() => selectedAgents().size > 0 && coordinator() !== "");

  const canCreate = createMemo(() =>
    !creating() && canNext1() && canNext2() && contextAlertValidation().valid && repoInput() === "",
  );

  onMount(async () => {
    setLoadingAgents(true);
    try {
      const paths = projectStore.projects.map((project) => project.path);
      const result = await EntityAPI.listAllAgents(paths, props.projectPath);
      setAllAgents(
        result.map((agent) => {
          if (!agent.projectPath?.trim() || typeof agent.isLocal !== "boolean") {
            throw new Error("Agent project identity is missing. Reload and try again.");
          }
          return { ...agent, projectPath: agent.projectPath, isLocal: agent.isLocal };
        }),
      );
    } catch (error: unknown) {
      console.error("list_all_agents failed:", error);
      setCreateError(normalizeCaughtError(error, "Failed to load agents"));
    } finally {
      setLoadingAgents(false);
    }
  });

  const toggleAgent = (path: string) => {
    setSelectedAgents((previous) => {
      const next = new Set(previous);
      if (next.has(path)) {
        next.delete(path);
        if (coordinator() === path) setCoordinator("");
      } else {
        next.add(path);
      }
      return next;
    });
  };

  const addRepo = () => {
    if (creating()) return;
    const url = repoInput().trim();
    if (!url) return;
    if (repos().some((repo) => repo.url === url)) {
      setRepoError("Repo already added");
      return;
    }
    setRepos((previous) => [
      ...previous,
      { url, agents: new Set(selectedAgentList().map((agent) => agent.path)) },
    ]);
    setRepoInput("");
    setRepoError("");
  };

  const removeRepo = (url: string) => {
    if (creating()) return;
    setRepos((previous) => previous.filter((repo) => repo.url !== url));
  };

  const toggleRepoAgent = (repoUrl: string, agentPath: string) => {
    if (creating()) return;
    setRepos((previous) =>
      previous.map((repo) => {
        if (repo.url !== repoUrl) return repo;
        const nextAgents = new Set(repo.agents);
        if (nextAgents.has(agentPath)) nextAgents.delete(agentPath);
        else nextAgents.add(agentPath);
        return { ...repo, agents: nextAgents };
      }),
    );
  };

  const toggleRepoAll = (repoUrl: string) => {
    if (creating()) return;
    setRepos((previous) =>
      previous.map((repo) => {
        if (repo.url !== repoUrl) return repo;
        const allSelected = selectedAgentList().every((agent) => repo.agents.has(agent.path));
        const nextAgents = allSelected
          ? new Set<string>()
          : new Set(selectedAgentList().map((agent) => agent.path));
        return { ...repo, agents: nextAgents };
      }),
    );
  };

  const handleCreate = async () => {
    const validation = contextAlertValidation();
    if (
      creating()
      || !canNext1()
      || !canNext2()
      || !validation.valid
      || repoInput() !== ""
    ) {
      return;
    }

    const agentSources: TeamAgentSource[] = selectedAgentList().map((agent) => ({
      agentRef: portableAgentRef(agent.path),
      sourceProjectPath: agent.projectPath,
    }));
    if (new Set(agentSources.map((source) => source.agentRef)).size !== agentSources.length) {
      setCreateError(
        "Selected agents have the same portable reference. Select only one agent per reference."
      );
      return;
    }

    const request = {
      projectPath: props.projectPath,
      name: teamName().trim(),
      agents: Array.from(selectedAgents()).map(portableAgentRef),
      coordinator: portableAgentRef(coordinator()),
      repos: repos().map((repo) => ({
        url: repo.url,
        agents: Array.from(repo.agents).map(portableAgentRef),
      })),
      contextAlertPercentages: [...validation.canonicalPercentages],
      agentSources,
    };

    setCreating(true);
    setCreateError("");
    try {
      await EntityAPI.createTeam(
        request.projectPath,
        request.name,
        request.agents,
        request.coordinator,
        request.repos,
        request.contextAlertPercentages,
        request.agentSources,
      );
      await projectStore.reloadProject(request.projectPath);
      props.onClose();
    } catch (error: unknown) {
      console.error("create_team failed:", error);
      setCreateError(normalizeCaughtError(error, "Failed to create team"));
    } finally {
      setCreating(false);
    }
  };

  const handleKeyDown = (event: KeyboardEvent) => {
    if (event.key === "Enter" && !event.shiftKey && step() === 1) {
      event.preventDefault();
      if (canNext1()) setStep(2);
    }
  };

  const handleDocumentKeyDown = (event: KeyboardEvent) => {
    if (event.key === "Escape" && !creating()) props.onClose();
  };

  document.addEventListener("keydown", handleDocumentKeyDown);
  onCleanup(() => document.removeEventListener("keydown", handleDocumentKeyDown));

  return (
    <div class="modal-overlay" role="none" onKeyDown={handleKeyDown}>
      <div
        class="agent-modal entity-wizard-modal"
        data-ac-testid="newTeam.modal"
        data-ac-role="dialog"
        data-ac-state={`step-${step()}`}
        aria-busy={creating() ? "true" : "false"}
      >
        <div class="agent-modal-header">
          <span class="agent-modal-title">New Team</span>
          <span
            class="wizard-step-indicator"
            data-ac-testid="newTeam.step"
            data-ac-role="status"
            data-ac-state={`step-${step()}`}
          >Step {step()} of 3</span>
        </div>

        <Show when={step() === 1}>
          <div class="new-agent-form">
            <div class="new-agent-field">
              <label class="new-agent-label-wrap" for="new-team-name">
                <span class="new-agent-label">Team name</span>
                <input
                  id="new-team-name"
                  ref={nameRef!}
                  class="agent-search-input"
                  data-ac-testid="newTeam.name"
                  data-ac-role="textbox"
                  value={teamName()}
                  onInput={(event) => setTeamName(event.currentTarget.value)}
                  placeholder="dream-team"
                  autofocus
                />
              </label>
            </div>
          </div>
          <div class="new-agent-footer">
            <button
              class="new-agent-cancel-btn"
              data-ac-testid="newTeam.cancel"
              data-ac-role="button"
              onClick={() => props.onClose()}
            >
              Cancel
            </button>
            <button
              class="new-agent-create-btn"
              data-ac-testid="newTeam.next"
              data-ac-role="button"
              disabled={!canNext1()}
              onClick={() => setStep(2)}
            >
              Next
            </button>
          </div>
        </Show>

        <Show when={step() === 2}>
          <div class="wizard-body" data-ac-testid="newTeam.agents" data-ac-role="list">
            <Show when={createError()}>
              <div
                class="new-agent-error"
                data-ac-testid="newTeam.error"
                data-ac-role="status"
                role="alert"
                aria-label="Agent selection error"
              >{createError()}</div>
            </Show>
            <Show when={loadingAgents()}>
              <div
                class="wizard-loading"
                data-ac-testid="newTeam.agents.loading"
                data-ac-role="status"
              >
                Loading agents...
              </div>
            </Show>
            <Show when={!loadingAgents() && allAgents().length === 0}>
              <div class="wizard-empty" data-ac-testid="newTeam.agents.empty" data-ac-role="status">
                No agents found in any project.</div>
            </Show>
            <Show when={!loadingAgents() && allAgents().length > 0}>
              <div class="wizard-search-row">
                <svg aria-hidden="true" class="wizard-search-icon" viewBox="0 0 16 16"
                  width="14" height="14" fill="none" stroke="currentColor" stroke-width="1.5">
                  <circle cx="6.5" cy="6.5" r="5" />
                  <line x1="10" y1="10" x2="14.5" y2="14.5" />
                </svg>
                <input
                  class="wizard-search-input"
                  data-ac-testid="newTeam.agentFilter"
                  data-ac-role="textbox"
                  value={agentFilter()}
                  onInput={(event) => setAgentFilter(event.currentTarget.value)}
                  placeholder="Filter agents..."
                />
              </div>
              <For each={Array.from(agentsByProject().entries())}>
                {([projectName, agents]) => (
                  <div class="wizard-agent-group">
                    <div class="wizard-group-title">{projectName}</div>
                    <For each={agents}>
                      {(agent) => {
                        const isSelected = () => selectedAgents().has(agent.path);
                        const isCoordinator = () => coordinator() === agent.path;
                        const testId = () => `newTeam.agent.${agentIndexByPath().get(agent.path)}`;
                        return (
                          <div class="wizard-agent-row">
                            <label class="wizard-checkbox-label">
                              <input
                                type="checkbox"
                                data-ac-testid={testId()}
                                data-ac-role="checkbox"
                                data-ac-detail={agentDetail(agent)}
                                checked={isSelected()}
                                onChange={() => toggleAgent(agent.path)}
                              />
                              <span class="wizard-agent-name">{agentLabel(agent)}</span>
                            </label>
                            <Show when={isSelected()}>
                              <label class="wizard-coord-label" title="Set as orchestrator">
                                <input
                                  type="radio"
                                  name="coordinator"
                                  data-ac-testid={`${testId()}.coord`}
                                  data-ac-role="radio"
                                  checked={isCoordinator()}
                                  onChange={() => setCoordinator(agent.path)}
                                />
                                <span class="wizard-coord-text">Coord</span>
                              </label>
                            </Show>
                          </div>
                        );
                      }}
                    </For>
                  </div>
                )}
              </For>
            </Show>
          </div>
          <div class="new-agent-footer">
            <button
              class="new-agent-cancel-btn"
              data-ac-testid="newTeam.back"
              data-ac-role="button"
              onClick={() => setStep(1)}
            >
              Back
            </button>
            <button
              class="new-agent-create-btn"
              data-ac-testid="newTeam.next"
              data-ac-role="button"
              disabled={!canNext2()}
              onClick={() => setStep(3)}
            >
              Next
            </button>
          </div>
        </Show>

        <Show when={step() === 3}>
          <div class="wizard-body">
            <TeamContextAlertsEditor
              idPrefix="new-team-context-alerts"
              testIdPrefix="newTeam.contextAlerts"
              drafts={contextAlertDrafts()}
              validation={contextAlertValidation()}
              disabled={creating()}
              onChange={(next) => {
                if (creating()) return;
                setContextAlertDrafts(next);
              }}
            />

            <section class="team-settings-section" aria-labelledby="new-team-repositories-heading">
              <h3 id="new-team-repositories-heading" class="team-settings-heading">
                Repositories (optional)
              </h3>
              <div class="wizard-repo-input-row">
                <input
                  class="agent-search-input"
                  data-ac-testid="newTeam.repoInput"
                  data-ac-role="textbox"
                  value={repoInput()}
                  disabled={creating()}
                  onInput={(event) => {
                    if (creating()) {
                      event.currentTarget.value = repoInput();
                      return;
                    }
                    setRepoInput(event.currentTarget.value);
                    setRepoError("");
                  }}
                  placeholder="https://github.com/org/repo.git"
                  onKeyDown={(event) => {
                    if (creating()) return;
                    if (event.key === "Enter") {
                      event.preventDefault();
                      addRepo();
                    }
                  }}
                />
                <button
                  class="new-agent-browse-btn"
                  data-ac-testid="newTeam.addRepo"
                  data-ac-role="button"
                  type="button"
                  disabled={creating()}
                  onClick={addRepo}
                >
                  Add Repo
                </button>
              </div>

              <Show when={repos().length > 0}>
                <div class="wizard-repo-list">
                  <For each={repos()}>
                    {(repo, r) => {
                      const allChecked = () =>
                        selectedAgentList().every((agent) => repo.agents.has(agent.path));
                      return (
                        <div
                          class="wizard-repo-card"
                          data-ac-testid={`newTeam.repo.${r()}`}
                          data-ac-role="row"
                          data-ac-detail={repoDisplayName(repo.url)}
                        >
                          <div class="wizard-repo-header">
                            <span class="wizard-repo-name">{repoDisplayName(repo.url)}</span>
                            <button
                              class="wizard-repo-remove"
                              data-ac-testid={`newTeam.repo.${r()}.remove`}
                              data-ac-role="button"
                              type="button"
                              disabled={creating()}
                              onClick={() => removeRepo(repo.url)}
                              title="Remove repo"
                            >
                              &#x2715;
                            </button>
                          </div>
                          <div class="wizard-repo-agents">
                            <label class="wizard-checkbox-label wizard-all-label">
                              <input
                                type="checkbox"
                                data-ac-testid={`newTeam.repo.${r()}.allAgents`}
                                data-ac-role="checkbox"
                                checked={allChecked()}
                                disabled={creating()}
                                onChange={() => toggleRepoAll(repo.url)}
                              />
                              <span>All agents</span>
                            </label>
                            <For each={selectedAgentList()}>
                              {(agent, s) => (
                                <label class="wizard-checkbox-label">
                                  <input
                                    type="checkbox"
                                    data-ac-testid={`newTeam.repo.${r()}.agent.${s()}`}
                                    data-ac-role="checkbox"
                                    data-ac-detail={agentDetail(agent)}
                                    checked={repo.agents.has(agent.path)}
                                    disabled={creating()}
                                    onChange={() => toggleRepoAgent(repo.url, agent.path)}
                                  />
                                  <span>{agentLabel(agent)}</span>
                                </label>
                              )}
                            </For>
                          </div>
                        </div>
                      );
                    }}
                  </For>
                </div>
              </Show>

              <Show when={repos().length === 0}>
                <div class="wizard-empty">No repos added yet. Add repo URLs above.</div>
              </Show>

              <Show when={repoError()}>
                <div
                  id="new-team-repository-error"
                  data-ac-testid="newTeam.repoError"
                  data-ac-role="status"
                  class="new-agent-error"
                  role="alert"
                  aria-label="Repository error"
                >
                  {repoError()}
                </div>
              </Show>
            </section>

            <Show when={createError()}>
              <div
                id="new-team-create-error"
                data-ac-testid="newTeam.error"
                data-ac-role="status"
                class="new-agent-error"
                role="alert"
                aria-label="Team creation error"
              >
                {createError()}
              </div>
            </Show>
          </div>
          <div class="new-agent-footer">
            <button
              class="new-agent-cancel-btn"
              data-ac-testid="newTeam.back"
              data-ac-role="button"
              disabled={creating()}
              onClick={() => {
                if (!creating()) setStep(2);
              }}
            >
              Back
            </button>
            <button
              class="new-agent-create-btn"
              data-ac-testid="newTeam.create"
              data-ac-role="button"
              disabled={!canCreate()}
              onClick={handleCreate}
            >
              {creating() ? "Creating..." : "Create"}
            </button>
          </div>
        </Show>
      </div>
    </div>
  );
};

export default NewTeamModal;
