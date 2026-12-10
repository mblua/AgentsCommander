export type AcProjectRefreshReason =
  | "projectRegistered"
  | "createAgentMatrix"
  | "workgroupCreated"
  | "workgroupRemoved"
  | "teamMembershipChanged"
  | "teamMembershipRemoved"
  | string;

export interface AcProjectRefreshRequestedPayload {
  id: string;
  projectPath: string;
  changedPath?: string | null;
  changedName?: string | null;
  reason: AcProjectRefreshReason;
}


export interface TeamAgentSource {
  agentRef: string;
  sourceProjectPath: string;
}

export interface TeamWizardAgentEntry {
  name: string;
  path: string;
  projectName: string;
  projectPath?: string;
  isLocal?: boolean | null;
}

export interface TeamWizardRepoEntry {
  url: string;
  agents: Set<string>;
}

export type TeamWizardStep = 1 | 2 | 3;

export interface TeamConfigResult {
  agents: string[];
  coordinator: string;
  repos: { url: string; agents: string[] }[];
  contextAlertPercentages: number[];
}


export interface BlockerSession {
  sessionId: string;
  agentName: string;
  cwd: string;
}

export interface IgnoredSessionRecord {
  sessionId: string;
  agentName: string;
  cwd: string;
  status: string;
  waitingForInput: boolean;
}

export interface DiagnosticError {
  message: string;
  code?: number;
  meaning?: string;
}

export interface BlockerProcess {
  pid: number;
  name: string;
  cwd?: string;
  files: string[];
}

export interface BlockerReport {
  workgroup: string;
  platform: "windows" | "linux" | "macos" | "other";
  diagnosticAvailable: boolean;
  rawOsError: string;
  sessions: BlockerSession[];
  processes: BlockerProcess[];
  restartManagerAvailable?: boolean;
  restartManagerError?: DiagnosticError;
  rawDeleteError?: string;
  liveSessions?: BlockerSession[];
  exitedSessionRecordsIgnored?: IgnoredSessionRecord[];
  externalProcesses?: BlockerProcess[];
}


export interface StatusRecord {
  schemaVersion: 1;
  kind: "status" | "topic_started";
  topicId: string;
  sequence: number;
  requestId: string | null;
  baseRevision: string | null;
  recordedAt: string;
  author: string | null;
  status: string | null;
}

export interface TaskSnapshot {
  workgroupRoot: string;
  task: string | null;
  taskTitle: string | null;
  description: string;
  status: string | null;
  revision: string;
  statusRecord: StatusRecord | null;
  tailIncomplete: boolean;
}

export interface TaskUpdateResult {
  taskTitle?: string | null;
  status?: string | null;
  revision?: string;
  tailIncomplete?: boolean;
  workgroupRoot: string;
  task: string | null;
}

export type WorkgroupTaskUpdatedEvent = Pick<TaskUpdateResult, "status" | "revision" | "tailIncomplete"> & (
  | {
      source: "manual";
      workgroupRoot: string;
      task: string | null;
      taskTitle: string | null;
    }
  | {
      source: "poll";
      workgroupRoot: string;
      task: string | null;
      taskTitle: string | null;
      sessionIds: string[];
    });


export interface ProjectRegistration {
  path: string;
  registered: boolean;
  created: boolean;
}

export interface ArchivedProject {
  path: string;
  folderName: string;
  exists: boolean;
  hasWorkspace: boolean;
}

export type ArchiveChangeReason =
  | "archive"
  | "unarchive"
  | "autoUnarchive"
  | "open"
  | "remove";

export interface ProjectArchiveChanged {
  path: string;
  folderName: string;
  archived: boolean;
  reason: ArchiveChangeReason;
  sessionName?: string;
}


export interface ErrorLogEntry {
  timestamp: string;
  level: string;
  target: string;
  message: string;
  /** Backend emission-site identity; keys the popup mute. */
  typeId: string;
}


export interface RoleTemplateMeta {
  id: string;
  source: "agency" | "local";
  name: string;
  description: string;
  category: string;
  color?: string | null;
  emoji?: string | null;
  hasSkills: boolean;
}

export interface AgencyTemplatesStatus {
  available: boolean;
  path: string;
  repo?: string | null;
  ref?: string | null;
  commit?: string | null;
  templateCount?: number | null;
  reason?: string | null;
}

export interface AgencyTemplatesUpdateResult {
  repo: string;
  ref: string;
  commit: string;
  templateCount: number;
  path: string;
  updated: boolean;
}

export interface SpecBoardDocument {
  docId: string;
  repoRoot: string;
  path: string | null;
  fileKind: SpecBoardFileKind;
  content: string;
  diagramSource: string;
  dirty: boolean;
  conflict: SpecBoardConflict | null;
  versionIndex: number;
  versionCount: number;
  updatedAtMs: number;
}

export type SpecBoardFileKind = "mermaid" | "markdown";

export interface SpecBoardConflict {
  path: string;
  pendingExternalContent: string;
  pendingExternalDiagramSource: string;
  detectedAtMs: number;
}

export interface SpecBoardSnapshot {
  id: string;
  label: string;
  createdAtMs: number;
  source: SpecBoardSnapshotSource;
  content: string;
  diagramSource: string;
  hash: string;
}

export type SpecBoardSnapshotSource = "initial" | "open" | "edit" | "save" | "external" | "checkout";

export interface SpecBoardChangedEvent {
  docId: string;
  path: string | null;
  content: string;
  diagramSource: string;
  versionIndex: number;
  versionCount: number;
  external: boolean;
}

export interface AgentHelpTip {
  title: string;
  body: string;
  link?: { label: string; url: string };
}

export interface AgentHelpEntry {
  label?: string;
  paramsExample?: string;
  docsUrl?: string;
  tips?: AgentHelpTip[];
}

export interface AgentHelpFile {
  schemaVersion: number;
  note?: string;
  general?: AgentHelpEntry;
  byCommand?: Record<string, AgentHelpEntry>;
  byAgent?: Record<string, AgentHelpEntry>;
}
