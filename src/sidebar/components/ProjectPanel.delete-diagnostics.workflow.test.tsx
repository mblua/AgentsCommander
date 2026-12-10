// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import ProjectPanel from "./ProjectPanel";
import type { AcDiscoveryResult, BlockerReport } from "../../shared/types";
import { FakeTransport } from "../../shared/testing/fake-transport";
import {
  click,
  contextMenu,
  discovery,
  installBrowserDomStubs,
  input,
  renderWithFakeTransport,
  resetUiStoresForTests,
  waitFor,
} from "../../shared/testing/ui-harness";
import { projectStore } from "../stores/project";

const projectPath = "C:\\Project";
const workgroupPath = `${projectPath}\\.ac\\wg-1-dev-team`;

const emptyDiscovery = () => discovery({ teams: [], workgroups: [], agents: [] });

function initialDiscovery(): AcDiscoveryResult {
  return discovery({
    agents: [],
    teams: [
      {
        name: "dev-team",
        agents: ["architect"],
        coordinator: "architect",
      },
    ],
    workgroups: [
      {
        name: "wg-1-dev-team",
        path: workgroupPath,
        task: null,
        taskTitle: "Delete diagnostics",
        teamName: "dev-team",
        agents: [
          {
            name: "architect",
            path: `${workgroupPath}\\__agent_architect`,
            repoPaths: [],
            isCoordinator: true,
          },
        ],
      },
    ],
  });
}

const blockerReport: BlockerReport = {
  workgroup: "wg-1-dev-team",
  platform: "windows",
  diagnosticAvailable: true,
  rawOsError: "sharing violation",
  sessions: [],
  processes: [],
  liveSessions: [
    {
      sessionId: "session-1",
      agentName: "dev-webpage-ui",
      cwd: `${workgroupPath}\\__agent_dev-webpage-ui`,
    },
  ],
  externalProcesses: [
    {
      pid: 4242,
      name: "node.exe",
      cwd: projectPath,
      files: [`${workgroupPath}\\package.json`],
    },
  ],
};

function findButton(text: string): HTMLButtonElement {
  const button = Array.from(document.body.querySelectorAll("button")).find(
    (candidate) => candidate.textContent?.trim() === text
  );
  if (!(button instanceof HTMLButtonElement)) {
    throw new Error(`Button not found: ${text}`);
  }
  return button;
}

function findWorkgroupHeader(root: ParentNode): Element {
  const header = Array.from(root.querySelectorAll(".ac-wg-header")).find(
    (candidate) =>
      candidate.getAttribute("title") === workgroupPath &&
      candidate.textContent?.includes("wg-1-dev-team")
  );
  if (!header) {
    throw new Error("Workgroup header not found");
  }
  return header;
}

function renderPanel(
  fake: FakeTransport,
  discoverResult: () => AcDiscoveryResult
): ReturnType<typeof renderWithFakeTransport> {
  fake.resolve("new_project", {
    path: projectPath,
    registered: true,
    created: false,
  });
  fake.onInvoke("discover_project", discoverResult);
  return renderWithFakeTransport(() => <ProjectPanel />, fake);
}

/** Loads the project and clicks through to the delete-room confirmation. */
async function openDeleteRoomModal(
  rendered: ReturnType<typeof renderWithFakeTransport>
): Promise<void> {
  await projectStore.createAndLoad(projectPath);
  await waitFor(() => expect(rendered.root.textContent).toContain("wg-1-dev-team"));
  contextMenu(findWorkgroupHeader(rendered.root));
  await waitFor(() => expect(document.body.textContent).toContain("Delete Room"));
  click(findButton("Delete Room"));
  await waitFor(() => expect(document.body.textContent).toContain("This action cannot be undone"));
}

/** Fails the first delete with a valid BLOCKERS payload, waits for the blocker panel, then clicks
    Retry. */
async function retryAfterFirstBlockerFailure(
  rendered: ReturnType<typeof renderWithFakeTransport>,
  fake: FakeTransport
): Promise<void> {
  await openDeleteRoomModal(rendered);
  click(findButton("Delete"));
  await waitFor(() =>
    expect(document.body.textContent).toContain("Windows reported the room is locked.")
  );
  click(findButton("Retry"));
  await waitFor(() => expect(fake.callsFor("delete_workgroup")).toHaveLength(2));
}

describe("ProjectPanel workgroup delete diagnostics workflow", () => {
  let cleanupDom: (() => void) | null = null;

  beforeEach(() => {
    cleanupDom = installBrowserDomStubs();
    resetUiStoresForTests();
  });

  afterEach(() => {
    cleanupDom?.();
    cleanupDom = null;
    resetUiStoresForTests();
    document.body.replaceChildren();
  });

  it("shows blocker diagnostics and retries delete with the same force flag", async () => {
    const fake = new FakeTransport();
    let deleteAttempts = 0;

    fake.onInvoke("delete_workgroup", () => {
      deleteAttempts += 1;
      if (deleteAttempts === 1) {
        throw `BLOCKERS:${JSON.stringify(blockerReport)}`;
      }
      return undefined;
    });

    const rendered = renderPanel(fake, () =>
      deleteAttempts > 1 ? emptyDiscovery() : initialDiscovery()
    );
    try {
      await openDeleteRoomModal(rendered);
      click(findButton("Delete"));

      await waitFor(() => expect(fake.callsFor("delete_workgroup")).toHaveLength(1));
      expect(fake.callsFor("delete_workgroup")[0].args).toEqual({
        projectPath,
        workgroupName: "wg-1-dev-team",
        force: false,
      });

      await waitFor(() => {
        expect(document.body.textContent).toContain("dev-webpage-ui");
        expect(document.body.textContent).toContain("node.exe");
      });

      click(findButton("Retry"));

      await waitFor(() => expect(fake.callsFor("delete_workgroup")).toHaveLength(2));
      expect(fake.callsFor("delete_workgroup")[1].args).toEqual({
        projectPath,
        workgroupName: "wg-1-dev-team",
        force: false,
      });
      await waitFor(() => expect(fake.callsFor("discover_project").length).toBeGreaterThan(1));
    } finally {
      rendered.cleanup();
    }
  });

  it("requires confirmation and retries dirty repo deletes with force", async () => {
    const fake = new FakeTransport();
    let deleteAttempts = 0;

    fake.onInvoke("delete_workgroup", () => {
      deleteAttempts += 1;
      if (deleteAttempts === 1) {
        throw "DIRTY_REPOS:repo has uncommitted changes";
      }
      return undefined;
    });

    const rendered = renderPanel(fake, () =>
      deleteAttempts > 1 ? emptyDiscovery() : initialDiscovery()
    );
    try {
      await openDeleteRoomModal(rendered);
      click(findButton("Delete"));

      await waitFor(() =>
        expect(document.body.textContent).toContain("repo has uncommitted changes")
      );

      const confirmInput = document.body.querySelector(".new-agent-input");
      if (!(confirmInput instanceof HTMLInputElement)) {
        throw new Error("Dirty repo confirmation input not found");
      }
      input(confirmInput, "wg-1-dev-team");
      click(findButton("Delete"));

      await waitFor(() => expect(fake.callsFor("delete_workgroup")).toHaveLength(2));
      expect(fake.callsFor("delete_workgroup")[1].args).toEqual({
        projectPath,
        workgroupName: "wg-1-dev-team",
        force: true,
      });
    } finally {
      rendered.cleanup();
    }
  });

  it("shows the raw delete error for a generic failure and no blocker panel", async () => {
    const fake = new FakeTransport();
    fake.onInvoke("delete_workgroup", () => {
      throw new Error("backend exploded");
    });

    const rendered = renderPanel(fake, initialDiscovery);
    try {
      await openDeleteRoomModal(rendered);
      click(findButton("Delete"));

      await waitFor(() => expect(document.body.textContent).toContain("backend exploded"));
      expect(document.body.textContent).not.toContain("Windows reported the room is locked");
      const retry = Array.from(document.body.querySelectorAll("button")).find(
        (candidate) => candidate.textContent?.trim() === "Retry"
      );
      expect(retry).toBeUndefined();
    } finally {
      rendered.cleanup();
    }
  });

  it("shows the unparsable blocker-report error for a malformed BLOCKERS payload", async () => {
    const fake = new FakeTransport();
    fake.onInvoke("delete_workgroup", () => {
      throw "BLOCKERS:not-json";
    });

    const rendered = renderPanel(fake, initialDiscovery);
    try {
      await openDeleteRoomModal(rendered);
      click(findButton("Delete"));

      await waitFor(() =>
        expect(document.body.textContent).toContain(
          "Room is locked, but the blocker report could not be parsed. Try again."
        )
      );
      expect(document.body.textContent).not.toContain("Windows reported the room is locked");
    } finally {
      rendered.cleanup();
    }
  });

  it("renders the second blocker report when retry fails with a different report", async () => {
    const fake = new FakeTransport();
    const secondReport: BlockerReport = {
      ...blockerReport,
      rawOsError: "access denied",
      liveSessions: [
        {
          sessionId: "session-2",
          agentName: "dev-rust",
          cwd: `${workgroupPath}\\__agent_dev-rust`,
        },
      ],
    };
    let deleteAttempts = 0;
    fake.onInvoke("delete_workgroup", () => {
      deleteAttempts += 1;
      if (deleteAttempts === 1) {
        throw `BLOCKERS:${JSON.stringify(blockerReport)}`;
      }
      throw `BLOCKERS:${JSON.stringify(secondReport)}`;
    });

    const rendered = renderPanel(fake, initialDiscovery);
    try {
      await retryAfterFirstBlockerFailure(rendered, fake);

      await waitFor(() => expect(document.body.textContent).toContain("dev-rust"));
      expect(document.body.textContent).not.toContain("dev-webpage-ui");
      expect(document.querySelector(".new-agent-error")).toBeNull();
      expect(document.querySelector(".new-agent-input")).toBeNull();
      expect(findButton("Retry").disabled).toBe(false);
    } finally {
      rendered.cleanup();
    }
  });

  it(
    "clears the blocker panel and shows the retry parse error for a malformed BLOCKERS payload",
    async () => {
      const fake = new FakeTransport();
      let deleteAttempts = 0;
      fake.onInvoke("delete_workgroup", () => {
        deleteAttempts += 1;
        if (deleteAttempts === 1) {
          throw `BLOCKERS:${JSON.stringify(blockerReport)}`;
        }
        throw "BLOCKERS:not-json";
      });

      const rendered = renderPanel(fake, initialDiscovery);
      try {
        await retryAfterFirstBlockerFailure(rendered, fake);

        await waitFor(() =>
          expect(document.body.textContent).toContain(
            "Room is still locked, but the blocker report could not be parsed. Try again."
          )
        );
        expect(document.body.textContent).not.toContain("Windows reported the room is locked.");
        expect(document.body.textContent).not.toContain("Retrying");
      } finally {
        rendered.cleanup();
      }
    }
  );

  it(
    "clears the blocker panel and asks for dirty-repo confirmation when retry fails with DIRTY_REPOS",
    async () => {
      const fake = new FakeTransport();
      let deleteAttempts = 0;
      fake.onInvoke("delete_workgroup", () => {
        deleteAttempts += 1;
        if (deleteAttempts === 1) {
          throw `BLOCKERS:${JSON.stringify(blockerReport)}`;
        }
        throw "DIRTY_REPOS:repo has uncommitted changes on retry";
      });

      const rendered = renderPanel(fake, initialDiscovery);
      try {
        await retryAfterFirstBlockerFailure(rendered, fake);

        await waitFor(() =>
          expect(document.body.textContent).toContain("repo has uncommitted changes on retry")
        );
        expect(document.querySelector(".new-agent-input")).not.toBeNull();
        expect(document.body.textContent).not.toContain("Windows reported the room is locked.");
        expect(document.body.textContent).not.toContain("Retrying");
      } finally {
        rendered.cleanup();
      }
    }
  );

  it(
    "clears the blocker panel and shows the plain error when retry fails generically",
    async () => {
      const fake = new FakeTransport();
      let deleteAttempts = 0;
      fake.onInvoke("delete_workgroup", () => {
        deleteAttempts += 1;
        if (deleteAttempts === 1) {
          throw `BLOCKERS:${JSON.stringify(blockerReport)}`;
        }
        throw new Error("retry exploded");
      });

      const rendered = renderPanel(fake, initialDiscovery);
      try {
        await retryAfterFirstBlockerFailure(rendered, fake);

        await waitFor(() => expect(document.body.textContent).toContain("retry exploded"));
        expect(document.body.textContent).not.toContain("Windows reported the room is locked.");
        expect(document.body.textContent).not.toContain("Retrying");
        expect(document.querySelector(".new-agent-input")).toBeNull();
      } finally {
        rendered.cleanup();
      }
    }
  );
});
