import type { UnlistenFn } from "../transport";
import type {
  RemoteActivityUpdate,
  AcDiscoveryResult,
  ContextTemplateOverwriteResult,
  ContextTemplateUpdate,
  AcProjectRefreshRequestedPayload,
  ProjectGroupsUpdatedPayload,
  ProjectRegistration,
  ArchivedProject,
  ProjectArchiveChanged,
  WorkgroupGroupsConfig,
} from "../types";
import type { IpcTransport } from "./ipc-transport";

export const createAcDiscoveryAPI = (transport: IpcTransport) => ({
  discover: () => transport.invoke<AcDiscoveryResult>("discover_ac_agents"),
  getReplicaContextFiles: (path: string) =>
    transport.invoke<string[]>("get_replica_context_files", { path }),
  setReplicaContextFiles: (path: string, files: string[]) =>
    transport.invoke<void>("set_replica_context_files", { path, files }),
  setReplicaUnleashed: (replicaPath: string, unleashed: boolean) =>
    transport.invoke<void>("set_replica_unleashed", { replicaPath, unleashed }),
});

export const createProjectAPI = (transport: IpcTransport) => ({
  fileDifference: (path: string) =>
    transport.invoke<{ count: number | null }>("get_project_file_difference", { path }),
  checkPath: (path: string) =>
    transport.invoke<boolean>("check_project_path", { path }),
  createAcProject: (path: string) =>
    transport.invoke<void>("create_ac_project", { path }),
  discover: (path: string) =>
    transport.invoke<AcDiscoveryResult>("discover_project", { path }),
  getGroups: (path: string) =>
    transport.invoke<WorkgroupGroupsConfig>("get_project_groups", { path }),
  updateGroups: (path: string, config: WorkgroupGroupsConfig) =>
    transport.invoke<WorkgroupGroupsConfig>("update_project_groups", { path, config }),
  keepCustomContextTemplate: (update: ContextTemplateUpdate) =>
    transport.invoke<void>("keep_custom_context_template", {
      path: update.projectPath,
      filename: update.filename,
      currentFileSha256: update.currentFileSha256,
      currentDefaultSha256: update.currentDefaultSha256,
    }),
  overwriteContextTemplateWithDefault: (update: ContextTemplateUpdate) =>
    transport.invoke<ContextTemplateOverwriteResult>(
      "overwrite_context_template_with_default",
      {
        path: update.projectPath,
        filename: update.filename,
        currentFileSha256: update.currentFileSha256,
        currentDefaultSha256: update.currentDefaultSha256,
      }
    ),
  open: (path: string) =>
    transport.invoke<ProjectRegistration>("open_project", { path }),
  new: (path: string) =>
    transport.invoke<ProjectRegistration>("new_project", { path }),
  remove: (path: string) => transport.invoke<void>("remove_project", { path }),
  archive: (path: string) => transport.invoke<void>("archive_project", { path }),
  unarchive: (path: string) =>
    transport.invoke<ProjectRegistration>("unarchive_project", { path }),
  listArchived: () =>
    transport.invoke<ArchivedProject[]>("list_archived_projects", {}),
});

interface DiscoveryBranchUpdate {
  replicaPath: string;
  branch: string | null;
  repoBranches: (string | null)[];
  repoPaths: string[];
  repoDirty: (boolean | null)[];
}

export const createProjectEvents = (transport: IpcTransport) => ({
  onProjectArchiveChanged: (
    callback: (event: ProjectArchiveChanged) => void
  ): Promise<UnlistenFn> =>
    transport.listen<ProjectArchiveChanged>("project_archive_changed", callback),

  onDiscoveryBranchUpdated: (
    callback: (data: DiscoveryBranchUpdate) => void
  ): Promise<UnlistenFn> =>
    transport.listen<DiscoveryBranchUpdate>(
      "ac_discovery_branch_updated",
      callback
    ),

  /** The repo-keyed remote-activity sweep (CI state and base staleness): the
   *  repo-level sibling of the discovery branch event above, emitted by the Rust
   *  remote sweeper for the complete live set of repos on every round. */
  onRemoteActivityUpdated: (
    callback: (data: RemoteActivityUpdate) => void
  ): Promise<UnlistenFn> =>
    transport.listen<RemoteActivityUpdate>("ac_remote_activity_updated", callback),

  onCoordinatorClockUpdated: (
    callback: (data: { replicaPath: string; lastUserMessageAt: string }) => void
  ): Promise<UnlistenFn> =>
    transport.listen<{ replicaPath: string; lastUserMessageAt: string }>(
      "coordinator_clock_updated",
      callback
    ),

  onCoordinatorAutoCloseChanged: (
    callback: (data: { replicaPath: string; autoClosedAt: string | null }) => void
  ): Promise<UnlistenFn> =>
    transport.listen<{ replicaPath: string; autoClosedAt: string | null }>(
      "coordinator_auto_close_changed",
      callback
    ),

  onCoordinatorManualCloseChanged: (
    callback: (data: { replicaPath: string; manuallyClosedAt: string | null }) => void
  ): Promise<UnlistenFn> =>
    transport.listen<{ replicaPath: string; manuallyClosedAt: string | null }>(
      "coordinator_manual_close_changed",
      callback
    ),

  onAcProjectRefreshRequested: (
    callback: (data: AcProjectRefreshRequestedPayload) => void
  ): Promise<UnlistenFn> =>
    transport.listen<AcProjectRefreshRequestedPayload>(
      "ac_project_refresh_requested",
      callback
    ),

  onProjectGroupsUpdated: (
    callback: (data: ProjectGroupsUpdatedPayload) => void
  ): Promise<UnlistenFn> =>
    transport.listen<ProjectGroupsUpdatedPayload>(
      "project_groups_updated",
      callback
    ),
});
