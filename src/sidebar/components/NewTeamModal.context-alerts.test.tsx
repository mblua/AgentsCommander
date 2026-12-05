// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import NewTeamModal from "./NewTeamModal";
import { FakeTransport } from "../../shared/testing/fake-transport";
import {
  click,
  discovery,
  input,
  installBrowserDomStubs,
  renderWithFakeTransport,
  resetUiStoresForTests,
  waitFor,
} from "../../shared/testing/ui-harness";

const projectPath = "C:\\Project";
const agentPath = `${projectPath}\\.ac\\_agent_dev-webpage-ui`;
const repoUrl = "https://github.com/acme/repo.git";

interface Deferred<T> {
  promise: Promise<T>;
  resolve: (value: T) => void;
  reject: (reason: unknown) => void;
}

function deferred<T>(): Deferred<T> {
  let resolvePromise!: (value: T) => void;
  let rejectPromise!: (reason: unknown) => void;
  const promise = new Promise<T>((resolve, reject) => {
    resolvePromise = resolve;
    rejectPromise = reject;
  });
  return { promise, resolve: resolvePromise, reject: rejectPromise };
}

function setupTransport(fake: FakeTransport): void {
  fake.resolve("list_all_agents", [
    { name: "dev-webpage-ui", path: agentPath, projectName: "Project", projectPath, isLocal: true },
  ]);
  fake.resolve("create_team", undefined);
  fake.resolve("discover_project", discovery());
}

function button(label: string): HTMLButtonElement {
  const found = Array.from(document.body.querySelectorAll("button")).find(
    (candidate) => candidate.textContent?.trim() === label,
  );
  if (!(found instanceof HTMLButtonElement)) throw new Error(`Button not found: ${label}`);
  return found;
}

function field(selector: string): HTMLInputElement {
  const found = document.body.querySelector(selector);
  if (!(found instanceof HTMLInputElement)) throw new Error(`Input not found: ${selector}`);
  return found;
}

async function advanceToStepThree(): Promise<void> {
  await waitFor(() => expect(field('input[placeholder="dream-team"]')).toBeTruthy());
  input(field('input[placeholder="dream-team"]'), "dev-team");
  click(button("Next"));

  await waitFor(() => expect(document.body.querySelector('input[type="checkbox"]')).toBeTruthy());
  const agentCheckbox = document.body.querySelector('input[type="checkbox"]');
  if (!(agentCheckbox instanceof HTMLInputElement)) throw new Error("Agent checkbox missing");
  click(agentCheckbox);
  await waitFor(() => expect(document.body.querySelector('input[type="radio"]')).toBeTruthy());
  const coordinatorRadio = document.body.querySelector('input[type="radio"]');
  if (!(coordinatorRadio instanceof HTMLInputElement)) throw new Error("Coordinator radio missing");
  click(coordinatorRadio);
  await waitFor(() => expect(button("Next").disabled).toBe(false));
  click(button("Next"));
  await waitFor(() => expect(button("Add threshold")).toBeTruthy());
}

function addThreshold(raw: string): HTMLInputElement {
  click(button("Add threshold"));
  const allInputs = Array.from(
    document.body.querySelectorAll<HTMLInputElement>(".team-context-alert-input"),
  );
  const thresholdInput = allInputs[allInputs.length - 1];
  if (!thresholdInput) throw new Error("Threshold input missing");
  input(thresholdInput, raw);
  return thresholdInput;
}

describe("NewTeamModal context alerts", () => {
  let restoreDom: (() => void) | null = null;
  let rendered: ReturnType<typeof renderWithFakeTransport> | null = null;

  beforeEach(() => {
    restoreDom = installBrowserDomStubs();
    resetUiStoresForTests();
    vi.spyOn(console, "error").mockImplementation(() => undefined);
  });

  afterEach(() => {
    rendered?.cleanup();
    rendered = null;
    restoreDom?.();
    restoreDom = null;
    resetUiStoresForTests();
    document.body.replaceChildren();
    vi.restoreAllMocks();
  });

  it("submits the default empty policy, reloads, and closes in order", async () => {
    for (const method of ["No repos", "Add Repo", "Enter"]) {
      const fake = new FakeTransport();
      const order: string[] = [];
      setupTransport(fake);
      fake.onInvoke("create_team", () => {
        order.push("create");
      });
      fake.onInvoke("discover_project", () => {
        order.push("reload");
        return discovery();
      });
      const onClose = vi.fn(() => order.push("close"));
      rendered = renderWithFakeTransport(
        () => <NewTeamModal projectPath={projectPath} onClose={onClose} />,
        fake,
      );

      await advanceToStepThree();
      if (method !== "No repos") {
        const repositoryInput = field('input[placeholder="https://github.com/org/repo.git"]');
        input(repositoryInput, repoUrl);
        expect(button("Create").disabled).toBe(true);
        if (method === "Enter") {
          repositoryInput.dispatchEvent(
            new KeyboardEvent("keydown", { key: "Enter", bubbles: true })
          );
        } else {
          click(button("Add Repo"));
        }
        expect(repositoryInput.value).toBe("");
        expect(document.body.querySelectorAll(".wizard-repo-card")).toHaveLength(1);
        expect(button("Create").disabled).toBe(false);
      }
      click(button("Create"));
      await waitFor(() => expect(onClose).toHaveBeenCalledTimes(1));

      expect(fake.callsFor("create_team")).toEqual([
        {
          cmd: "create_team",
          args: {
            projectPath,
            name: "dev-team",
            agents: ["_agent_dev-webpage-ui"],
            coordinator: "_agent_dev-webpage-ui",
            repos: method === "No repos"
              ? []
              : [{ url: repoUrl, agents: ["_agent_dev-webpage-ui"] }],
            contextAlertPercentages: [],
            agentSources: [{ agentRef: "_agent_dev-webpage-ui", sourceProjectPath: projectPath }],
          },
        },
      ]);
      expect(order).toEqual(["create", "reload", "close"]);
      rendered.cleanup();
      rendered = null;
      document.body.replaceChildren();
      resetUiStoresForTests();
    }
  });

  it.each([
    { pending: "https://github.com/acme/pending.git", added: false },
    { pending: "   ", added: false },
    { pending: "https://github.com/acme/pending.git", added: true },
    { pending: "   ", added: true },
  ])(
    "blocks raw pending repository $pending with added=$added even when the control is bypassed",
    async ({ pending, added }) => {
      const fake = new FakeTransport();
      setupTransport(fake);
      const onClose = vi.fn();
      rendered = renderWithFakeTransport(
        () => <NewTeamModal projectPath={projectPath} onClose={onClose} />,
        fake,
      );
      await advanceToStepThree();
      const repositoryInput = field('input[placeholder="https://github.com/org/repo.git"]');
      if (added) {
        input(repositoryInput, repoUrl);
        click(button("Add Repo"));
      }
      input(repositoryInput, pending);
      const createButton = button("Create");
      expect(createButton.disabled).toBe(true);
      click(createButton);
      createButton.disabled = false;
      click(createButton);
      createButton.disabled = true;
      expect(createButton.disabled).toBe(true);
      expect(repositoryInput.value).toBe(pending);
      expect(document.body.querySelectorAll(".wizard-repo-card")).toHaveLength(added ? 1 : 0);
      expect(document.body.querySelector('[role="alert"]')).toBeNull();
      expect(document.body.querySelector(".entity-wizard-modal")?.getAttribute("aria-busy"))
        .toBe("false");
      expect(fake.callsFor("create_team")).toHaveLength(0);
      expect(fake.callsFor("discover_project")).toHaveLength(0);
      expect(onClose).not.toHaveBeenCalled();

      if (pending === "   ") {
        click(button("Add Repo"));
        repositoryInput.dispatchEvent(
          new KeyboardEvent("keydown", { key: "Enter", bubbles: true })
        );
        expect(repositoryInput.value).toBe(pending);
        expect(document.body.querySelectorAll(".wizard-repo-card")).toHaveLength(added ? 1 : 0);
        expect(createButton.disabled).toBe(true);
      }
      click(button("Back"));
      click(button("Next"));
      expect(field('input[placeholder="https://github.com/org/repo.git"]').value).toBe(pending);
      expect(document.body.querySelectorAll(".wizard-repo-card")).toHaveLength(added ? 1 : 0);
      expect(button("Create").disabled).toBe(true);
      input(field('input[placeholder="https://github.com/org/repo.git"]'), "");
      expect(button("Create").disabled).toBe(false);
      click(button("Create"));
      await waitFor(() => expect(onClose).toHaveBeenCalledTimes(1));
      expect(fake.callsFor("create_team")).toHaveLength(1);
      expect(fake.lastCall("create_team")?.args.repos).toEqual(
        added ? [{ url: repoUrl, agents: ["_agent_dev-webpage-ui"] }] : [],
      );
      expect(fake.callsFor("discover_project")).toHaveLength(1);
    }
  );

  it("submits one, two, and three rows canonically without reordering visible drafts", async () => {
    const thresholdCases = [
      { raw: ["50"], expected: [50] },
      { raw: ["75", "25"], expected: [25, 75] },
      { raw: ["90", "50", "75"], expected: [50, 75, 90] },
    ];

    for (const thresholdCase of thresholdCases) {
      const fake = new FakeTransport();
      setupTransport(fake);
      const onClose = vi.fn();
      rendered = renderWithFakeTransport(
        () => <NewTeamModal projectPath={projectPath} onClose={onClose} />,
        fake,
      );
      await advanceToStepThree();
      for (const raw of thresholdCase.raw) addThreshold(raw);
      expect(Array.from(document.body.querySelectorAll<HTMLInputElement>(
        ".team-context-alert-input",
      )).map((element) => element.value)).toEqual(thresholdCase.raw);

      click(button("Create"));
      await waitFor(() => expect(onClose).toHaveBeenCalledTimes(1));
      expect(fake.lastCall("create_team")?.args.contextAlertPercentages).toEqual(
        thresholdCase.expected,
      );

      rendered.cleanup();
      rendered = null;
      document.body.replaceChildren();
      resetUiStoresForTests();
    }
  });

  it("blocks blank and duplicate drafts, then enables Create after correction", async () => {
    const fake = new FakeTransport();
    setupTransport(fake);
    rendered = renderWithFakeTransport(
      () => <NewTeamModal projectPath={projectPath} onClose={() => undefined} />,
      fake,
    );
    await advanceToStepThree();

    click(button("Add threshold"));
    const first = field(".team-context-alert-input");
    expect(button("Create").disabled).toBe(true);
    click(button("Create"));
    expect(fake.callsFor("create_team")).toHaveLength(0);

    input(first, "80");
    const second = addThreshold("080");
    expect(first.getAttribute("aria-invalid")).toBe("true");
    expect(second.getAttribute("aria-invalid")).toBe("true");
    expect(button("Create").disabled).toBe(true);
    click(button("Create"));
    expect(fake.callsFor("create_team")).toHaveLength(0);
    expect(fake.callsFor("discover_project")).toHaveLength(0);

    input(second, "90");
    expect(button("Create").disabled).toBe(false);
  });

  it("keeps raw threshold text through Back and Next", async () => {
    const fake = new FakeTransport();
    setupTransport(fake);
    rendered = renderWithFakeTransport(
      () => <NewTeamModal projectPath={projectPath} onClose={() => undefined} />,
      fake,
    );
    await advanceToStepThree();
    addThreshold("080");

    click(button("Back"));
    await waitFor(() => expect(button("Next")).toBeTruthy());
    click(button("Next"));
    await waitFor(() => expect(field(".team-context-alert-input").value).toBe("080"));
    expect(fake.callsFor("create_team")).toHaveLength(0);
  });

  it(
    "keeps creation, repository, member, and raw state after rejection without conflating errors",
    async () => {
      const fake = new FakeTransport();
      setupTransport(fake);
      fake.reject("create_team", "create rejected");
      const onClose = vi.fn();
      rendered = renderWithFakeTransport(
        () => <NewTeamModal projectPath={projectPath} onClose={onClose} />,
        fake,
      );
      await advanceToStepThree();
      const thresholdInput = addThreshold("80");
      const repositoryInput = field('input[placeholder="https://github.com/org/repo.git"]');
      input(repositoryInput, repoUrl);
      click(button("Add Repo"));
      input(repositoryInput, repoUrl);
      click(button("Add Repo"));
      expect(document.body.querySelector('[role="alert"][aria-label="Repository error"]'))
        .toBeTruthy();

      expect(repositoryInput.value).toBe(repoUrl);
      expect(document.body.querySelectorAll(".wizard-repo-card")).toHaveLength(1);
      expect(button("Create").disabled).toBe(true);
      input(repositoryInput, "");
      expect(
        document.body.querySelector('[role="alert"][aria-label="Repository error"]')
      ).toBeNull();
      expect(button("Create").disabled).toBe(false);
      click(button("Create"));
      await waitFor(() => expect(
        document.body.querySelector('[role="alert"][aria-label="Team creation error"]')
          ?.textContent,
      ).toContain("create rejected"));
      expect(document.body.textContent).toContain("repo");
      expect(thresholdInput.value).toBe("80");
      expect(fake.lastCall("create_team")?.args.agents).toEqual(["_agent_dev-webpage-ui"]);
      expect(fake.callsFor("discover_project")).toHaveLength(0);
      expect(onClose).not.toHaveBeenCalled();

      expect(repositoryInput.value).toBe("");
      expect(button("Create").disabled).toBe(false);
      expect(fake.callsFor("create_team")).toHaveLength(1);
      expect(fake.lastCall("create_team")?.args.repos).toEqual([
        { url: repoUrl, agents: ["_agent_dev-webpage-ui"] },
      ]);
      input(repositoryInput, repoUrl);
      click(button("Add Repo"));
      expect(document.body.querySelectorAll(".wizard-repo-card")).toHaveLength(1);
      expect(button("Create").disabled).toBe(true);
      input(thresholdInput, "81");
      expect(
        document.body.querySelector('[role="alert"][aria-label="Team creation error"]')?.textContent
      ).toContain("create rejected");
      expect(document.body.querySelector('[role="alert"][aria-label="Repository error"]'))
        .toBeTruthy();
    }
  );

  it("locks all step-three interactions around one immutable deferred request", async () => {
    const fake = new FakeTransport();
    setupTransport(fake);
    const pending = deferred<void>();
    fake.onInvoke("create_team", () => pending.promise);
    const onClose = vi.fn();
    rendered = renderWithFakeTransport(
      () => <NewTeamModal projectPath={projectPath} onClose={onClose} />,
      fake,
    );
    await advanceToStepThree();
    const thresholdInput = addThreshold("80");
    const repositoryInput = field('input[placeholder="https://github.com/org/repo.git"]');
    input(repositoryInput, repoUrl);
    click(button("Add Repo"));
    const createButton = button("Create");

    click(createButton);
    await waitFor(() => expect(
      document.body.querySelector(".entity-wizard-modal")?.getAttribute("aria-busy"),
    ).toBe("true"));
    const captured = JSON.stringify(fake.lastCall("create_team")?.args);
    expect(fake.callsFor("create_team")).toHaveLength(1);
    expect(thresholdInput.disabled).toBe(true);
    expect(repositoryInput.disabled).toBe(true);
    expect(button("Add threshold").disabled).toBe(true);
    expect(button("Add Repo").disabled).toBe(true);
    expect(button("Back").disabled).toBe(true);
    expect(createButton.disabled).toBe(true);
    expect(Array.from(document.body.querySelectorAll<HTMLInputElement>(
      '.wizard-repo-card input[type="checkbox"]',
    )).every((element) => element.disabled)).toBe(true);

    document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    click(createButton);
    input(thresholdInput, "90");
    expect(fake.callsFor("create_team")).toHaveLength(1);
    expect(JSON.stringify(fake.lastCall("create_team")?.args)).toBe(captured);
    expect(onClose).not.toHaveBeenCalled();

    pending.reject(new Error("deferred rejection"));
    await waitFor(() => expect(
      document.body.querySelector('[role="alert"][aria-label="Team creation error"]')?.textContent,
    ).toContain("deferred rejection"));
    expect(document.body.querySelector(".entity-wizard-modal")?.getAttribute("aria-busy"))
      .toBe("false");
    expect(thresholdInput.disabled).toBe(false);
    expect(thresholdInput.value).toBe("80");
    expect(fake.callsFor("discover_project")).toHaveLength(0);
    expect(onClose).not.toHaveBeenCalled();
  });

  describe("NewTeamModal data-ac-testid hooks", () => {
    const rustPath = `${projectPath}\\.ac\\_agent_dev-rust`;

    const byId = (id: string) => document.body.querySelectorAll(`[data-ac-testid="${id}"]`);
    const hook = (id: string): HTMLElement => {
      const found = byId(id);
      if (found.length !== 1) throw new Error(`Expected one ${id}, found ${found.length}`);
      return found[0] as HTMLElement;
    };
    const checked = (id: string) => (hook(id) as HTMLInputElement).checked;
    const state = (id: string) => hook(id).getAttribute("data-ac-state");
    const agentRows = () =>
      Array.from(document.body.querySelectorAll('[data-ac-testid^="newTeam.agent."]')).filter(
        (row) => !row.getAttribute("data-ac-testid")?.endsWith(".coord"),
      );

    function mount(setup?: (fake: FakeTransport) => void) {
      const fake = new FakeTransport();
      fake.resolve("list_all_agents", [
        {
          name: "dev-webpage-ui",
          path: agentPath,
          projectName: "Project",
          projectPath,
          isLocal: true,
        },
        { name: "dev-rust", path: rustPath, projectName: "Project", projectPath, isLocal: true },
      ]);
      fake.resolve("create_team", undefined);
      fake.resolve("discover_project", discovery());
      setup?.(fake);
      const onClose = vi.fn();
      rendered = renderWithFakeTransport(
        () => <NewTeamModal projectPath={projectPath} onClose={onClose} />,
        fake,
      );
      return { fake, onClose };
    }

    async function toStepThree() {
      await waitFor(() => expect(byId("newTeam.name")).toHaveLength(1));
      input(hook("newTeam.name") as HTMLInputElement, "dev-team");
      click(hook("newTeam.next"));
      expect(state("newTeam.modal")).toBe("step-2");
      expect(state("newTeam.step")).toBe("step-2");
      await waitFor(() => expect(byId("newTeam.agent.1")).toHaveLength(1));
      click(hook("newTeam.agent.0"));
      click(hook("newTeam.agent.1"));
      click(hook("newTeam.agent.0.coord"));
      expect(checked("newTeam.agent.0.coord")).toBe(true);
      click(hook("newTeam.next"));
      expect(state("newTeam.modal")).toBe("step-3");
    }

    it("drives the wizard to create_team using only test IDs", async () => {
      const { fake } = mount();
      await waitFor(() => expect(byId("newTeam.name")).toHaveLength(1));
      input(hook("newTeam.name") as HTMLInputElement, "dev-team");
      click(hook("newTeam.next"));
      expect(state("newTeam.modal")).toBe("step-2");
      expect(state("newTeam.step")).toBe("step-2");
      await waitFor(() => expect(agentRows()).toHaveLength(2));

      input(hook("newTeam.agentFilter") as HTMLInputElement, "rust");
      expect(agentRows()).toHaveLength(1);
      expect(agentRows()[0].getAttribute("data-ac-detail")).toBe("dev-rust");
      expect(agentRows()[0].getAttribute("data-ac-testid")).toBe("newTeam.agent.0");
      input(hook("newTeam.agentFilter") as HTMLInputElement, "");
      expect(agentRows()).toHaveLength(2);

      click(hook("newTeam.agent.0"));
      click(hook("newTeam.agent.1"));
      click(hook("newTeam.agent.0.coord"));
      expect(checked("newTeam.agent.0.coord")).toBe(true);
      click(hook("newTeam.next"));
      expect(state("newTeam.modal")).toBe("step-3");
      click(hook("newTeam.back"));
      expect(state("newTeam.modal")).toBe("step-2");
      expect(checked("newTeam.agent.0")).toBe(true);
      expect(checked("newTeam.agent.1")).toBe(true);
      click(hook("newTeam.next"));
      expect(state("newTeam.modal")).toBe("step-3");

      input(hook("newTeam.repoInput") as HTMLInputElement, repoUrl);
      click(hook("newTeam.addRepo"));
      const repoName = hook("newTeam.repo.0").querySelector(".wizard-repo-name")?.textContent;
      expect(repoName).toBeTruthy();
      expect(hook("newTeam.repo.0").getAttribute("data-ac-detail")).toBe(repoName);
      expect(checked("newTeam.repo.0.agent.0")).toBe(true);
      expect(checked("newTeam.repo.0.agent.1")).toBe(true);
      click(hook("newTeam.repo.0.agent.1"));
      expect(checked("newTeam.repo.0.agent.1")).toBe(false);
      expect(checked("newTeam.repo.0.allAgents")).toBe(false);
      click(hook("newTeam.repo.0.allAgents"));
      expect(checked("newTeam.repo.0.agent.0")).toBe(true);
      expect(checked("newTeam.repo.0.agent.1")).toBe(true);
      click(hook("newTeam.repo.0.agent.1"));
      expect(checked("newTeam.repo.0.agent.1")).toBe(false);

      click(hook("newTeam.contextAlerts.add"));
      input(hook("newTeam.contextAlerts.threshold.0") as HTMLInputElement, "30");
      click(hook("newTeam.create"));
      await waitFor(() => expect(fake.callsFor("create_team")).toHaveLength(1));
      expect(fake.callsFor("create_team")[0].args).toMatchObject({
        name: "dev-team",
        agents: ["_agent_dev-webpage-ui", "_agent_dev-rust"],
        coordinator: "_agent_dev-webpage-ui",
        repos: [{ url: repoUrl, agents: ["_agent_dev-webpage-ui"] }],
        contextAlertPercentages: [30],
      });
    });

    it("removes a repo card by test ID", async () => {
      mount();
      await toStepThree();
      input(hook("newTeam.repoInput") as HTMLInputElement, repoUrl);
      click(hook("newTeam.addRepo"));
      expect(byId("newTeam.repo.0")).toHaveLength(1);
      click(hook("newTeam.repo.0.remove"));
      expect(byId("newTeam.repo.0")).toHaveLength(0);
    });

    it("cancels step 1 by test ID", async () => {
      const { onClose } = mount();
      await waitFor(() => expect(byId("newTeam.cancel")).toHaveLength(1));
      click(hook("newTeam.cancel"));
      expect(onClose).toHaveBeenCalledTimes(1);
    });
    it("shows repo and create errors on step 3 by test ID", async () => {
      mount((fake) => fake.reject("create_team", "create failed"));
      await toStepThree();
      expect(byId("newTeam.repoError")).toHaveLength(0);
      for (let n = 0; n < 2; n += 1) {
        input(hook("newTeam.repoInput") as HTMLInputElement, repoUrl);
        click(hook("newTeam.addRepo"));
      }
      expect(hook("newTeam.repoError").textContent).toContain("Repo already added");
      input(hook("newTeam.repoInput") as HTMLInputElement, "");
      click(hook("newTeam.create"));
      await waitFor(() => expect(hook("newTeam.error").textContent).toContain("create failed"));
    });

    it("shows loading, empty and step 2 Back by test ID", async () => {
      const agents = deferred<unknown[]>();
      mount((fake) => fake.onInvoke("list_all_agents", () => agents.promise));
      await waitFor(() => expect(byId("newTeam.name")).toHaveLength(1));
      input(hook("newTeam.name") as HTMLInputElement, "dev-team");
      click(hook("newTeam.next"));
      expect(hook("newTeam.agents.loading").textContent).toContain("Loading agents");
      expect(byId("newTeam.agents.empty")).toHaveLength(0);
      agents.resolve([]);
      await waitFor(() => expect(byId("newTeam.agents.empty")).toHaveLength(1));
      expect(byId("newTeam.agents.loading")).toHaveLength(0);
      click(hook("newTeam.back"));
      expect(state("newTeam.modal")).toBe("step-1");
    });

    it("shows the agent load error on step 2 by test ID", async () => {
      mount((fake) => fake.reject("list_all_agents", "load failed"));
      await waitFor(() => expect(byId("newTeam.name")).toHaveLength(1));
      input(hook("newTeam.name") as HTMLInputElement, "dev-team");
      click(hook("newTeam.next"));
      await waitFor(() => expect(hook("newTeam.error").textContent).toContain("load failed"));
    });
  });
});
