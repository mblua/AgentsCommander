//! Owner-side authority for reading and saving agent files under the settings owner.
//! Owns `observe_agent_file`, the `AgentFileAuthority` capture and recheck of the source
//! context, `SettingsOwner::read_agent_files`, and `CatalogSourceOperationGuard`, the proof a
//! personal catalog save runs under.
//! It never builds an adoptable `AppSettings` projection; a `CatalogDraft` supplies the edited
//! catalog and its bytes are published here through the catalog publication primitives.

#![cfg_attr(not(test), warn(clippy::unwrap_used, clippy::expect_used))]

use super::super::super::agent_schema::AgentFileSourcePreferences;
use super::super::super::field::SETTINGS_CAPTURE_LIMIT;
use super::super::super::naming::agents_instance_path;
use super::super::super::owner::{
    capture_source_file, CapturedSource, OperationEffect, SettingsOperationGuard, SettingsOwner,
    SettingsOwnerError, SettingsPublisher,
};
use super::super::super::project_path::{
    decode_project_state, production_instance_base, project_paths_path,
    raw_project_source_from_bytes, select_project_source_from_raw,
};
use super::super::super::project_state as projects;
use super::super::super::save_error::io_error_kind_as_str;
use super::super::super::schema::AppSettings;
use super::super::super::source::{
    source_bytes_revision, SourceAvailability, SourceCapabilities, SourceRevision,
};
use super::super::super::source_read::{list_active_sources, source_diagnostic, SourceReadContext};
use super::super::super::source_ref::{SourceKind, SourceRef, SourceScope};
use super::super::registered_profile::{
    classify_registered_profile_inputs, collect_registered_profile_gate, RegisteredProfileCapture,
};
#[cfg(test)]
use super::AgentFileSources;
use super::{
    agent_file_sources_reply, snapshot_from_captured_source, AgentFileReadReply,
    AgentFileReadRequest, AgentFileSaveOutcome, AgentFileSaveReply, AgentFileSourceOption,
    BoundedSourceObservation, SelectedAgentFileSnapshot,
};
use crate::config::coding_agents_catalog::publication::{
    acquire_catalog_lock, publish_replace, CatalogPaths,
};
use crate::config::instance_artifacts::SETTINGS_LOCAL_OVERRIDE_FILE_NAME;
use crate::filesystem::settings_sources;
use serde_json::{Map, Value};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub(crate) fn observe_agent_file(path: &Path) -> BoundedSourceObservation {
    agent_file_checkpoint("observe", path);
    match settings_sources::probe(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return BoundedSourceObservation::Absent
        }
        Err(error) => {
            return BoundedSourceObservation::Failure(io_error_kind_as_str(error.kind()).into())
        }
        Ok(_) => {}
    }
    match crate::path_identity::read_bounded_regular(path, SETTINGS_CAPTURE_LIMIT) {
        Ok((bytes, witness)) => BoundedSourceObservation::Bytes { bytes, witness },
        Err(_) => BoundedSourceObservation::Failure("sourceReadFailed".into()),
    }
}

pub(crate) fn read_agent_file_snapshot(
    context: &SourceReadContext,
    source: &SourceRef,
) -> Result<SelectedAgentFileSnapshot, String> {
    let path = context
        .locator(source)
        .map_err(|_| "sourceContextUnavailable")?;
    let observation = observe_agent_file(&path);
    let validation = (source.kind == SourceKind::RegisteredInstance)
        .then(|| collect_registered_profile_gate(&context.settings_path));
    snapshot_from_captured_source(context, source, &observation, validation.as_ref())
}

#[cfg(test)]
pub(crate) fn list_agent_files(
    current: &AppSettings,
    path: &Path,
) -> Result<AgentFileSources, String> {
    let context =
        SourceReadContext::from_settings(current, path).map_err(|_| "sourceContextUnavailable")?;
    let sources = list_active_sources(&context)
        .iter()
        .map(|source| {
            let snapshot = read_agent_file_snapshot(&context, source)?;
            Ok(AgentFileSourceOption {
                source: snapshot.source,
                revision: snapshot.revision,
                context_revision: snapshot.context_revision,
                format: snapshot.format,
                availability: snapshot.availability,
                capabilities: snapshot.capabilities,
                diagnostics: snapshot.diagnostics,
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    agent_file_sources_reply(
        sources,
        current
            .agent_file_source_by_menu
            .clone()
            .unwrap_or_default(),
    )
}

pub(crate) fn same_captured_source(left: &CapturedSource, right: &CapturedSource) -> bool {
    match (left, right) {
        (CapturedSource::Absent, CapturedSource::Absent) => true,
        (
            CapturedSource::Present {
                bytes: a,
                witness: aw,
            },
            CapturedSource::Present {
                bytes: b,
                witness: bw,
            },
        ) => a == b && crate::path_identity::same_object(aw, bw),
        _ => false,
    }
}

// Authorization only: never a composed or adoptable AppSettings projection.
pub(crate) struct AgentFileAuthority {
    pub(crate) base: CapturedSource,
    pub(crate) project_paths: CapturedSource,
    pub(crate) context: SourceReadContext,
    pub(crate) root: crate::path_identity::RetainedDirectory,
    pub(crate) raw_main: Map<String, Value>,
}

impl AgentFileAuthority {
    pub(crate) fn capture(guard: &SettingsOperationGuard<'_>) -> Result<Self, String> {
        guard.lease.verify().map_err(|_| "ownerIntegrityLost")?;
        let path = guard.settings_path();
        let destination = project_paths_path(path);
        let base =
            capture_source_file(path, guard.counters).map_err(|_| "sourceContextUnavailable")?;
        let project_paths = capture_source_file(&destination, guard.counters)
            .map_err(|_| "sourceContextUnavailable")?;
        let legacy = base
            .bytes()
            .map(|bytes| raw_project_source_from_bytes(bytes.to_vec(), path, path, true))
            .transpose()
            .map_err(|_| "sourceContextUnavailable")?;
        let project = project_paths
            .bytes()
            .map(|bytes| {
                raw_project_source_from_bytes(bytes.to_vec(), &destination, &destination, false)
            })
            .transpose()
            .map_err(|_| "sourceContextUnavailable")?;
        let selected =
            select_project_source_from_raw(legacy, project, path, &destination, &destination)
                .map_err(|_| "sourceContextUnavailable")?;
        let raw_main = selected
            .legacy
            .as_ref()
            .map(|source| source.object.clone())
            .unwrap_or_default();
        let decoded = decode_project_state(
            &selected.projection,
            production_instance_base().as_deref(),
            &projects::FsCandidateResolver,
        );
        if decoded.has_structural() {
            return Err("sourceContextUnavailable".into());
        }
        let primary = decoded
            .active_selected()
            .into_iter()
            .next()
            .or(decoded.selected_head)
            .map(PathBuf::from);
        let context = SourceReadContext::from_primary(path, primary)
            .map_err(|_| "sourceContextUnavailable")?;
        let root = crate::path_identity::retain_directory(&context.catalog_root)
            .map_err(|_| "sourceContextUnavailable")?;
        Ok(Self {
            base,
            project_paths,
            context,
            root,
            raw_main,
        })
    }

    pub(crate) fn recheck(&self, guard: &SettingsOperationGuard<'_>) -> Result<(), String> {
        guard.lease.verify().map_err(|_| "ownerIntegrityLost")?;
        self.root
            .verify_current()
            .map_err(|_| "staleSourceContext")?;
        let current = Self::capture(guard)?;
        if self.context != current.context
            || !same_captured_source(&self.base, &current.base)
            || !same_captured_source(&self.project_paths, &current.project_paths)
        {
            return Err("staleSourceContext".into());
        }
        Ok(())
    }

    pub(crate) fn preferences(&self) -> Result<AgentFileSourcePreferences, String> {
        self.raw_main
            .get("agentFileSourceByMenu")
            .cloned()
            .map(serde_json::from_value)
            .transpose()
            .map_err(|_| "invalidSourcePreferences".into())
            .map(Option::unwrap_or_default)
    }

    pub(crate) fn registered_validation(
        &self,
    ) -> (BoundedSourceObservation, RegisteredProfileCapture) {
        let path = &self.context.settings_path;
        let registered = observe_agent_file(&agents_instance_path(path));
        let overlay_path = path.with_file_name(SETTINGS_LOCAL_OVERRIDE_FILE_NAME);
        let overlay = observe_agent_file(&overlay_path);
        let inputs = vec![
            (path.clone(), Ok(self.base.bytes().map(<[u8]>::to_vec))),
            (agents_instance_path(path), registered.profile_input()),
            (overlay_path, overlay.profile_input()),
        ];
        (registered, classify_registered_profile_inputs(path, inputs))
    }
}

impl SettingsOwner {
    pub(crate) async fn read_agent_files(
        self: &Arc<Self>,
        request: AgentFileReadRequest,
    ) -> Result<AgentFileReadReply, String> {
        let owner = Arc::clone(self);
        tokio::task::spawn_blocking(move || owner.read_agent_files_blocking(request))
            .await
            .map_err(|_| "sourceWorkerFailed")?
    }

    pub(crate) fn read_agent_files_blocking(
        &self,
        request: AgentFileReadRequest,
    ) -> Result<AgentFileReadReply, String> {
        let _admission = self
            .admit_operation()
            .map_err(|_| "settingsOwnerUnavailable")?;
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _state = self.settings.blocking_write();
            let lease = self.lease_guard();
            let lease = lease.as_ref().ok_or("settingsOwnerUnavailable")?;
            let guard = self
                .operation_guard(lease)
                .map_err(|_| "ownerIntegrityLost")?;
            self.revalidate().map_err(|_| "settingsOwnerUnavailable")?;
            let authority = AgentFileAuthority::capture(&guard)?;
            let preferences = authority.preferences()?;
            let (registered, validation) = authority.registered_validation();
            agent_file_checkpoint("diagnostic_captured", guard.settings_path());
            let snapshot = |source: &SourceRef| -> Result<SelectedAgentFileSnapshot, String> {
                let registered_source = source.kind == SourceKind::RegisteredInstance;
                let path = authority
                    .context
                    .locator(source)
                    .map_err(|_| "sourceContextUnavailable")?;
                let observed = if registered_source {
                    registered.clone()
                } else {
                    observe_agent_file(&path)
                };
                let mut result = snapshot_from_captured_source(
                    &authority.context,
                    source,
                    &observed,
                    registered_source.then_some(&validation),
                )?;
                if validation
                    .problems
                    .iter()
                    .any(|problem| !problem.ordinary_participant)
                {
                    result
                        .diagnostics
                        .push(source_diagnostic("overlayUnavailable"));
                }
                Ok(result)
            };
            let reply = match request {
                AgentFileReadRequest::Read(source) => AgentFileReadReply::Read(snapshot(&source)?),
                AgentFileReadRequest::List => {
                    let sources = list_active_sources(&authority.context)
                        .iter()
                        .map(|source| {
                            let s = snapshot(source)?;
                            Ok(AgentFileSourceOption {
                                source: s.source,
                                revision: s.revision,
                                context_revision: s.context_revision,
                                format: s.format,
                                availability: s.availability,
                                capabilities: s.capabilities,
                                diagnostics: s.diagnostics,
                            })
                        })
                        .collect::<Result<Vec<_>, String>>()?;
                    AgentFileReadReply::List(agent_file_sources_reply(sources, preferences)?)
                }
            };
            authority.recheck(&guard)?;
            self.revalidate().map_err(|_| "settingsOwnerUnavailable")?;
            Ok(reply)
        }))
        .map_err(|_| "sourceWorkerFailed".to_owned())?
    }
}

/// The change a catalog save applies to the personal catalog read under the owner lock.
pub(crate) trait CatalogDraft {
    fn apply_to(&self, before: &Value) -> Result<Value, String>;
}

// Constructed only while the closed catalog operation holds owner authority.
struct CatalogSourceOperationGuard<'op, 'lease> {
    owner: &'op SettingsOwner,
    guard: &'op mut SettingsOperationGuard<'lease>,
    authority: AgentFileAuthority,
    source: SourceRef,
    path: PathBuf,
    expected: SourceRevision,
    adopted: AppSettings,
}

impl CatalogSourceOperationGuard<'_, '_> {
    fn target(&self) -> &Path {
        &self.path
    }

    #[allow(
        clippy::unwrap_used,
        clippy::expect_used,
        reason = "the agent file path is built under a parent directory"
    )]
    fn verify_target_parent_chain(&self) -> Result<(), String> {
        crate::path_identity::verify_component_chain(self.path.parent().expect("parent"))
            .map_err(|_| "sourceContextUnavailable".to_owned())
    }

    fn effect(&self) -> OperationEffect {
        self.guard.effect()
    }

    fn prepare(&self, draft: &impl CatalogDraft) -> Result<Vec<u8>, String> {
        let observation = observe_agent_file(&self.path);
        let snapshot = snapshot_from_captured_source(
            &self.authority.context,
            &self.source,
            &observation,
            None,
        )?;
        if snapshot.revision != self.expected {
            return Err("staleSourceRevision".into());
        }
        if !snapshot.capabilities.editable_save {
            return Err("sourceReadOnlyOrUnavailable".into());
        }
        let before = crate::config::catalog_format::parse_strict_json(
            observation.bytes().ok_or("sourceReadFailed")?,
        )?;
        let candidate = draft.apply_to(&before)?;
        let encoded = serde_json::to_vec_pretty(&candidate).map_err(|_| "invalidSource")?;
        if encoded.len() > SETTINGS_CAPTURE_LIMIT {
            return Err("sourceTooLarge".into());
        }
        Ok(encoded)
    }

    fn recheck(&self) -> Result<(), String> {
        agent_file_checkpoint("catalog_pre_recheck", &self.path);
        self.authority.recheck(self.guard)?;
        self.owner
            .revalidate()
            .map_err(|_| "settingsOwnerUnavailable")?;
        let path = self
            .authority
            .context
            .locator(&self.source)
            .map_err(|_| "sourceContextUnavailable")?;
        if path != self.path {
            return Err("staleSourceContext".into());
        }
        let observation = observe_agent_file(&path);
        let bytes = observation.bytes().ok_or("sourceReadFailed")?;
        if source_bytes_revision(bytes) != self.expected {
            return Err("staleSourceRevision".into());
        }
        Ok(())
    }

    fn publish(&mut self, bytes: &[u8]) -> Result<(), String> {
        let path = &self.path;
        self.guard.publish(SettingsPublisher::AgentsSave, |_| {
            agent_file_checkpoint("catalog_publish", path);
            replace_selected_personal_bytes(path, bytes)
        })
    }

    fn finish(
        &self,
        mut outcome: AgentFileSaveOutcome,
        reason: Option<&str>,
    ) -> AgentFileSaveReply {
        agent_file_checkpoint("catalog_before_reread", &self.path);
        let observed = observe_agent_file(&self.path);
        let mut snapshot =
            snapshot_from_captured_source(&self.authority.context, &self.source, &observed, None)
                .ok();
        let mut diagnostics = vec![source_diagnostic("effectiveSettingsUnchanged")];
        if let Some(reason) = reason {
            let code = [
                "staleSourceRevision",
                "staleSourceContext",
                "sourceProfileConflict",
                "invalidLegacyProfileOrphans",
                "duplicateJsonMember",
                "sourceReadOnlyOrUnavailable",
                "catalogLockTimeout",
                "uneditablePatchKey",
                "unknownBaseHash",
            ]
            .into_iter()
            .find(|code| reason.contains(code))
            .unwrap_or("catalogSaveFailed");
            let mut diagnostic = source_diagnostic(code);
            if code == "sourceProfileConflict" {
                diagnostic.entry_hint = Some(reason.to_owned());
            }
            diagnostics.push(diagnostic);
        }
        let authority = self.authority.recheck(self.guard);
        let integrity_lost = matches!(&authority, Err(reason) if reason == "ownerIntegrityLost");
        if integrity_lost {
            self.owner.mark_invalid("catalog-owner-integrity");
        }
        let ready = self.owner.revalidate().is_ok();
        if authority.is_err() || !ready {
            diagnostics.push(source_diagnostic(if integrity_lost {
                "ownerIntegrityLost"
            } else {
                "sourceContextUnavailable"
            }));
            if let Some(snapshot) = snapshot.as_mut() {
                snapshot.availability = SourceAvailability::ContextUnavailable;
                snapshot.capabilities = SourceCapabilities::default();
                snapshot.rows.clear();
                snapshot.profiles_by_base_hash.clear();
                snapshot.profile_labels_by_base_hash.clear();
                snapshot.profile_slots.clear();
                snapshot.tickets.clear();
            }
            outcome = if self.effect() == OperationEffect::Possible {
                AgentFileSaveOutcome::PartialOrUnknown
            } else {
                AgentFileSaveOutcome::Rejected
            };
        }
        if outcome == AgentFileSaveOutcome::Committed
            && snapshot
                .as_ref()
                .is_none_or(|s| s.availability != SourceAvailability::Available)
        {
            outcome = AgentFileSaveOutcome::PartialOrUnknown;
            diagnostics.push(source_diagnostic("catalogRereadUnavailable"));
        }
        AgentFileSaveReply {
            outcome,
            snapshot,
            effective_settings: (ready && !integrity_lost).then(|| self.adopted.clone()),
            diagnostics,
        }
    }

    fn interrupted(&self) -> AgentFileSaveReply {
        AgentFileSaveReply {
            outcome: if self.effect() == OperationEffect::Possible {
                AgentFileSaveOutcome::PartialOrUnknown
            } else {
                AgentFileSaveOutcome::Rejected
            },
            snapshot: None,
            effective_settings: None,
            diagnostics: vec![source_diagnostic("catalogRereadUnavailable")],
        }
    }
}

// E2432: narrow physical IO, no catalog initialization, migration or refresh.
fn replace_selected_personal_bytes(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let paths = CatalogPaths::new(path.parent().ok_or("sourceContextUnavailable")?);
    if path != paths.local {
        return Err("sourceReadOnly".into());
    }
    publish_replace(path, bytes)
}

#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "the authorized catalog path always has a parent directory"
)]
fn publish_selected_personal(
    proof: &mut CatalogSourceOperationGuard<'_, '_>,
    draft: &impl CatalogDraft,
) -> AgentFileSaveReply {
    let path = proof.target().to_path_buf();
    let paths = CatalogPaths::new(path.parent().expect("authorized catalog parent"));
    let lock = (|| {
        if path != paths.local {
            return Err("sourceReadOnly".into());
        }
        proof.verify_target_parent_chain()?;
        // Locking never initializes a catalog or creates its parent directory.
        acquire_catalog_lock(&paths)
    })();
    let _lock = match lock {
        Ok(lock) => lock,
        Err(reason) => return proof.finish(AgentFileSaveOutcome::Rejected, Some(&reason)),
    };
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let bytes = proof.prepare(draft)?;
        proof.recheck()?;
        proof.publish(&bytes)
    }));
    let reason = match result {
        Ok(Ok(())) => None,
        Ok(Err(reason)) => Some(reason),
        Err(_) => Some("catalogPublicationPanicked".into()),
    };
    let outcome = if reason.is_none() {
        AgentFileSaveOutcome::Committed
    } else if proof.effect() == OperationEffect::Possible {
        AgentFileSaveOutcome::PartialOrUnknown
    } else {
        AgentFileSaveOutcome::Rejected
    };
    // Both panic containment and recovery remain INSIDE the catalog lock scope.
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        proof.finish(outcome, reason.as_deref())
    }))
    .unwrap_or_else(|_| proof.interrupted())
}

impl SettingsOwner {
    pub(crate) fn save_catalog_source_blocking(
        &self,
        source: SourceRef,
        expected: SourceRevision,
        context_revision: String,
        draft: impl CatalogDraft,
    ) -> Result<AgentFileSaveReply, String> {
        let _admission = self
            .admit_operation()
            .map_err(|_| "settingsOwnerUnavailable")?;
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let state = self.settings.blocking_write();
            let lease = self.lease_guard();
            let lease = lease.as_ref().ok_or("settingsOwnerUnavailable")?;
            let mut guard = self.operation_guard(lease).map_err(|error| {
                if matches!(error, SettingsOwnerError::Lifecycle(_)) {
                    self.mark_invalid("catalog-owner-integrity");
                    "ownerIntegrityLost"
                } else {
                    "settingsOwnerUnavailable"
                }
            })?;
            self.revalidate().map_err(|_| "settingsOwnerUnavailable")?;
            let authority = match AgentFileAuthority::capture(&guard) {
                Ok(authority) => authority,
                Err(reason) => {
                    if reason == "ownerIntegrityLost" {
                        self.mark_invalid("catalog-owner-integrity");
                    }
                    return Ok(AgentFileSaveReply {
                        outcome: AgentFileSaveOutcome::Rejected,
                        snapshot: None,
                        effective_settings: (self.revalidate().is_ok()).then(|| (*state).clone()),
                        diagnostics: vec![source_diagnostic(&reason)],
                    });
                }
            };
            if source.scope != SourceScope::Project
                || source.kind != SourceKind::CatalogPersonal
                || context_revision != authority.context.revision
            {
                return Ok(AgentFileSaveReply {
                    outcome: AgentFileSaveOutcome::Rejected,
                    snapshot: None,
                    effective_settings: Some((*state).clone()),
                    diagnostics: vec![source_diagnostic("sourceContextUnavailable")],
                });
            }
            let path = match authority.context.locator(&source) {
                Ok(path) => path,
                Err(_) => {
                    return Ok(AgentFileSaveReply {
                        outcome: AgentFileSaveOutcome::Rejected,
                        snapshot: None,
                        effective_settings: Some((*state).clone()),
                        diagnostics: vec![source_diagnostic("sourceContextUnavailable")],
                    })
                }
            };
            let mut proof = CatalogSourceOperationGuard {
                owner: self,
                guard: &mut guard,
                authority,
                source,
                path,
                expected,
                adopted: (*state).clone(),
            };
            agent_file_checkpoint("catalog_authorized", proof.target());
            Ok(publish_selected_personal(&mut proof, &draft))
        }))
        .unwrap_or_else(|_| {
            Ok(AgentFileSaveReply {
                outcome: AgentFileSaveOutcome::Rejected,
                snapshot: None,
                effective_settings: None,
                diagnostics: vec![source_diagnostic("catalogSetupPanicked")],
            })
        })
    }
}

#[cfg(test)]
pub(crate) type AgentFileTestHook = Box<dyn FnMut(&str, &Path)>;

#[cfg(test)]
thread_local! {
    pub(crate) static AGENT_FILE_CHECKPOINT: std::cell::RefCell<Option<AgentFileTestHook>> =
        const { std::cell::RefCell::new(None) };
}

pub(crate) fn agent_file_checkpoint(stage: &str, path: &Path) {
    #[cfg(test)]
    AGENT_FILE_CHECKPOINT.with(|hook| {
        if let Some(hook) = hook.borrow_mut().as_mut() {
            hook(stage, path);
        }
    });
    #[cfg(not(test))]
    let _ = (stage, path);
}
