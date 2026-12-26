// ── Co-managed: the command wire shapes ───────────────────────────────────────
// Mirror `config::co_managed` (CoManagedConfig / CoManagedState / OffReason) in
// src-tauri/src/config/co_managed.rs. Both enums use serde's default external
// tagging with no rename, so the literals are `"Ready"`,
// `{ Off: { reason: "RoomFlagOff" } }` and
// `{ Off: { reason: { UnsupportedProvider: { agent: "pi" } } } }`.

/** The per-room opt-in record `co_managed_get`/`co_managed_set_enabled` return. */
export type CoManagedConfig = { enabled: boolean; catalogPath: string | null };

/** The single reason a room is not effective. Variant names are the wire form. */
export type OffReason =
  | "GlobalSwitchOff"
  | "NotAnOrchestrator"
  | "RoomFlagOff"
  | "NoApiKey"
  | "NoCatalogFile"
  | "CatalogUnreadable"
  | { UnsupportedProvider: { agent: string } };

export type CoManagedState = "Ready" | { Off: { reason: OffReason } };
