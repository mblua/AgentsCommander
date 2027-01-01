//! Logical `SourceRef` identity types shared below `source` and `agent_schema`.
//! Includes `SourceFamily`, `SourceRole`, `SourceScope`, `SourceKind`, and `SourceRef`.
//! Holds no filesystem IO, locators, revisions, or catalog paths.

#![cfg_attr(not(test), warn(clippy::unwrap_used, clippy::expect_used))]

use serde::{Deserialize, Serialize};

// P01: additive source-aware contracts. These are data and pure helpers;
// none of them changes the legacy selection, settings or persistence paths.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum SourceFamily {
    Agents,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum SourceRole {
    Catalog,
    Registered,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum SourceScope {
    Project,
    Instance,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum SourceKind {
    CatalogBase,
    CatalogProject,
    CatalogPersonal,
    RegisteredInstance,
}

/// Logical source only. A backend resolver must derive and authorize its locator
/// and capabilities; a deserialized reference grants no filesystem authority.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SourceRef {
    pub family: SourceFamily,
    pub role: SourceRole,
    pub scope: SourceScope,
    pub kind: SourceKind,
    pub context_root: String,
}
