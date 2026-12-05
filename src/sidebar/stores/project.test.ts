// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { FakeTransport } from "../../shared/testing/fake-transport";
import { setLogLevel } from "../../shared/console-capture";
import { __setTransportForTests, type RailDiagnosticRecord } from "../../shared/ipc";
import { railEntity } from "../rail-diagnostics";
import type {
  TaskSnapshot,
  AcAgentReplica,
  AcLoopSummary,
  AcWorkgroup,
  ProjectPathConflictIssue,
  ProjectPathResolution,
} from "../../shared/types";
import { toastStore } from "../../shared/stores/toasts";

const m = vi.hoisted(() => ({
  connection: { state: "connected" as "connected" | "disconnected", generation: 0 },
  getConnection: vi.fn(),
  getSnapshot: vi.fn(),
  open: vi.fn(),
  newProject: vi.fn(),
  checkPath: vi.fn(),
  pickFolder: vi.fn(),
  discover: vi.fn(),
  removeProject: vi.fn(),
  getSettings: vi.fn(),
  updateSettings: vi.fn(),
}));

vi.mock("../../shared/ipc", async (importOriginal) => ({
  ...await importOriginal<typeof import("../../shared/ipc")>(),
  getTransportConnectionState: m.getConnection,
  TaskAPI: { getSnapshotAt: m.getSnapshot },
  ProjectAPI: {
    open: m.open,
    new: m.newProject,
    checkPath: m.checkPath,
    discover: m.discover,
    remove: m.removeProject,
    archive: vi.fn(),
  },
  SettingsAPI: {
    get: m.getSettings,
    update: m.updateSettings,
  },
  AgentCreatorAPI: {
    pickFolder: m.pickFolder,
  },
}));

import { projectStore } from "./project";
import { normalizeProjectPathForCompare } from "./project-refresh";
import { effectiveAutoClosedAt, replicaVolatileStore } from "./replica-volatile";

const PROJECT_PATH = "C:\\Users\\Maria\\Project";

function makeReplica(
  path: string,
  overrides: Partial<AcAgentReplica> = {}
): AcAgentReplica {
  return {
    name: path.split(/[\\/]/).pop() ?? "agent",
    path,
    repoPaths: [],
    isCoordinator: true,
    ...overrides,
  };
}

function makeWorkgroup(name: string, agents: AcAgentReplica[]): AcWorkgroup {
  return { name, path: `${PROJECT_PATH}\\.ac\\${name}`, task: null, agents };
}

/** Drive the real loadProject() path so the replicas land in the store exactly
 *  as discovery would deliver them, then patch them via the methods under test. */
async function loadProjectWith(workgroups: AcWorkgroup[]) {
  m.discover.mockResolvedValueOnce({ workgroups, agents: [], teams: [], loops: [] });
  await projectStore.loadProject(PROJECT_PATH);
}

/** Locate a replica by its ORIGINAL (discovery) path across the loaded tree. */
function findReplica(path: string): AcAgentReplica | undefined {
  for (const proj of projectStore.projects) {
    for (const wg of proj.workgroups) {
      const found = wg.agents.find((a) => a.path === path);
      if (found) return found;
    }
  }
  return undefined;
}

function taskSnapshot(path: string, overrides: Partial<TaskSnapshot> = {}): TaskSnapshot {
  return { workgroupRoot: path, task: "human description", taskTitle: "USER title",
    description: "human description",
    status: null, revision: "legacy:0", statusRecord: null, tailIncomplete: false, ...overrides };
}

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (error: Error) => void;
  const promise = new Promise<T>((yes, no) => { resolve = yes; reject = no; });
  return { promise, resolve, reject };
}

describe("projectStore", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    projectStore.clear();
    m.connection = { state: "connected", generation: 0 };
    m.getConnection.mockImplementation(() => m.connection);
    m.open.mockResolvedValue({ path: "C:\\Users\\Maria\\Project" });
    m.discover.mockResolvedValue({ workgroups: [], agents: [], teams: [], loops: [] });
  });

  afterEach(() => {
    projectStore.clear();
  });


  it.each((["clear", "invalidate", "remove", "archive", "prune", "replace"] as const)
    .flatMap(action => (["resolve", "reject"] as const).map(outcome => ({ action, outcome }))))(
    "does not read transport for stale $outcome after $action", async ({ action, outcome }) => {
        projectStore.clear();
        const wg = makeWorkgroup("room-1", []);
        const initial = taskSnapshot(wg.path);
        m.getSnapshot.mockResolvedValue(initial);
        await loadProjectWith([wg]);
        await vi.waitFor(() => expect(projectStore.taskSnapshot(wg.path)).toBe(initial));
        const old = deferred<TaskSnapshot>();
        m.getSnapshot.mockReturnValueOnce(old.promise);
        const pending = projectStore.refreshTaskSnapshot(wg.path);
        const error = vi.spyOn(toastStore, "error");
        try {
          if (action === "clear") projectStore.clear();
          else if (action === "invalidate") {
            projectStore.invalidateTaskSnapshots();
            m.getSnapshot.mockResolvedValueOnce(
              taskSnapshot(wg.path, { status: "new generation" }));
            await projectStore.refreshTaskSnapshot(wg.path);
          }
          else if (action === "remove") await projectStore.removeProject(PROJECT_PATH);
          else if (action === "archive") await projectStore.archiveProject(PROJECT_PATH);
          else if (action === "prune") {
            m.discover.mockResolvedValueOnce({ workgroups: [], agents: [], teams: [], loops: [] });
            await projectStore.reloadProject(PROJECT_PATH);
          } else {
            m.getSnapshot.mockResolvedValueOnce(taskSnapshot(wg.path, { status: "replacement" }));
            await projectStore.refreshTaskSnapshot(wg.path);
          }
          const reads = m.getConnection.mock.calls.length;
          const snapshot = projectStore.taskSnapshot(wg.path);
          const toasts = error.mock.calls.length;
          if (outcome === "resolve") old.resolve(taskSnapshot(wg.path, { status: "stale" }));
          else old.reject(new Error("stale failure"));
          await pending;
          expect(m.getConnection).toHaveBeenCalledTimes(reads);
          expect(projectStore.taskSnapshot(wg.path)).toBe(snapshot);
          expect(error).toHaveBeenCalledTimes(toasts);
        } finally {
          old.resolve(initial);
          await pending;
          error.mockRestore();
        }
    },
  );

  it.each(["connected", "disconnected", "generation"] as const)(
    "checks transport for a current request after %s",
    async (change) => {
    const wg = makeWorkgroup("room-1", []);
    const initial = taskSnapshot(wg.path);
    m.getSnapshot.mockResolvedValue(initial);
    await loadProjectWith([wg]);
    await vi.waitFor(() => expect(projectStore.taskSnapshot(wg.path)).toBe(initial));
    const old = deferred<TaskSnapshot>();
    m.getSnapshot.mockReturnValueOnce(old.promise);
    const pending = projectStore.refreshTaskSnapshot(wg.path);
    m.connection = change === "disconnected"
      ? { state: "disconnected", generation: 0 }
      : { state: "connected", generation: change === "generation" ? 1 : 0 };
    const reads = m.getConnection.mock.calls.length;
    old.resolve(initial);
    await pending;
    expect(m.getConnection).toHaveBeenCalledTimes(reads + 1);
    expect(projectStore.taskSnapshot(wg.path)).toBe(change === "connected" ? initial : undefined);
  });

  it("hydrates a no-session room and keeps status separate from its descriptor", async () => {
    const wg = makeWorkgroup("room-1", []);
    m.getSnapshot.mockResolvedValue(taskSnapshot(wg.path, { status: "line one\nline two" }));
    await loadProjectWith([wg]);
    await Promise.resolve();
    expect(projectStore.taskSnapshot(wg.path)?.status).toBe("line one\nline two");
    expect(projectStore.projects[0].workgroups[0].task).toBeNull();
    expect(projectStore.taskSnapshot(
      wg.path.split(String.fromCharCode(92)).join("/").toLowerCase())?.taskTitle)
      .toBe("USER title");
  });

  it("rejects reordered invalidation responses and refreshes a status-only update", async () => {
    const wg = makeWorkgroup("room-1", []);
    await loadProjectWith([wg]);
    const old = deferred<TaskSnapshot>();
    m.getSnapshot.mockReturnValueOnce(old.promise)
      .mockResolvedValueOnce(taskSnapshot(wg.path, { status: "newest" }));
    const pending = projectStore.refreshTaskSnapshot(wg.path);
    projectStore.updateWorkgroupTask(wg.path, null, "USER title");
    await projectStore.refreshTaskSnapshot(wg.path);
    old.resolve(taskSnapshot(wg.path, { status: "stale" }));
    await pending;
    expect(projectStore.taskSnapshot(wg.path)?.status).toBe("newest");
  });

  it.each(["remove", "archive", "clear", "reconnect"])(
    "rejects a late snapshot after %s",
    async (action) => {
    const wg = makeWorkgroup("room-1", []);
    await loadProjectWith([wg]);
    const old = deferred<TaskSnapshot>();
    m.getSnapshot.mockReturnValueOnce(old.promise);
    const pending = projectStore.refreshTaskSnapshot(wg.path);
    if (action === "remove") await projectStore.removeProject(PROJECT_PATH);
    else if (action === "archive") await projectStore.archiveProject(PROJECT_PATH);
    else if (action === "clear") projectStore.clear();
    else {
      // App's transport connection callback invalidates on disconnect/generation change.
      m.connection = { state: "disconnected", generation: 0 };
      projectStore.invalidateTaskSnapshots();
      m.connection = { state: "connected", generation: 1 };
      m.getSnapshot.mockResolvedValueOnce(taskSnapshot(wg.path, { status: "new connection" }));
      await projectStore.refreshTaskSnapshot(wg.path);
    }
    old.resolve(taskSnapshot(wg.path, { status: "old connection" }));
    await pending;
    expect(projectStore.taskSnapshot(wg.path)?.status)
      .toBe(action === "reconnect" ? "new connection" : undefined);
  });

  it("rejects pre-Clean responses and applies paired Clean null", async () => {
    const wg = makeWorkgroup("room-1", []);
    await loadProjectWith([wg]);
    const old = deferred<TaskSnapshot>();
    m.getSnapshot.mockReturnValueOnce(old.promise);
    const pending = projectStore.refreshTaskSnapshot(wg.path);
    m.getSnapshot.mockResolvedValueOnce(
      taskSnapshot(wg.path, { taskTitle: "Clean", description: "", status: null }));
    await projectStore.refreshTaskSnapshot(wg.path);
    old.resolve(taskSnapshot(wg.path, { status: "before Clean" }));
    await pending;
    expect(projectStore.taskSnapshot(wg.path)?.description).toBe("");
    expect(projectStore.taskSnapshot(wg.path)?.taskTitle).toBe("Clean");
    expect(projectStore.taskSnapshot(wg.path)?.status).toBeNull();
  });

  it("preserves independent status over discovery and prunes removed rooms", async () => {
    const wg = makeWorkgroup("room-1", []);
    const snapshot = taskSnapshot(wg.path, { status: "latest" });
    m.getSnapshot.mockResolvedValue(snapshot);
    await loadProjectWith([wg]);
    m.discover.mockResolvedValueOnce(
      { workgroups: [{ ...wg, task: "first line only" }], agents: [], teams: [], loops: [] });
    await projectStore.reloadProject(PROJECT_PATH);
    expect(projectStore.taskSnapshot(wg.path)?.status).toBe("latest");
    m.discover.mockResolvedValueOnce({ workgroups: [], agents: [], teams: [], loops: [] });
    await projectStore.reloadProject(PROJECT_PATH);
    expect(projectStore.taskSnapshot(wg.path)).toBeUndefined();
  });

  it(
    "clears unverified status on errors, reports once, and rejects a different original root",
    async () => {
    const wg = makeWorkgroup("room-1", []);
    await loadProjectWith([wg]);
    const error = vi.spyOn(toastStore, "error");
    try {
    m.getSnapshot.mockRejectedValue(new Error("unreadable"));
    await projectStore.refreshTaskSnapshot(wg.path);
    await projectStore.refreshTaskSnapshot(wg.path);
    expect(projectStore.taskSnapshot(wg.path)).toBeUndefined();
    expect(error).toHaveBeenCalledTimes(1);
    m.getSnapshot.mockResolvedValueOnce(taskSnapshot(wg.path));
    await projectStore.refreshTaskSnapshot(wg.path);
    m.getSnapshot.mockResolvedValueOnce(taskSnapshot("C:/another/room"));
    await projectStore.refreshTaskSnapshot(wg.path);
    expect(projectStore.taskSnapshot(wg.path)).toBeUndefined();
    expect(error).toHaveBeenCalledTimes(2);
    } finally {
      error.mockRestore();
    }
  });

  it("shares concurrent loadProject calls for equivalent paths", async () => {
    await Promise.all([
      projectStore.loadProject("C:\\Users\\Maria\\Project\\"),
      projectStore.loadProject("c:/users/maria/project"),
      projectStore.loadProject("\\\\?\\C:\\Users\\Maria\\Project"),
    ]);

    expect(m.open).toHaveBeenCalledTimes(1);
    expect(m.discover).toHaveBeenCalledTimes(1);
    expect(projectStore.projects).toHaveLength(1);
    expect(projectStore.projects[0].path).toBe("C:\\Users\\Maria\\Project");
    expect(projectStore.projects[0].loops).toEqual([]);
  });

  it("records lastLoadError when a backend command rejects (empty-tree triage)", async () => {
    m.open.mockRejectedValueOnce("Path is not a directory: C:\\nope");

    await projectStore.loadProject("C:\\nope");

    expect(projectStore.projects).toHaveLength(0);
    expect(projectStore.lastLoadError).toBe("Path is not a directory: C:\\nope");
  });

  it("clears lastLoadError after a subsequent successful load", async () => {
    m.open.mockRejectedValueOnce("boom");
    await projectStore.loadProject("C:\\Users\\Maria\\Project");
    expect(projectStore.lastLoadError).toBe("boom");

    await projectStore.loadProject("C:\\Users\\Maria\\Project");
    expect(projectStore.projects).toHaveLength(1);
    expect(projectStore.lastLoadError).toBeNull();
  });

  it("records initState so an empty tree can be triaged", async () => {
    expect(projectStore.initState).toEqual({ attempted: false, pathCount: 0 });

    await projectStore.initFromSettings(["C:\\Users\\Maria\\Project"], null);

    expect(projectStore.initState).toEqual({ attempted: true, pathCount: 1 });
  });

  it("clear() resets the load diagnostics", async () => {
    m.open.mockRejectedValueOnce("boom");
    await projectStore.initFromSettings(["C:\\bad"], null);
    expect(projectStore.lastLoadError).toBe("boom");
    expect(projectStore.initState.attempted).toBe(true);

    projectStore.clear();

    expect(projectStore.lastLoadError).toBeNull();
    expect(projectStore.initState).toEqual({ attempted: false, pathCount: 0 });
  });

  // The get_settings resolution report drives conflict toasts, fail-
  // closed handling of a malformed report, and actionable active-load status.
  describe("initFromSettings resolution report", () => {
    const CONFLICT_ID_A = "a".repeat(64);
    const CONFLICT_ID_B = "b".repeat(64);

    function report(overrides: Partial<ProjectPathResolution> = {}): ProjectPathResolution {
      return {
        activeRegistrationCount: 0,
        archivedRegistrationCount: 0,
        issues: [],
        reconciliationError: null,
        ...overrides,
      };
    }

    function conflict(
      overrides: Partial<ProjectPathConflictIssue> = {}
    ): ProjectPathConflictIssue {
      return {
        kind: "conflict",
        id: CONFLICT_ID_A,
        source: "projectPaths",
        absoluteCandidate: "C:\\bundle\\alpha",
        instanceRelativeCandidate: "..\\alpha",
        absoluteResolvedPath: "C:\\abs\\alpha",
        instanceRelativeResolvedPath: "D:\\rel\\alpha",
        message: "backend message",
        ...overrides,
      };
    }

    beforeEach(() => {
      toastStore.clear();
    });

    afterEach(() => {
      toastStore.clear();
    });

    it(
      "surfaces one sticky error toast for a conflict-only startup and makes zero project calls",
      async () => {
      const errorSpy = vi.spyOn(toastStore, "error");

      await projectStore.initFromSettings([], null, [], report({
        activeRegistrationCount: 1,
        issues: [conflict()],
      }));

      expect(m.open).not.toHaveBeenCalled();
      expect(m.discover).not.toHaveBeenCalled();
      expect(projectStore.projects).toHaveLength(0);

      expect(errorSpy).toHaveBeenCalledTimes(1);
      const [message, opts] = errorSpy.mock.calls[0];
      expect(message).toContain("C:\\abs\\alpha");
      expect(message).toContain("D:\\rel\\alpha");
      expect(opts).toEqual({ durationMs: null });
      expect(toastStore.items).toHaveLength(1);
      expect(toastStore.items[0].kind).toBe("error");

      // Not misreported as pristine: the merged active count is retained, and an
      // actionable active blocking issue survives.
      expect(projectStore.initState).toEqual({ attempted: true, pathCount: 1 });
      expect(projectStore.lastLoadError).toContain("C:\\abs\\alpha");
    });

    it("opens and discovers only the selected project when a conflict coexists", async () => {
      const errorSpy = vi.spyOn(toastStore, "error");

      await projectStore.initFromSettings([PROJECT_PATH], null, [], report({
        activeRegistrationCount: 2,
        issues: [conflict()],
      }));

      expect(m.open).toHaveBeenCalledTimes(1);
      expect(m.open).toHaveBeenCalledWith(PROJECT_PATH);
      expect(m.discover).toHaveBeenCalledTimes(1);
      expect(projectStore.projects).toHaveLength(1);
      expect(errorSpy).toHaveBeenCalledTimes(1);
    });

    it("emits exactly one toast per conflict id across repeated initialization", async () => {
      const errorSpy = vi.spyOn(toastStore, "error");
      const snapshot = report({ activeRegistrationCount: 1, issues: [conflict()] });

      await projectStore.initFromSettings([], null, [], snapshot);
      await projectStore.initFromSettings([], null, [], snapshot);

      expect(errorSpy).toHaveBeenCalledTimes(1);
    });

    it("emits one toast per distinct conflict id", async () => {
      const errorSpy = vi.spyOn(toastStore, "error");

      await projectStore.initFromSettings([], null, [], report({
        activeRegistrationCount: 2,
        issues: [conflict({ id: CONFLICT_ID_A }), conflict({ id: CONFLICT_ID_B })],
      }));

      expect(errorSpy).toHaveBeenCalledTimes(2);
    });

    it(
      "escapes control and bidi characters in the toast without truncating printable path text",
      async () => {
      const errorSpy = vi.spyOn(toastStore, "error");
      const longTail = "verylongsegmentthatmustnotbetruncated";
      const rlo = String.fromCodePoint(0x202e);
      await projectStore.initFromSettings([], null, [], report({
        activeRegistrationCount: 1,
        issues: [
          conflict({
            // A newline (U+000A) and an RLO bidi override (U+202E) inside a POSIX
            // filename must be neutralised so they cannot forge another label.
            absoluteResolvedPath: `/tmp/a\nAbsolute path: /forged/${longTail}`,
            instanceRelativeResolvedPath: `/x/${rlo}evil`,
          }),
        ],
      }));

      const [message] = errorSpy.mock.calls[0];
      expect(message).toContain("\\u{000A}");
      expect(message).toContain("\\u{202E}");
      // The printable tail is preserved (never truncated) ...
      expect(message).toContain(longTail);
      // ... and the raw newline never produced a second real "Absolute path:" line.
      expect(message).not.toContain("\nAbsolute path: /forged");
    });

    it("retains an actionable lastLoadError for an active missing issue", async () => {
      await projectStore.initFromSettings([], null, [], report({
        activeRegistrationCount: 1,
        issues: [
          {
            kind: "missing",
            id: CONFLICT_ID_A,
            source: "projectPaths",
            absoluteCandidate: { present: true, value: "C:\\gone" },
            instanceRelativeCandidate: { present: false, value: null },
            absoluteResolvedPath: "C:\\gone",
            instanceRelativeResolvedPath: null,
            message: "This project directory could not be found.",
          },
        ],
      }));

      expect(projectStore.lastLoadError).toBe("This project directory could not be found.");
    });

    it("does not claim an active load failure for an archived-only issue", async () => {
      const errorSpy = vi.spyOn(toastStore, "error");

      await projectStore.initFromSettings([], null, [], report({
        archivedRegistrationCount: 1,
        issues: [conflict({ source: "archivedProjectPaths" })],
      }));

      // The archived conflict is still surfaced, but it is not an active blocker.
      expect(errorSpy).toHaveBeenCalledTimes(1);
      expect(projectStore.lastLoadError).toBeNull();
    });

    it("still loads the returned paths under the legacy absent-report fallback", async () => {
      await projectStore.initFromSettings([PROJECT_PATH], null, []);

      expect(m.open).toHaveBeenCalledWith(PROJECT_PATH);
      expect(projectStore.projects).toHaveLength(1);
      expect(projectStore.initState).toEqual({ attempted: true, pathCount: 1 });
    });

    it("fails closed on a present-but-malformed report, loading nothing", async () => {
      const errorLog = vi.spyOn(console, "error").mockImplementation(() => undefined);
      const badReports: unknown[] = [
        null,
        42,
        { activeRegistrationCount: -1, archivedRegistrationCount: 0,
          issues: [],
          reconciliationError: null
        },
        { activeRegistrationCount: 1.5, archivedRegistrationCount: 0,
          issues: [],
          reconciliationError: null
        },
        { activeRegistrationCount: 0, archivedRegistrationCount: 0,
          issues: [{ kind: "unknown", id: CONFLICT_ID_A, source: "projectPaths" }],
          reconciliationError: null
        },
        { activeRegistrationCount: 0, archivedRegistrationCount: 0,
          issues: [{ ...conflict(), id: "SHORT" }],
          reconciliationError: null
        },
        { activeRegistrationCount: 0, archivedRegistrationCount: 0,
          issues: [{ ...conflict(), id: "A".repeat(64) }],
          reconciliationError: null
        },
        { activeRegistrationCount: 0, archivedRegistrationCount: 0,
          issues: [{
            kind: "missing", id: CONFLICT_ID_A, source: "projectPaths",
            absoluteCandidate: { present: false, value: "not-null" },
            instanceRelativeCandidate: { present: false, value: null }, absoluteResolvedPath: null,
            instanceRelativeResolvedPath: null, message: "m"
          }],
          reconciliationError: null
        },
        { activeRegistrationCount: 0, archivedRegistrationCount: 0,
          issues: [{
            kind: "invalid", id: CONFLICT_ID_A, source: "projectPaths",
            absoluteCandidate: { present: true, value: Number.NaN },
            instanceRelativeCandidate: { present: false, value: null }, absoluteResolvedPath: null,
            instanceRelativeResolvedPath: null, reason: "r"
          }],
          reconciliationError: null
        },
        { activeRegistrationCount: 0, archivedRegistrationCount: 0,
          issues: [],
          reconciliationError: { stage: "read", message: "m", retryable: false }
        },
      ];

      try {
        for (const bad of badReports) {
          vi.clearAllMocks();
          projectStore.clear();
          await projectStore.initFromSettings([PROJECT_PATH], null, [], bad);

          expect(m.open, `report ${JSON.stringify(bad)}`).not.toHaveBeenCalled();
          expect(projectStore.projects).toHaveLength(0);
          expect(projectStore.lastLoadError).toContain("could not be read");
          expect(projectStore.initState).toEqual({ attempted: true, pathCount: 0 });
        }
      } finally {
        errorLog.mockRestore();
      }
    });
  });

  // Identity preservation. Object references drive ProjectPanel's
  // reference-keyed <For>s: every reference these methods preserve is a DOM row
  // NOT disposed/re-created (and a click over it NOT lost). The badge event
  // patch semantics (normalized-path match, set/clear) moved to
  // replicaVolatileStore — see replica-volatile.test.ts.
  describe("identity preservation", () => {
    const WG_1 = `${PROJECT_PATH}\\.ac\\wg-1-team`;
    const COORD_A = `${WG_1}\\__agent_coord-a`;
    const COORD_B = `${PROJECT_PATH}\\.ac\\wg-2-team\\__agent_coord-b`;
    // Event/task paths arrive with the session working_directory shape, which
    // can differ in slash/case from the discovery path on Windows.
    const WG_1_EVENT = "c:/users/maria/project/.ac/wg-1-team";

    function twoWorkgroups(coordAOverrides: Partial<AcAgentReplica> = {}): AcWorkgroup[] {
      return [
        makeWorkgroup("wg-1-team", [makeReplica(COORD_A, coordAOverrides)]),
        makeWorkgroup("wg-2-team", [makeReplica(COORD_B)]),
      ];
    }

    it("reloadProject with an identical snapshot keeps every object reference", async () => {
      await loadProjectWith(twoWorkgroups());
      const beforeProjects = projectStore.projects;
      const beforeProject = beforeProjects[0];

      // Fresh (deep-equal but reference-distinct) snapshot: the preserved refs
      // below must come from the merge, not from object reuse in the mock.
      m.discover.mockResolvedValueOnce({
        workgroups: twoWorkgroups(),
        agents: [],
        teams: [],
        loops: [],
      });
      await projectStore.reloadProject(PROJECT_PATH);

      expect(projectStore.projects).toBe(beforeProjects);
      expect(projectStore.projects[0]).toBe(beforeProject);
    });

    it("reloadProject re-creates only the changed entities, preserving siblings", async () => {
      await loadProjectWith(twoWorkgroups());
      const before = projectStore.projects[0];

      m.discover.mockResolvedValueOnce({
        workgroups: twoWorkgroups({ currentProfile: "B" }),
        agents: [],
        teams: [],
        loops: [],
      });
      await projectStore.reloadProject(PROJECT_PATH);

      const after = projectStore.projects[0];
      expect(after).not.toBe(before);
      expect(after.workgroups[0]).not.toBe(before.workgroups[0]);
      expect(findReplica(COORD_A)?.currentProfile).toBe("B");
      // The untouched sibling workgroup keeps its identity (its DOM survives).
      expect(after.workgroups[1]).toBe(before.workgroups[1]);
    });

    it(
      "a dedup-discarded duplicate load does NOT wipe live volatile overrides (review fix)",
      async () => {
      await loadProjectWith(twoWorkgroups());
      const before = projectStore.projects;
      // A live event lands after the initial load.
      replicaVolatileStore.setAutoClosedAt(COORD_A, "2026-06-19T18:05:00Z");

      // createAndLoad on the already-loaded project: discovery runs but the
      // inner dedup guard discards the snapshot — the store keeps the ORIGINAL
      // objects, so the newer live override must survive too.
      m.newProject.mockResolvedValueOnce({ path: PROJECT_PATH });
      m.discover.mockResolvedValueOnce({
        workgroups: twoWorkgroups(),
        agents: [],
        teams: [],
        loops: [],
      });
      await projectStore.createAndLoad(PROJECT_PATH);

      expect(projectStore.projects).toBe(before);
      expect(effectiveAutoClosedAt(findReplica(COORD_A)!)).toBe("2026-06-19T18:05:00Z");
    });

    it("updateWorkgroupTask normalizes an event's null taskTitle to undefined (no phantom diff vs the snapshot)", async () => {
      await loadProjectWith(twoWorkgroups());

      // The task event serializes taskTitle: null; the discovery snapshot OMITS
      // the field. Storing null would make the next reload's deepEqual see a
      // phantom change and re-create the row.
      projectStore.updateWorkgroupTask(WG_1_EVENT, "task body", null);
      const afterEvent = projectStore.projects;
      expect(afterEvent[0].workgroups[0].taskTitle).toBeUndefined();

      // A fresh deep-equal snapshot (taskTitle omitted, same task) is a no-op.
      m.discover.mockResolvedValueOnce({
        workgroups: [
          { ...makeWorkgroup("wg-1-team", [makeReplica(COORD_A)]), task: "task body" },
          makeWorkgroup("wg-2-team", [makeReplica(COORD_B)]),
        ],
        agents: [],
        teams: [],
        loops: [],
      });
      await projectStore.reloadProject(PROJECT_PATH);
      expect(projectStore.projects).toBe(afterEvent);

      // A repeat of the same event (null title again) is also a strict no-op.
      projectStore.updateWorkgroupTask(WG_1_EVENT, "task body", null);
      expect(projectStore.projects).toBe(afterEvent);
    });

    it("reloadProject supersedes volatile overrides with the fresh snapshot", async () => {
      await loadProjectWith(twoWorkgroups());
      replicaVolatileStore.setAutoClosedAt(COORD_A, "2026-06-19T18:05:00Z");
      expect(effectiveAutoClosedAt(findReplica(COORD_A)!)).toBe("2026-06-19T18:05:00Z");

      m.discover.mockResolvedValueOnce({
        workgroups: twoWorkgroups({ autoClosedAt: "2026-06-19T19:00:00Z" }),
        agents: [],
        teams: [],
        loops: [],
      });
      await projectStore.reloadProject(PROJECT_PATH);

      // Discovery wins on reload (the override is cleared), events re-patch after.
      expect(effectiveAutoClosedAt(findReplica(COORD_A)!)).toBe("2026-06-19T19:00:00Z");
    });

    it(
      "updateWorkgroupTask clones only the matched workgroup's chain, by normalized path",
      async () => {
      await loadProjectWith(twoWorkgroups());
      const before = projectStore.projects;

      projectStore.updateWorkgroupTask(WG_1_EVENT, "task body", "New title");

      const after = projectStore.projects;
      expect(after).not.toBe(before);
      expect(after[0].workgroups[0]).not.toBe(before[0].workgroups[0]);
      expect(after[0].workgroups[0].taskTitle).toBe("New title");
      // The matched workgroup's agents array and the sibling workgroup keep identity.
      expect(after[0].workgroups[0].agents).toBe(before[0].workgroups[0].agents);
      expect(after[0].workgroups[1]).toBe(before[0].workgroups[1]);
    });

    it("updateWorkgroupTask is a strict no-op on no match or no change", async () => {
      await loadProjectWith(twoWorkgroups());
      const before = projectStore.projects;

      projectStore.updateWorkgroupTask("C:\\elsewhere\\wg-9", "task", "Title");
      expect(projectStore.projects).toBe(before);

      projectStore.updateWorkgroupTask(WG_1_EVENT, "task body", "Same title");
      const mid = projectStore.projects;
      projectStore.updateWorkgroupTask(WG_1_EVENT, "task body", "Same title");
      expect(projectStore.projects).toBe(mid);
    });

    it("upsertLoop and removeLoop are strict no-ops for identical or unknown data", async () => {
      const loop: AcLoopSummary = {
        id: "standup",
        name: "Standup",
        enabled: false,
        expr: "0 9 * * 1-5",
        timezone: "local",
        targetKind: "workgroupCoordinator",
        workgroup: "wg-1-team",
        promptPreview: "preview",
        busyCoordinator: "skip",
        sessionStart: "fresh",
        path: `${PROJECT_PATH}\\.ac\\_loop_standup`,
        configPath: `${PROJECT_PATH}\\.ac\\_loop_standup\\config.toml`,
        lastCheckedAt: null,
        lastDueAt: null,
        lastDeliveredAt: null,
        lastResult: null,
        pendingDueAt: null,
        lastMissedClosedAt: null,
        nextDueAt: null,
      };
      await loadProjectWith(twoWorkgroups());

      projectStore.upsertLoop(PROJECT_PATH, loop);
      const withLoop = projectStore.projects;
      expect(withLoop[0].loops).toHaveLength(1);

      // Duplicate event with a deep-equal summary: identity untouched.
      projectStore.upsertLoop(PROJECT_PATH, { ...loop });
      expect(projectStore.projects).toBe(withLoop);

      // Unknown loop id: identity untouched.
      projectStore.removeLoop(PROJECT_PATH, "nope");
      expect(projectStore.projects).toBe(withLoop);

      projectStore.removeLoop(PROJECT_PATH, "standup");
      expect(projectStore.projects[0].loops).toHaveLength(0);
    });
  });

  // Project removal routes through the dedicated disk-authoritative
  // remove_project command, NOT a whole-object settings save (which under
  // Design S preserves the on-disk list and would no longer remove anything).
  describe("New Project outcome (#5228)", () => {
    it("pickAndCheck asks the picker for the New Project title", async () => {
      const before = projectStore.newProjectOutcome.seq;
      m.pickFolder.mockResolvedValueOnce(null);

      const result = await projectStore.pickAndCheck();

      expect(m.pickFolder).toHaveBeenCalledTimes(1);
      expect(m.pickFolder).toHaveBeenCalledWith(undefined, "Select a folder for your project");
      expect(result).toEqual({ picked: null, hasWorkspace: false, loadError: null });
      expect(projectStore.newProjectOutcome)
        .toEqual({ seq: before + 1, path: null, created: false });
    });

    it(
      "pickAndCheck on a folder with a workspace records a loaded, not created, project",
      async () => {
      const before = projectStore.newProjectOutcome.seq;
      m.pickFolder.mockResolvedValueOnce(PROJECT_PATH);
      m.checkPath.mockResolvedValueOnce(true);

      await projectStore.pickAndCheck();

      expect(projectStore.newProjectOutcome).toEqual({
        seq: before + 1, path: normalizeProjectPathForCompare(PROJECT_PATH), created: false,
      });
    });

    it("pickAndCheck reports the load error of an existing workspace (#5339)", async () => {
      m.pickFolder.mockResolvedValueOnce(PROJECT_PATH);
      m.checkPath.mockResolvedValueOnce(true);
      m.open.mockRejectedValueOnce("dup error");

      const result = await projectStore.pickAndCheck();

      expect(result).toEqual({ picked: PROJECT_PATH, hasWorkspace: true, loadError: "dup error" });
    });

    it("createAndLoad success records a created project", async () => {
      const before = projectStore.newProjectOutcome.seq;
      m.newProject.mockResolvedValueOnce({ path: PROJECT_PATH });

      await projectStore.createAndLoad(PROJECT_PATH);

      expect(projectStore.newProjectOutcome).toEqual({
        seq: before + 1, path: normalizeProjectPathForCompare(PROJECT_PATH), created: true,
      });
    });

    it("createAndLoad failure records nothing", async () => {
      const before = projectStore.newProjectOutcome.seq;
      m.newProject.mockRejectedValueOnce(new Error("boom"));

      await expect(projectStore.createAndLoad(PROJECT_PATH)).rejects.toThrow("boom");

      expect(projectStore.newProjectOutcome.seq).toBe(before);
    });
  });

  describe("removeProject", () => {
    it("routes removal through remove_project and never whole-object saves", async () => {
      await loadProjectWith([]);
      expect(projectStore.projects).toHaveLength(1);
      m.removeProject.mockResolvedValueOnce(undefined);

      await projectStore.removeProject(PROJECT_PATH);

      // In-memory row is gone...
      expect(projectStore.projects).toHaveLength(0);
      // ...persisted via the dedicated command with the raw absolute path...
      expect(m.removeProject).toHaveBeenCalledTimes(1);
      expect(m.removeProject).toHaveBeenCalledWith(PROJECT_PATH);
      // ...and NEVER via a whole-object settings save (the retired clobber path).
      expect(m.updateSettings).not.toHaveBeenCalled();
    });

    it("still calls remove_project for a path not in the store (backend no-op)", async () => {
      m.removeProject.mockResolvedValueOnce(undefined);

      await projectStore.removeProject("C:\\not\\loaded");

      expect(m.removeProject).toHaveBeenCalledWith("C:\\not\\loaded");
      expect(m.updateSettings).not.toHaveBeenCalled();
    });
  });
});

describe("project diagnostic operation controls with real gate/FakeTransport", () => {
  let fake: FakeTransport;
  let restore: () => void;
  const records = () => fake.callsFor("append_rail_diagnostic")
    .map(call => call.args.record as RailDiagnosticRecord);
  beforeEach(() => {
    projectStore.clear(); vi.clearAllMocks();
    m.connection = { state: "connected", generation: 0 };
    m.getConnection.mockImplementation(() => m.connection);
    m.open.mockResolvedValue({ path: PROJECT_PATH });
    m.discover.mockResolvedValue({ workgroups: [], agents: [], teams: [], loops: [] });
    fake = new FakeTransport(); fake.resolve("append_rail_diagnostic", null);
    restore = __setTransportForTests(fake); setLogLevel("debug");
  });
  afterEach(() => { setLogLevel("info"); projectStore.clear(); restore(); vi.restoreAllMocks(); });

  it("bounds a batch to two lines independent of room count and direct snapshot early outcomes to pairs", async () => {
    const rooms = Array.from({ length: 5 }, (_, index) => makeWorkgroup(`room-${index}`, []));
    m.getSnapshot.mockImplementation((path: string) => Promise.resolve(taskSnapshot(path)));
    await loadProjectWith(rooms); await Promise.resolve(); await Promise.resolve();
    fake.clearCalls();
    projectStore.refreshTaskSnapshots();
    expect(records()).toHaveLength(1);
    await vi.waitFor(() => expect(records()).toHaveLength(2));
    expect(records().map(record => record.event)).toEqual(["snapshots-start", "snapshots-end"]);
    expect(records()[1]).toMatchObject(
      { count: 5, changedCount: 5, outcome: "applied", operationId: records()[0].operationId });
    fake.clearCalls();
    await projectStore.refreshTaskSnapshot("UNLOADED PRIVATE ROOM");
    expect(records().map(record => record.event)).toEqual(["snapshot-start", "snapshot-end"]);
    expect(records()[1].outcome).toBe("unloaded");
    fake.clearCalls(); m.connection.state = "disconnected";
    await projectStore.refreshTaskSnapshot(rooms[0].path);
    expect(records()[1].outcome).toBe("disconnected");
    expect(JSON.stringify(records())).not.toMatch(/Maria|PRIVATE|room-/);
  });

  it("correlates coalesced reload/discover attempts, discarded result, applied/no-op, task/loop and purges only removed projects", async () => {
    await loadProjectWith([]); await Promise.resolve(); await Promise.resolve();
    const original = railEntity(PROJECT_PATH).projectId;
    fake.clearCalls();
    const pending = deferred<
      { workgroups: AcWorkgroup[]; agents: never[]; teams: never[]; loops: never[] }>();
    m.discover.mockReturnValueOnce(pending.promise);
    const first = projectStore.reloadProject(PROJECT_PATH);
    const queued = projectStore.reloadProject(PROJECT_PATH);
    expect(records().filter(record => record.event === "reload-start")).toHaveLength(2);
    expect(records().find(record => record.event === "reload-end")?.outcome).toBe("queued");
    pending.resolve({ workgroups: [], agents: [], teams: [], loops: [] });
    await first; await queued; await Promise.resolve();
    const attempts = records().filter(record => record.event === "discover-end");
    expect(attempts.map(record => record.outcome)).toEqual(["discarded", "unchanged"]);
    const starts = records().filter(record => record.event.endsWith("-start"));
    expect(new Set(starts.map(record => record.operationId)).size).toBe(starts.length);
    expect(railEntity(PROJECT_PATH).projectId).toBe(original);
    fake.clearCalls();
    projectStore.updateWorkgroupTask("missing-secret", "PRIVATE TASK", "PRIVATE TITLE");
    projectStore.removeLoop(PROJECT_PATH, "PRIVATE LOOP");
    expect(records().map(record => record.event))
      .toEqual(["task-start", "task-end", "loop-start", "loop-end"]);
    expect(records().filter(record => record.event.endsWith("-end"))
      .every(record => record.outcome === "unchanged")).toBe(true);
    expect(JSON.stringify(records())).not.toMatch(/PRIVATE|Maria|missing-secret/);
    await projectStore.removeProject(PROJECT_PATH);
    expect(railEntity(PROJECT_PATH).projectId).toBeUndefined();
  });

  it("pairs applied/error/unloaded reloads and preserves survivor identity across archive/remove/clear", async () => {
    const room = makeWorkgroup("room-1", []);
    m.getSnapshot.mockImplementation((path: string) => Promise.resolve(taskSnapshot(path)));
    await loadProjectWith([]); await Promise.resolve(); await Promise.resolve();
    const projectId = railEntity(PROJECT_PATH).projectId;
    fake.clearCalls();
    m.discover.mockResolvedValueOnce({ workgroups: [room], agents: [], teams: [], loops: [] });
    await projectStore.reloadProject(PROJECT_PATH.replaceAll("\\", "/"));
    expect(records().find(record => record.event === "discover-end")?.outcome).toBe("applied");
    expect(records().find(record => record.event === "reload-start")?.projectId).toBe(projectId);
    expect(railEntity(PROJECT_PATH).projectId).toBe(projectId);
    await vi.waitFor(() =>
      expect(records().some(record => record.event === "snapshots-end")).toBe(true));
    fake.clearCalls();
    projectStore.updateWorkgroupTask(room.path, "PRIVATE task", "PRIVATE title");
    expect(records().map(record => record.event)).toEqual(["task-start", "task-end"]);
    expect(records()[1].outcome).toBe("applied");
    const loop: AcLoopSummary = {
      id: "standup",
      name: "Standup",
      enabled: false,
      expr: "0 9 * * 1-5",
      timezone: "local",
      targetKind: "workgroupCoordinator",
      workgroup: "wg-1-team",
      promptPreview: "preview",
      busyCoordinator: "skip",
      sessionStart: "fresh",
      path: `${PROJECT_PATH}\\.ac\\_loop_standup`,
      configPath: `${PROJECT_PATH}\\.ac\\_loop_standup\\config.toml`,
      lastCheckedAt: null,
      lastDueAt: null,
      lastDeliveredAt: null,
      lastResult: null,
      pendingDueAt: null,
      lastMissedClosedAt: null,
      nextDueAt: null,
    };
    fake.clearCalls();
    projectStore.upsertLoop(PROJECT_PATH, loop);
    projectStore.upsertLoop(PROJECT_PATH, { ...loop });
    projectStore.removeLoop(PROJECT_PATH, loop.id);
    expect(records().filter(record => record.event === "loop-end").map(record => record.outcome))
      .toEqual(["applied", "unchanged", "applied"]);
    expect(records()).toHaveLength(6);
    fake.clearCalls();
    const log = vi.spyOn(console, "error").mockImplementation(() => {});
    m.discover.mockRejectedValueOnce(Error("PRIVATE failure"));
    await projectStore.reloadProject(PROJECT_PATH);
    expect(records().map(record => record.event))
      .toEqual(["reload-start", "discover-start", "discover-end", "reload-end"]);
    expect(records().filter(record => record.event.endsWith("-end"))
      .every(record => record.outcome === "error")).toBe(true);
    log.mockRestore();
    fake.clearCalls();
    await projectStore.reloadProject("PRIVATE unloaded");
    expect(records().filter(record => record.event.endsWith("-end")).map(record => record.outcome))
      .toEqual(["unloaded", "unloaded"]);
    const survivor = "C:/PRIVATE/survivor";
    m.open.mockResolvedValueOnce({ path: survivor });
    await projectStore.loadProject(survivor); await Promise.resolve(); await Promise.resolve();
    const survivorId = railEntity(survivor).projectId;
    expect(survivorId).toBeTypeOf("number");
    await projectStore.archiveProject(PROJECT_PATH);
    expect(railEntity(PROJECT_PATH).projectId).toBeUndefined();
    expect(railEntity(survivor).projectId).toBe(survivorId);
    await projectStore.removeProject(PROJECT_PATH);
    expect(railEntity(survivor).projectId).toBe(survivorId);
    expect(JSON.stringify(records())).not.toMatch(/PRIVATE|Maria|room-/);
    projectStore.clear();
    expect(railEntity(survivor).projectId).toBeUndefined();
  });

  it(
    "reports stale and error snapshot settlement without changing recovery; Info emits nothing",
    async () => {
    const room = makeWorkgroup("room-1", []);
    m.getSnapshot.mockResolvedValue(taskSnapshot(room.path));
    await loadProjectWith([room]); await Promise.resolve(); await Promise.resolve();
    fake.clearCalls();
    const pending = deferred<TaskSnapshot>(); m.getSnapshot.mockReturnValueOnce(pending.promise);
    const request = projectStore.refreshTaskSnapshot(room.path);
    projectStore.invalidateTaskSnapshots(); pending.resolve(taskSnapshot(room.path)); await request;
    expect(records()[1].outcome).toBe("stale");
    fake.clearCalls(); m.getSnapshot.mockRejectedValueOnce(Error("PRIVATE failure"));
    await projectStore.refreshTaskSnapshot(room.path);
    expect(records()[1].outcome).toBe("error");
    setLogLevel("info"); fake.clearCalls();
    projectStore.refreshTaskSnapshots(); await Promise.resolve(); await Promise.resolve();
    expect(records()).toHaveLength(0);
  });
});
