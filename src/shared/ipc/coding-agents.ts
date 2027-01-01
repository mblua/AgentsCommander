import { decodeCatalog, decodeCatalogReport } from "./coding-agent-codec";
import type { UnlistenFn } from "../transport";
import type {
  CodingAgentDefinitionWireInput,
  CatalogReportWireInput,
  MoveCodingAgentDirection,
  CodingAgentDefinition,
  CodingAgentWelcomeStatus,
  CodingAgentInstallFinished,
  CatalogReport,
  ReseedResult,
} from "../types";
import type { IpcTransport } from "./ipc-transport";
import type { CodingAgentProfileSelectionUpdatedPayload } from "./profile-selection";

export const createCodingAgentsAPI = (transport: IpcTransport) => ({
  // Trusted complete typed Rust response after field projection; unrelated fields
  // are not runtime-validated. Partial fake payloads test projection only.
  getCatalog: (): Promise<CodingAgentDefinition[]> =>
    transport.invoke<CodingAgentDefinitionWireInput[]>("get_coding_agent_catalog")
      .then(input => decodeCatalog(input) as CodingAgentDefinition[]),

  welcomeStatus: (): Promise<CodingAgentWelcomeStatus[]> =>
    transport.invoke<CodingAgentWelcomeStatus[]>("get_coding_agent_welcome_status"),

  install: (key: string): Promise<void> =>
    transport.invoke<void>("install_coding_agent", { key }),

  // Trusted complete typed Rust response after field projection; unrelated fields
  // are not runtime-validated. Partial fake payloads test projection only.
  getCatalogReport: (): Promise<CatalogReport> =>
    transport.invoke<CatalogReportWireInput>("get_coding_agent_catalog_report")
      .then(input => decodeCatalogReport(input) as CatalogReport),

  listReseedableCommands: () =>
    transport.invoke<string[]>("list_reseedable_agent_commands"),

  reseedDefault: (command: string) =>
    transport.invoke<ReseedResult>("reseed_coding_agent_default", { command }),
});

/** The exact id order a successful adjacent move must produce:
 *  `id` swapped with its immediate neighbor in `direction`. Both reorder surfaces
 *  derive the expectation from the vector they display. */
export function expectedCodingAgentMoveOrder(
  ids: readonly string[],
  id: string,
  direction: MoveCodingAgentDirection,
): string[] {
  const from = ids.indexOf(id);
  const to = direction === "up" ? from - 1 : from + 1;
  if (from < 0 || to < 0 || to >= ids.length) return [...ids];
  const next = [...ids];
  next.splice(to, 0, ...next.splice(from, 1));
  return next;
}

/** The move's consistency check: the backend's authoritative order
 *  must be EXACTLY the requested swap, never merely a permutation of the same ids. */
export function assertCodingAgentMoveOrder(
  returned: readonly string[],
  expected: readonly string[],
): void {
  if (
    returned.length !== expected.length ||
    !returned.every((value, position) => value === expected[position])
  ) {
    throw new Error("The backend returned an unexpected agent order.");
  }
}

export const createCodingAgentEvents = (transport: IpcTransport) => ({
  /** One silent Coding Agent install finished (ok or failed). */
  onCodingAgentInstallFinished: (
    callback: (payload: CodingAgentInstallFinished) => void
  ): Promise<UnlistenFn> =>
    transport.listen<CodingAgentInstallFinished>(
      "coding_agent_install_finished",
      (payload) => callback(payload)
    ),

  onCodingAgentProfilesUpdated: (
    callback: () => void
  ): Promise<UnlistenFn> =>
    transport.listen<unknown>("coding_agent_profiles_updated", () => callback()),

  onCodingAgentSettingsUpdated: (
    callback: (payload: { op: string; agentId: string | null }) => void
  ): Promise<UnlistenFn> =>
    transport.listen<{ op: string; agentId: string | null }>(
      "coding_agent_settings_updated",
      (payload) => callback(payload)
    ),

  onCodingAgentEnvSettingsUpdated: (
    callback: (data: { agentId: string }) => void
  ): Promise<UnlistenFn> =>
    transport.listen<{ agentId: string }>(
      "coding_agent_env_settings_updated",
      callback
    ),

  onCodingAgentProfileSelectionUpdated: (
    callback: (data: CodingAgentProfileSelectionUpdatedPayload) => void
  ): Promise<UnlistenFn> =>
    transport.listen<CodingAgentProfileSelectionUpdatedPayload>(
      "coding_agent_profile_selection_updated",
      callback
    ),
});
