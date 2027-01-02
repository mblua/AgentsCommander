import { decodeSettings, encodeProfiles, encodeSettings } from "./coding-agent-codec";
import type {
  AppSettings,
  SettingsSnapshot,
  SettingsSnapshotWireInput,
  MoveCodingAgentRequest,
  ReorderCodingAgentRequest,
  LogLevel,
  UpdateInfo,
  CodingAgentEnv,
  CodingAgentProfilesConfig,
  CodingAgentProfileResolution,
  PreviewCodingAgentProfileSelectionRequest,
  PreviewCodingAgentProfileSelectionResult,
  ApplyCodingAgentProfileSelectionRequest,
  ApplyCodingAgentProfileSelectionResult,
  PreviewSelectionLockRemovalRequest,
  PreviewSelectionLockRemovalResult,
  ApplySelectionLockRemovalRequest,
  ApplySelectionLockRemovalResult,
  GetReplicaSelectionDefaultRequest,
  SetReplicaSelectionDefaultRequest,
  ReplicaSelectionDefaultResult,
  ResponseCloseHelperPreview,
  WebServerOwnedStatus,
  WebServerInterfaceInfo,
  ApiClientMintRequest,
  ApiClientMintResponse,
} from "../types";
import type { IpcTransport } from "./ipc-transport";

export const createSettingsAPI = (transport: IpcTransport) => ({
  // get_settings returns the flattened SettingsSnapshot (AppSettings +
  // projectPathResolution). update/save-draft still take a plain AppSettings;
  // the extra report field riding along on a round-tripped object is ignored by
  // the backend (non-deny_unknown_fields) and cannot re-pair persisted state.
  // Trusted complete typed Rust response after field projection; unrelated fields
  // are not runtime-validated. Partial fake payloads test projection only.
  get: (): Promise<SettingsSnapshot> =>
    transport.invoke<SettingsSnapshotWireInput>("get_settings")
      .then(input => decodeSettings(input) as SettingsSnapshot),
  /** The narrow move command: only the requested adjacent swap is
   *  persisted; the resolved value is the backend's authoritative ordered ids. */
  moveCodingAgent: (request: MoveCodingAgentRequest) =>
    transport.invoke<string[]>("move_coding_agent", {
      id: request.id,
      neighborId: request.neighborId,
      direction: request.direction,
    }),
  /** Reorder to an absolute index; resolves the backend's ordered ids
   *  unchecked, the caller asserts them. */
  reorderCodingAgent: (request: ReorderCodingAgentRequest) =>
    transport.invoke<string[]>("reorder_coding_agent", {
      id: request.id,
      expectedIds: request.expectedIds,
      targetIndex: request.targetIndex,
    }),
  update: (settings: AppSettings) =>
    transport.invoke<void>("update_settings", { newSettings: encodeSettings(settings) }),
  saveDraft: (settings: AppSettings) =>
    transport.invoke<void>("save_settings_draft", { draft: encodeSettings(settings) }),
  openWebRemote: () => transport.invoke<void>("open_web_remote"),
  startWebServer: () => transport.invoke<boolean>("start_web_server"),
  stopWebServer: () => transport.invoke<boolean>("stop_web_server"),
  getWebServerStatus: () => transport.invoke<boolean>("get_web_server_status"),
  startApiServer: () => transport.invoke<boolean>("start_api_server"),
  stopApiServer: () => transport.invoke<boolean>("stop_api_server"),
  apiServerStatus: () => transport.invoke<boolean>("api_server_status"),
  mintApiClient: (request: ApiClientMintRequest) =>
    transport.invoke<ApiClientMintResponse>("mint_api_client", {
      root: request.root,
      scopes: request.scopes,
      label: request.label ?? null,
      expires: request.expires ?? null,
    }),
  getWebServerOwnedStatus: () =>
    transport.invoke<WebServerOwnedStatus>("get_web_server_owned_status"),
  listWebServerInterfaces: () =>
    transport.invoke<WebServerInterfaceInfo[]>("list_web_server_interfaces"),
  setSoundsEnabled: (value: boolean) =>
    transport.invoke<void>("set_sounds_enabled", { value }),
  setTerminalSnapshotsEnabled: (expected: boolean, enabled: boolean) =>
    transport.invoke<void>("set_terminal_snapshots_enabled", { expected, enabled }),
  setThemeLight: (value: boolean) =>
    transport.invoke<void>("set_theme_light", { value }),
  setMainResourceMonitorAttached: (value: boolean) =>
    transport.invoke<void>("set_main_resource_monitor_attached", { value }),
  setRailCollapse: (collapsedProjects: string[], favoritesCollapsed: boolean) =>
    transport.invoke<void>("set_rail_collapse", { collapsedProjects, favoritesCollapsed }),
  setLogLevel: (level: LogLevel) =>
    transport.invoke<void>("set_log_level", { level }),
  updateCodingAgentProfiles: (profiles: CodingAgentProfilesConfig) =>
    transport.invoke<void>("update_coding_agent_profiles", { profiles: encodeProfiles(profiles) }),
  updateCodingAgentEnvSettings: (
    agentId: string,
    envs: CodingAgentEnv[],
    isolatedHome: boolean,
  ) =>
    transport.invoke<void>("update_coding_agent_env_settings", {
      agentId,
      envs,
      isolatedHome,
    }),
  setAgentDefaultProfile: (agentPath: string, profile: string) =>
    transport.invoke<void>("set_agent_default_profile", { agentPath, profile }),
  setInstanceProfileOverride: (agentPath: string, profile: string | null) =>
    transport.invoke<void>("set_instance_profile_override", { agentPath, profile }),
  previewCodingAgentProfileSelection: (
    request: PreviewCodingAgentProfileSelectionRequest,
  ) =>
    transport.invoke<PreviewCodingAgentProfileSelectionResult>(
      "preview_coding_agent_profile_selection",
      { request },
    ),
  applyCodingAgentProfileSelection: (
    request: ApplyCodingAgentProfileSelectionRequest,
  ) =>
    transport.invoke<ApplyCodingAgentProfileSelectionResult>(
      "apply_coding_agent_profile_selection",
      { request },
    ),
  previewSelectionLockRemoval: (
    request: PreviewSelectionLockRemovalRequest,
  ) =>
    transport.invoke<PreviewSelectionLockRemovalResult>(
      "preview_selection_lock_removal",
      { request },
    ),
  applySelectionLockRemoval: (
    request: ApplySelectionLockRemovalRequest,
  ) =>
    transport.invoke<ApplySelectionLockRemovalResult>(
      "apply_selection_lock_removal",
      { request },
    ),
  getReplicaSelectionDefault: (
    request: GetReplicaSelectionDefaultRequest,
  ) =>
    transport.invoke<ReplicaSelectionDefaultResult>(
      "get_replica_selection_default",
      { request },
    ),
  setReplicaSelectionDefault: (
    request: SetReplicaSelectionDefaultRequest,
  ) =>
    transport.invoke<ReplicaSelectionDefaultResult>(
      "set_replica_selection_default",
      { request },
    ),
  resolveCodingAgentProfile: (
    agentPath: string | null,
    agentId: string,
    requestedProfile?: string | null,
  ) =>
    transport.invoke<CodingAgentProfileResolution>("resolve_coding_agent_profile", {
      agentPath,
      agentId,
      requestedProfile: requestedProfile ?? null,
    }),
  /** The only syntax and size check of a helper pattern; Rust has the final word. */
  previewResponseCloseHelper: (pattern: string) =>
    transport.invoke<ResponseCloseHelperPreview>("preview_response_close_helper", { pattern }),
  getUpdateStatus: () =>
    transport.invoke<UpdateInfo | null>("get_update_status"),
});
