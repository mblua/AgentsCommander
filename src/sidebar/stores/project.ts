import { batch, createSignal, untrack } from "solid-js";
import { emitRailDiagnostic, railToken, railEntity, reconcileRailProjects, type RailFields } from "../rail-diagnostics";
import type {
  TaskSnapshot,
  AcWorkgroup,
  AcDiscoveryResult,
  AcLoopSummary,
  ProjectArchiveChanged,
  ProjectPathConflictIssue,
  ProjectPathIssue,
  ProjectPathIssueSource,
  ProjectPathReconciliationError,
  ProjectPathResolution,
  RawJsonFieldState,
  RawStringFieldState,
} from "../../shared/types";
import { ProjectAPI, AgentCreatorAPI, TaskAPI, getTransportConnectionState } from "../../shared/ipc";
import { toastStore } from "../../shared/stores/toasts";
import {
  findLoadedProjectPathForRefresh,
  normalizeProjectPathForCompare,
} from "./project-refresh";
import { deepEqual, mergeDiscoveryResult } from "./project-merge";
// Baseline cycle break (2026-08-12 plan amendment): the ProjectState
// interface moved to ./project-merge; the type-only import below creates the
// local binding used at createSignal<ProjectState[]> and the re-export keeps
// every existing consumer compiling.
import type { ProjectState } from "./project-merge";
export type { ProjectState };
import { replicaVolatileStore } from "./replica-volatile";

const [projects, setProjectsSignal] = createSignal<ProjectState[]>([]);
function setProjects(value: ProjectState[] | ((previous: ProjectState[]) => ProjectState[])): ProjectState[] {
  return setProjectsSignal(previous => {
    const result = typeof value === "function" ? value(previous) : value;
    untrack(() => reconcileRailProjects(result.map(project => project.path)));
    return result;
  });
}

type Operation = { id?: number; start: number; fields: RailFields };
function startOperation(event: "reload-start" | "discover-start" | "snapshot-start" | "snapshots-start" | "task-start" | "loop-start", path?: string, count?: number): Operation {
  const canonical = path ? findLoadedProjectPathForRefresh(projects(), path) : undefined;
  const operation = { id: railToken(), start: performance.now(), fields: canonical ? railEntity(canonical) : {} };
  emitRailDiagnostic("store", event, { ...operation.fields, operationId: operation.id, count });
  return operation;
}
function endOperation(operation: Operation, event: "reload-end" | "discover-end" | "snapshot-end" | "snapshots-end" | "task-end" | "loop-end", outcome: RailFields["outcome"], changedCount?: number, count?: number): void {
  emitRailDiagnostic("store", event, { ...operation.fields, operationId: operation.id, outcome, changedCount, count,
    durationMs: Math.max(0, performance.now() - operation.start) });
}
const [archivedPaths, setArchivedPaths] = createSignal<string[]>([]);
const [loading, setLoading] = createSignal(false);
const [lastLoadError, setLastLoadError] = createSignal<string | null>(null);
const [initState, setInitState] = createSignal<{ attempted: boolean; pathCount: number }>({
  attempted: false,
  pathCount: 0,
});
const inFlightLoads = new Map<string, Promise<string | null>>();
const inFlightReloads = new Map<string, Promise<void>>();
const archiveChangeTails = new Map<string, Promise<void>>();
const queuedReloads = new Set<string>();
// Conflict IDs already surfaced as a sticky toast. Retained across
// repeated initFromSettings runs (reconnects, remounts) so one conflict yields
// exactly one toast; cleared by the store's reset lifecycle (clear()).
const seenConflictIds = new Set<string>();
let loadingCount = 0;

// Room snapshots remain independent of discovery descriptors and first lines.
const [taskSnapshots, setTaskSnapshots] = createSignal<Map<string, TaskSnapshot>>(new Map());
const taskRequests = new Map<string, number>();
const taskErrors = new Set<string>();
let taskGeneration = 0;
let nextTaskRequest = 0;

export const NEW_PROJECT_PICKER_TITLE = "Select a folder for your project";
/** #5228 - last New Project result; `seq` grows on every result. */
export type NewProjectOutcome = { seq: number; path: string | null; created: boolean };
const [newProjectOutcome, setNewProjectOutcome] =
  createSignal<NewProjectOutcome>({ seq: 0, path: null, created: false });
const noteNewProject = (path: string | null, created: boolean) =>
  setNewProjectOutcome((o) => ({ seq: o.seq + 1, path, created }));

function loadedTaskRooms(): Map<string, string> {
  return new Map(projects().flatMap(project => project.workgroups.map(wg =>
    [normalizePath(wg.path), wg.path] as const)));
}

function pruneTaskSnapshots(): void {
  const rooms = loadedTaskRooms();
  for (const key of taskRequests.keys()) {
    if (!rooms.has(key)) { taskRequests.delete(key); taskErrors.delete(key); }
  }
  setTaskSnapshots(prev => new Map([...prev].filter(([key]) => rooms.has(key))));
}

type SnapshotAggregate = { changedCount: number; outcome: NonNullable<RailFields["outcome"]> };
function refreshTaskSnapshot(path: string): Promise<void> { return refreshTaskSnapshotAttempt(path); }
async function refreshTaskSnapshotAttempt(path: string, aggregate?: SnapshotAggregate): Promise<void> {
  const operation = aggregate ? undefined : startOperation("snapshot-start");
  let outcome: NonNullable<RailFields["outcome"]> = "unchanged";
  try {
  const key = normalizePath(path);
  const root = loadedTaskRooms().get(key);
  if (!root) { outcome = "unloaded"; return; }
  const generation = taskGeneration;
  const connection = getTransportConnectionState();
  if (connection.state !== "connected") { outcome = "disconnected"; return; }
  const request = ++nextTaskRequest;
  taskRequests.set(key, request);
  setTaskSnapshots(prev => { const next = new Map(prev); next.delete(key); return next; });
  const current = () => {
    if (generation !== taskGeneration || taskRequests.get(key) !== request ||
      !loadedTaskRooms().has(key)) return false;
    const now = getTransportConnectionState();
    return now.state === "connected" && now.generation === connection.generation;
  };
  try {
    const snapshot = await TaskAPI.getSnapshotAt(root);
    if (!current()) { outcome = "stale"; return; }
    if (normalizePath(snapshot.workgroupRoot) !== key) throw new Error("Task snapshot room mismatch");
    taskErrors.delete(key);
    setTaskSnapshots(prev => new Map(prev).set(key, snapshot));
    outcome = "applied";
  } catch (error) {
    if (!current()) { outcome = "stale"; return; }
    outcome = "error";
    if (taskErrors.has(key)) return;
    taskErrors.add(key);
    toastStore.error(`Could not read room task: ${String(error)}`);
  }
  } finally {
    if (operation) endOperation(operation, "snapshot-end", outcome, outcome === "applied" ? 1 : 0);
    if (aggregate) foldSnapshotOutcome(aggregate, outcome);
  }
}

function foldSnapshotOutcome(
  aggregate: SnapshotAggregate, outcome: NonNullable<RailFields["outcome"]>,
): void {
  if (outcome === "applied") aggregate.changedCount++;
  const rank = (value: string) => {
    if (value === "error") return 3;
    if (value === "stale") return 2;
    if (value === "applied") return 1;
    return 0;
  };
  if (rank(outcome) > rank(aggregate.outcome)) aggregate.outcome = outcome;
}

function refreshTaskSnapshots(): void {
  pruneTaskSnapshots();
  const paths = [...loadedTaskRooms().values()];
  const operation = startOperation("snapshots-start", undefined, paths.length);
  const aggregate: SnapshotAggregate = { changedCount: 0, outcome: "unchanged" };
  const pending = paths.map(path => refreshTaskSnapshotAttempt(path, aggregate));
  void Promise.allSettled(pending).then(() => endOperation(operation, "snapshots-end", aggregate.outcome, aggregate.changedCount, paths.length));
}

function invalidateTaskSnapshots(): void {
  taskGeneration++;
  taskRequests.clear();
  setTaskSnapshots(new Map());
}

function normalizePath(p: string): string {
  return normalizeProjectPathForCompare(p);
}

function workgroupReplicaPaths(source: { workgroups: AcWorkgroup[] }): string[] {
  return source.workgroups.flatMap((wg) => wg.agents.map((agent) => agent.path));
}

function hasArchivedPath(key: string): boolean {
  return archivedPaths().some((p) => normalizePath(p) === key);
}

function hasLoadedProject(key: string): boolean {
  return projects().some((p) => normalizePath(p.path) === key);
}

async function runSerializedArchiveChange(
  key: string,
  task: () => Promise<void> | void
): Promise<void> {
  const previous = archiveChangeTails.get(key) ?? Promise.resolve();
  const next = previous.catch(() => undefined).then(task);
  archiveChangeTails.set(key, next);
  try {
    await next;
  } finally {
    if (archiveChangeTails.get(key) === next) {
      archiveChangeTails.delete(key);
    }
  }
}

async function discoverAndAppendIfCurrent(path: string, key: string): Promise<void> {
  const operation = startOperation("discover-start", path);
  let outcome: RailFields["outcome"] = "error";
  try {
  const result = await ProjectAPI.discover(path);
  if (hasArchivedPath(key)) { outcome = "discarded"; return; }
  const previous = projects();
  appendDiscoveredProject(path, result);
  outcome = projects() === previous ? "unchanged" : "applied";
  } finally { endOperation(operation, "discover-end", outcome); }
}

function appendDiscoveredProject(regPath: string, result: AcDiscoveryResult) {
  const folderName = regPath.replaceAll("\\", "/").split("/").pop() ?? "unknown";
  const normalizedReg = normalizePath(regPath);
  batch(() => {
    let appended = false;
    setProjects((prev) => {
      if (prev.some((p) => normalizePath(p.path) === normalizedReg)) return prev;
      appended = true;
      return [
        ...prev,
        {
          path: regPath,
          folderName,
          workgroups: result.workgroups,
          agents: result.agents,
          teams: result.teams,
          loops: result.loops,
          contextTemplateUpdates: result.contextTemplateUpdates,
        },
      ];
    });
    if (appended) {
      replicaVolatileStore.clearForPaths(workgroupReplicaPaths(result));
      refreshTaskSnapshots();
    }
  });
}

function formatLoadError(e: unknown): string {
  if (typeof e === "string") return e;
  if (e instanceof Error) return e.message;
  try {
    return JSON.stringify(e);
  } catch {
    return String(e);
  }
}

// ── Resolution report: runtime validation + conflict presentation ──────

const INVALID_REPORT_MESSAGE =
  "The project list could not be read from settings (unexpected response). " +
  "No projects were loaded. Restart AgentsCommander or check your settings file.";

const ISSUE_ID_HEX = /^[0-9a-f]{64}$/;
const ISSUE_SOURCES: ReadonlySet<string> = new Set<ProjectPathIssueSource>([
  "projectPath",
  "projectPaths",
  "archivedProjectPaths",
]);

type ReportValidation =
  | { status: "absent" }
  | { status: "invalid" }
  | { status: "valid"; report: ProjectPathResolution };

function isPlainObject(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function isSafeCount(value: unknown): value is number {
  return typeof value === "number" && Number.isSafeInteger(value) && value >= 0;
}

function isNullableString(value: unknown): value is string | null {
  return value === null || typeof value === "string";
}

/**
 * Iteratively validate an arbitrary value as a finite JsonValue. An explicit
 * work stack plus a visited set keep it cycle-safe for hostile/cyclic test
 * doubles and free of recursive call-stack trust: a cycle or shared reference
 * (never present in a real serialized backend response) fails closed rather
 * than looping or overflowing, and any non-finite number is rejected.
 */
function isJsonValue(root: unknown): boolean {
  const stack: unknown[] = [root];
  const seen = new Set<object>();
  while (stack.length > 0) {
    if (!visitJsonNode(stack.pop(), stack, seen)) return false;
  }
  return true;
}

/** Check one node of isJsonValue's walk, queueing a container's children. */
function visitJsonNode(value: unknown, stack: unknown[], seen: Set<object>): boolean {
  if (value === null) return true;
  const kind = typeof value;
  if (kind === "string" || kind === "boolean") return true;
  if (kind === "number") return Number.isFinite(value);
  if (Array.isArray(value)) return pushJsonChildren(value, () => value as unknown[], stack, seen);
  if (isPlainObject(value)) {
    return pushJsonChildren(value, () => Object.keys(value).map((key) => value[key]), stack, seen);
  }
  return false; // undefined, function, symbol, bigint, non-plain object
}

// Children are read only after the `seen` check, so a repeated container's
// getters or proxy traps never run twice.
function pushJsonChildren(
  container: object,
  readChildren: () => unknown[],
  stack: unknown[],
  seen: Set<object>,
): boolean {
  if (seen.has(container)) return false;
  seen.add(container);
  for (const item of readChildren()) stack.push(item);
  return true;
}

function isRawStringFieldState(value: unknown): value is RawStringFieldState {
  if (!isPlainObject(value)) return false;
  if (typeof value.present !== "boolean") return false;
  if (value.present === false) return value.value === null;
  return isNullableString(value.value);
}

function isRawJsonFieldState(value: unknown): value is RawJsonFieldState {
  if (!isPlainObject(value)) return false;
  if (typeof value.present !== "boolean") return false;
  if (value.present === false) return value.value === null;
  return isJsonValue(value.value);
}

function isValidIssueHead(issue: Record<string, unknown>): boolean {
  if (typeof issue.id !== "string" || !ISSUE_ID_HEX.test(issue.id)) return false;
  if (typeof issue.source !== "string" || !ISSUE_SOURCES.has(issue.source)) return false;
  if (issue.index !== undefined && !isSafeCount(issue.index)) return false;
  return true;
}

function isValidIssue(value: unknown): value is ProjectPathIssue {
  if (!isPlainObject(value)) return false;
  if (!isValidIssueHead(value)) return false;
  switch (value.kind) {
    case "conflict":
      return (
        typeof value.absoluteCandidate === "string" &&
        typeof value.instanceRelativeCandidate === "string" &&
        typeof value.absoluteResolvedPath === "string" &&
        typeof value.instanceRelativeResolvedPath === "string" &&
        typeof value.message === "string"
      );
    case "missing":
      return (
        isRawStringFieldState(value.absoluteCandidate) &&
        isRawStringFieldState(value.instanceRelativeCandidate) &&
        isNullableString(value.absoluteResolvedPath) &&
        isNullableString(value.instanceRelativeResolvedPath) &&
        typeof value.message === "string"
      );
    case "invalid":
      return (
        isRawJsonFieldState(value.absoluteCandidate) &&
        isRawJsonFieldState(value.instanceRelativeCandidate) &&
        isNullableString(value.absoluteResolvedPath) &&
        isNullableString(value.instanceRelativeResolvedPath) &&
        typeof value.reason === "string"
      );
    default:
      return false; // unknown discriminant
  }
}

function isReconciliationError(
  value: unknown
): value is ProjectPathReconciliationError {
  if (!isPlainObject(value)) return false;
  if (value.stage !== "read" && value.stage !== "write") return false;
  if (typeof value.message !== "string") return false;
  return value.retryable === true;
}

/**
 * Total validator/normalizer for the transport-untrusted resolution report. An
 * absent/undefined report is the sole legacy fallback; anything present but
 * malformed fails closed so no returned project path is trusted. Returns a
 * freshly built, fully validated report — never the raw transport object.
 */
function validateProjectPathResolution(report: unknown): ReportValidation {
  if (report === undefined) return { status: "absent" };
  if (!isPlainObject(report)) return { status: "invalid" };
  if (!isSafeCount(report.activeRegistrationCount)) return { status: "invalid" };
  if (!isSafeCount(report.archivedRegistrationCount)) return { status: "invalid" };

  let reconciliationError: ProjectPathReconciliationError | null = null;
  const rawError = report.reconciliationError;
  if (rawError !== null) {
    if (!isReconciliationError(rawError)) return { status: "invalid" };
    reconciliationError = rawError;
  }

  const rawIssues = report.issues;
  if (!Array.isArray(rawIssues)) return { status: "invalid" };
  const issues: ProjectPathIssue[] = [];
  for (const candidate of rawIssues as unknown[]) {
    if (!isValidIssue(candidate)) return { status: "invalid" };
    issues.push(candidate);
  }

  return {
    status: "valid",
    report: {
      activeRegistrationCount: report.activeRegistrationCount,
      archivedRegistrationCount: report.archivedRegistrationCount,
      issues,
      reconciliationError,
    },
  };
}

function isActiveIssueSource(source: ProjectPathIssueSource): boolean {
  return source === "projectPath" || source === "projectPaths";
}

/**
 * Escape C0/C1 controls and bidi override/isolate marks to visible `\u{…}`
 * sequences without truncating printable text, iterating by code point so
 * astral characters survive intact. A hostile POSIX filename containing a
 * newline or a bidi marker therefore cannot forge a second label line.
 */
function escapeControlAndBidi(text: string): string {
  let out = "";
  for (const ch of text) {
    const cp = ch.codePointAt(0) ?? 0;
    const escape =
      cp <= 0x1f ||
      cp === 0x7f ||
      (cp >= 0x80 && cp <= 0x9f) ||
      cp === 0x061c ||
      cp === 0x200e ||
      cp === 0x200f ||
      (cp >= 0x202a && cp <= 0x202e) ||
      (cp >= 0x2066 && cp <= 0x2069);
    out += escape
      ? String.raw`\u{${cp.toString(16).toUpperCase().padStart(4, "0")}}`
      : ch;
  }
  return out;
}

/** Build the sticky conflict notice: both resolved paths, control/bidi-escaped,
 *  on their own labelled lines (rendered pre-wrap by the existing ToastHost). */
function formatConflictMessage(issue: ProjectPathConflictIssue): string {
  const absolute = escapeControlAndBidi(issue.absoluteResolvedPath);
  const relative = escapeControlAndBidi(issue.instanceRelativeResolvedPath);
  return (
    "Project path conflict: two saved locations resolve to different directories, " +
    "so this project was not loaded.\n" +
    `Absolute path: ${absolute}\n` +
    `Instance-relative path: ${relative}`
  );
}

/** Actionable text retained in lastLoadError for a blocking active issue. */
function issueBlockingText(issue: ProjectPathIssue): string {
  switch (issue.kind) {
    case "conflict":
      return formatConflictMessage(issue);
    case "missing":
      return issue.message;
    case "invalid":
      return issue.reason;
  }
}

export const projectStore = {
  get newProjectOutcome() { return newProjectOutcome(); },
  taskSnapshot(path: string) { return taskSnapshots().get(normalizePath(path)); },
  refreshTaskSnapshot,
  refreshTaskSnapshots,
  invalidateTaskSnapshots,
  get projects() {
    return projects();
  },

  get current() {
    return projects()[0] ?? null;
  },

  get archivedPaths() {
    return archivedPaths();
  },

  get isLoading() {
    return loading();
  },

  get lastLoadError() {
    return lastLoadError();
  },

  get initState() {
    return initState();
  },

  async loadProject(path: string): Promise<string | null> {
    const normalized = normalizePath(path);
    if (projects().some((p) => normalizePath(p.path) === normalized)) return null;
    const existing = inFlightLoads.get(normalized);
    if (existing) return existing;

    const promise = (async () => {
      loadingCount++;
      setLoading(true);
      try {
        const reg = await ProjectAPI.open(path);
        const normalizedReg = normalizePath(reg.path);
        await runSerializedArchiveChange(normalizedReg, () =>
          discoverAndAppendIfCurrent(reg.path, normalizedReg)
        );
        setLastLoadError(null);
        return null;
      } catch (e) {
        console.error("Failed to load project:", e);
        const message = formatLoadError(e);
        setLastLoadError(message);
        return message;
      } finally {
        loadingCount--;
        if (loadingCount === 0) setLoading(false);
        inFlightLoads.delete(normalized);
      }
    })();
    inFlightLoads.set(normalized, promise);
    return promise;
  },

  async initFromSettings(
    projectPaths: string[],
    legacyPath: string | null,
    archivedProjectPaths: string[] = [],
    // The transport-untrusted resolution report. Absent/undefined is the
    // sole legacy fallback; a present-but-malformed report fails closed.
    report?: unknown
  ) {
    invalidateTaskSnapshots();
    refreshTaskSnapshots();
    setArchivedPaths((prev) => {
      const keys = new Set(prev.map(normalizePath));
      return [...prev, ...archivedProjectPaths.filter((p) => !keys.has(normalizePath(p)))];
    });

    const validation = validateProjectPathResolution(report);

    if (validation.status === "invalid") {
      // Fail closed: a malformed report means the returned paths are not
      // trustworthy either. Load nothing, keep an actionable status, and log a
      // single diagnostic without echoing raw candidates.
      console.error(
        "[project] Ignoring malformed project-path resolution report; loading no projects."
      );
      batch(() => {
        setLastLoadError(INVALID_REPORT_MESSAGE);
        setInitState({ attempted: true, pathCount: 0 });
      });
      return;
    }

    const paths = [...projectPaths];
    if (legacyPath && !paths.some((p) => normalizePath(p) === normalizePath(legacyPath))) {
      paths.push(legacyPath);
    }

    if (validation.status === "absent") {
      // Legacy/mixed-version fallback: treat the returned paths as selected,
      // with the merged legacy count and no structured issues.
      setInitState({ attempted: true, pathCount: paths.length });
      for (const path of paths) {
        await projectStore.loadProject(path);
      }
      return;
    }

    const { report: resolution } = validation;

    // Surface every conflict once (per ID) BEFORE loading; the selected paths
    // already exclude conflict/quarantined candidates, so we never open or
    // discover an issue candidate here.
    for (const issue of resolution.issues) {
      if (issue.kind !== "conflict") continue;
      if (seenConflictIds.has(issue.id)) continue;
      seenConflictIds.add(issue.id);
      toastStore.error(formatConflictMessage(issue), { durationMs: null });
    }

    // Retain the first ACTIVE blocking issue (archived-only issues do not claim
    // an active load failure). Captured before loads so a later success cannot
    // silently clear the evidence.
    const firstActiveIssue = resolution.issues.find((issue) =>
      isActiveIssueSource(issue.source)
    );
    const activeBlockingText = firstActiveIssue
      ? issueBlockingText(firstActiveIssue)
      : null;

    // Use the merged logical count so a conflict-only startup is not misreported
    // as a pristine no-project state.
    setInitState({ attempted: true, pathCount: resolution.activeRegistrationCount });

    for (const path of paths) {
      await projectStore.loadProject(path);
    }

    if (activeBlockingText !== null) {
      setLastLoadError(activeBlockingText);
    }
  },

  async createAndLoad(path: string) {
    const reg = await ProjectAPI.new(path);
    const normalized = normalizePath(reg.path);
    await runSerializedArchiveChange(normalized, () =>
      discoverAndAppendIfCurrent(reg.path, normalized)
    );
    noteNewProject(normalized, true);
  },

  async pickAndCheck(): Promise<{
    picked: string | null;
    hasWorkspace: boolean;
    loadError: string | null;
  }> {
    const picked = await AgentCreatorAPI.pickFolder(undefined, NEW_PROJECT_PICKER_TITLE);
    if (!picked) {
      noteNewProject(null, false);
      return { picked: null, hasWorkspace: false, loadError: null };
    }

    const hasWorkspace = await ProjectAPI.checkPath(picked);
    let loadError: string | null = null;
    if (hasWorkspace) {
      loadError = await projectStore.loadProject(picked);
      noteNewProject(normalizePath(picked), false);
    }
    return { picked, hasWorkspace, loadError };
  },


  updateWorkgroupTask(
    workgroupPath: string,
    task: string | null,
    taskTitle: string | null | undefined
  ) {
    const operation = startOperation("task-start");
    const previous = projects();
    const normalized = normalizePath(workgroupPath);
    const normalizedTitle = taskTitle ?? undefined;
    setProjects((prev) => {
      let anyChanged = false;
      const next = prev.map((proj) => {
        const index = proj.workgroups.findIndex(
          (wg) => normalizePath(wg.path) === normalized
        );
        if (index === -1) return proj;
        const wg = proj.workgroups[index];
        if (wg === undefined) return proj; // unreachable: index !== -1 above
        if (wg.task === task && (wg.taskTitle ?? undefined) === normalizedTitle) return proj;
        anyChanged = true;
        const workgroups = proj.workgroups.slice();
        workgroups[index] = { ...wg, task, taskTitle: normalizedTitle };
        return { ...proj, workgroups };
      });
      return anyChanged ? next : prev;
    });
    endOperation(operation, "task-end", projects() === previous ? "unchanged" : "applied", projects() === previous ? 0 : 1);
  },

  upsertLoop(projectPath: string, loop: AcLoopSummary) {
    const operation = startOperation("loop-start", projectPath);
    const previous = projects();
    const normalized = normalizePath(projectPath);
    setProjects((prev) => {
      let anyChanged = false;
      const next = prev.map((proj) => {
        if (normalizePath(proj.path) !== normalized) return proj;
        const existingIndex = proj.loops.findIndex((candidate) => candidate.id === loop.id);
        if (existingIndex !== -1 && deepEqual(proj.loops[existingIndex], loop)) return proj;
        anyChanged = true;
        const loops =
          existingIndex === -1
            ? [...proj.loops, loop]
            : proj.loops.map((candidate) => (candidate.id === loop.id ? loop : candidate));
        return { ...proj, loops };
      });
      return anyChanged ? next : prev;
    });
    endOperation(operation, "loop-end", projects() === previous ? "unchanged" : "applied", projects() === previous ? 0 : 1);
  },

  removeLoop(projectPath: string, loopId: string) {
    const operation = startOperation("loop-start", projectPath);
    const previous = projects();
    const normalized = normalizePath(projectPath);
    setProjects((prev) => {
      let anyChanged = false;
      const next = prev.map((proj) => {
        if (normalizePath(proj.path) !== normalized) return proj;
        if (!proj.loops.some((loop) => loop.id === loopId)) return proj;
        anyChanged = true;
        return { ...proj, loops: proj.loops.filter((loop) => loop.id !== loopId) };
      });
      return anyChanged ? next : prev;
    });
    endOperation(operation, "loop-end", projects() === previous ? "unchanged" : "applied", projects() === previous ? 0 : 1);
  },

  async reloadProject(path: string) {
    const operation = startOperation("reload-start", path);
    let reloadOutcome: RailFields["outcome"] = "unchanged";
    const normalized = normalizePath(path);
    const existing = inFlightReloads.get(normalized);
    if (existing) {
      queuedReloads.add(normalized);
      endOperation(operation, "reload-end", "queued");
      return existing;
    }

    const promise = (async () => {
      try {
        do {
          queuedReloads.delete(normalized);
          const discovery = startOperation("discover-start", path);
          let outcome: RailFields["outcome"] = "error";
          try {
            const result = await ProjectAPI.discover(path);
            if (queuedReloads.has(normalized)) {
              outcome = "discarded";
              continue;
            }
            const loaded = projects().some((p) => normalizePath(p.path) === normalized);
            const previous = projects();
            batch(() => {
              setProjects((prev) => {
                let anyChanged = false;
                const next = prev.map((p) => {
                  if (normalizePath(p.path) !== normalized) return p;
                  const merged = mergeDiscoveryResult(p, result);
                  if (merged !== p) anyChanged = true;
                  return merged;
                });
                return anyChanged ? next : prev;
              });
              if (loaded) {
                replicaVolatileStore.clearForPaths(workgroupReplicaPaths(result));
                refreshTaskSnapshots();
              }
            });
            if (!loaded) outcome = "unloaded";
            else outcome = previous === projects() ? "unchanged" : "applied";
            reloadOutcome = outcome;
          } catch (e) {
            reloadOutcome = "error";
            console.error("Failed to reload project:", e);
          } finally {
            endOperation(discovery, "discover-end", outcome);
          }
        } while (queuedReloads.has(normalized));
      } finally {
        inFlightReloads.delete(normalized);
        queuedReloads.delete(normalized);
        endOperation(operation, "reload-end", reloadOutcome);
      }
    })();
    inFlightReloads.set(normalized, promise);
    return promise;
  },

  async reloadProjectIfLoaded(path: string): Promise<boolean> {
    const loadedPath = findLoadedProjectPathForRefresh(projects(), path);
    if (!loadedPath) return false;
    await projectStore.reloadProject(loadedPath);
    return true;
  },

  async removeProject(path: string) {
    const normalized = normalizePath(path);
    const removed = projects().find((p) => normalizePath(p.path) === normalized);
    batch(() => {
      setProjects((prev) => prev.filter((p) => normalizePath(p.path) !== normalized));
      pruneTaskSnapshots();
      setArchivedPaths((prev) => prev.filter((p) => normalizePath(p) !== normalized));
      if (removed) {
        replicaVolatileStore.clearForPaths(workgroupReplicaPaths(removed));
      }
    });
    await ProjectAPI.remove(path);
  },

  async archiveProject(path: string) {
    const normalized = normalizePath(path);
    await runSerializedArchiveChange(normalized, async () => {
      await ProjectAPI.archive(path);
      const archived = projects().find((p) => normalizePath(p.path) === normalized);
      batch(() => {
        setProjects((prev) => prev.filter((p) => normalizePath(p.path) !== normalized));
        pruneTaskSnapshots();
        setArchivedPaths((prev) =>
          prev.some((p) => normalizePath(p) === normalized) ? prev : [...prev, path]
        );
        if (archived) {
          replicaVolatileStore.clearForPaths(workgroupReplicaPaths(archived));
        }
      });
    });
  },

  async unarchiveProject(path: string) {
    const key = normalizePath(path);
    await runSerializedArchiveChange(key, async () => {
      const reg = await ProjectAPI.unarchive(path);
      const normalized = normalizePath(reg.path);
      setArchivedPaths((prev) => prev.filter((p) => normalizePath(p) !== normalized));
      if (hasLoadedProject(normalized)) return;
      await discoverAndAppendIfCurrent(reg.path, normalized);
    });
  },

  async applyArchiveChange(event: ProjectArchiveChanged) {
    const key = normalizePath(event.path);
    await runSerializedArchiveChange(key, async () => {
      if (event.archived) {
        const archived = projects().find((p) => normalizePath(p.path) === key);
        batch(() => {
          setProjects((prev) => prev.filter((p) => normalizePath(p.path) !== key));
          pruneTaskSnapshots();
          setArchivedPaths((prev) =>
            prev.some((p) => normalizePath(p) === key) ? prev : [...prev, event.path]
          );
          if (archived) {
            replicaVolatileStore.clearForPaths(workgroupReplicaPaths(archived));
          }
        });
        return;
      }

      if (event.reason === "remove") {
        const removed = projects().find((p) => normalizePath(p.path) === key);
        batch(() => {
          setProjects((prev) => prev.filter((p) => normalizePath(p.path) !== key));
          pruneTaskSnapshots();
          setArchivedPaths((prev) => prev.filter((p) => normalizePath(p) !== key));
          if (removed) {
            replicaVolatileStore.clearForPaths(workgroupReplicaPaths(removed));
          }
        });
        return;
      }

      setArchivedPaths((prev) => prev.filter((p) => normalizePath(p) !== key));
      if (hasLoadedProject(key)) return;
      await discoverAndAppendIfCurrent(event.path, key);
    });
  },

  removeContextTemplateUpdate(
    projectPath: string,
    filename: string,
    defaultSha256: string,
    fileSha256: string
  ) {
    const normalized = normalizePath(projectPath);
    setProjects((prev) => {
      let anyChanged = false;
      const next = prev.map((project) => {
        if (normalizePath(project.path) !== normalized) return project;
        const contextTemplateUpdates = project.contextTemplateUpdates.filter(
          (update) =>
            update.filename !== filename ||
            update.currentDefaultSha256 !== defaultSha256 ||
            update.currentFileSha256 !== fileSha256
        );
        if (contextTemplateUpdates.length === project.contextTemplateUpdates.length) {
          return project;
        }
        anyChanged = true;
        return { ...project, contextTemplateUpdates };
      });
      return anyChanged ? next : prev;
    });
  },

  clear() {
    invalidateTaskSnapshots();
    taskErrors.clear();
    setProjects([]);
    setArchivedPaths([]);
    loadingCount = 0;
    setLoading(false);
    setLastLoadError(null);
    setInitState({ attempted: false, pathCount: 0 });
    inFlightLoads.clear();
    inFlightReloads.clear();
    archiveChangeTails.clear();
    queuedReloads.clear();
    seenConflictIds.clear();
    replicaVolatileStore.clearAll();
  },
};
