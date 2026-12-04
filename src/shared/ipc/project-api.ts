import type { IpcTransport } from "./ipc-transport";
import type {
  AcDiscoveryResult,
  ContextTemplateOverwriteResult,
  ContextTemplateUpdate,
  ProjectRegistration,
  ArchivedProject,
  WorkgroupGroupsConfig,
  NonStopReport,
} from "../types";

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
  checkPath: (path: string) => transport.invoke<boolean>("check_project_path", { path }),
  createAcProject: (path: string) => transport.invoke<void>("create_ac_project", { path }),
  discover: (path: string) => transport.invoke<AcDiscoveryResult>("discover_project", { path }),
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
    transport.invoke<ContextTemplateOverwriteResult>("overwrite_context_template_with_default", {
      path: update.projectPath,
      filename: update.filename,
      currentFileSha256: update.currentFileSha256,
      currentDefaultSha256: update.currentDefaultSha256,
    }),
  open: (path: string) => transport.invoke<ProjectRegistration>("open_project", { path }),
  new: (path: string) => transport.invoke<ProjectRegistration>("new_project", { path }),
  remove: (path: string) => transport.invoke<void>("remove_project", { path }),
  archive: (path: string) => transport.invoke<void>("archive_project", { path }),
  unarchive: (path: string) => transport.invoke<ProjectRegistration>("unarchive_project", { path }),
  listArchived: () => transport.invoke<ArchivedProject[]>("list_archived_projects", {}),
});

export const createNonStopAPI = (transport: IpcTransport) => ({
  report: (reports: NonStopReport[]) => transport.invoke<void>("non_stop_report", { reports }),
});
