//! Prepare the retained physical path before the owner locks its sidecar.
//! Windows tests can inject a single verification failure for that path.

use super::super::lock::SettingsFileLock;
use super::super::save_error::{SettingsSaveCause, SettingsSaveReason};
use super::contract::{owner_save_error_text, SettingsOwnerError};
use crate::config::instance_artifacts::SETTINGS_OWNER_LOCK_FILE_NAME;
use crate::filesystem::settings_file;
use std::path::{Path, PathBuf};

pub(crate) fn prepare_path(
    settings_path: &Path,
) -> Result<(crate::path_identity::RetainedDirectory, PathBuf), &'static str> {
    let parent = settings_path.parent().ok_or("missing_parent_directory")?;
    let leaf = settings_path.file_name().ok_or("missing_file_name")?;
    // The chain check stops at the first link, so a `..` after a tolerated
    // link (macOS `/var`) would otherwise be resolved by canonicalize.
    if parent
        .components()
        .any(|component| component == std::path::Component::ParentDir)
    {
        return Err("lock_identity_rejected");
    }
    match crate::path_identity::verify_component_chain_reason(parent) {
        Ok(()) | Err(crate::path_identity::PathRule::ComponentIsLink) => {}
        Err(_) => return Err("lock_identity_rejected"),
    }
    let physical_parent =
        settings_file::canonical_settings_parent(parent).map_err(|_| "lock_identity_rejected")?;
    let retained = crate::path_identity::retain_directory(&physical_parent)
        .map_err(|_| "lock_identity_rejected")?;
    let physical = retained.identity().canonical_path.join(leaf);
    Ok((retained, physical))
}

#[cfg(all(test, windows))]
struct SettingsOwnerLeaseVerifyFault {
    path: PathBuf,
    armed: bool,
    hits: std::rc::Rc<std::cell::Cell<usize>>,
}

#[cfg(all(test, windows))]
thread_local! {
    static SETTINGS_OWNER_LEASE_VERIFY_FAULT: std::cell::RefCell<
        Option<SettingsOwnerLeaseVerifyFault>,
    > = const { std::cell::RefCell::new(None) };
}

#[cfg(all(test, windows))]
pub(crate) struct SettingsOwnerLeaseVerifyFaultGuard {
    pub(crate) path: PathBuf,
    pub(crate) hits: std::rc::Rc<std::cell::Cell<usize>>,
}

#[cfg(all(test, windows))]
impl SettingsOwnerLeaseVerifyFaultGuard {
    pub(crate) fn install(path: PathBuf) -> Self {
        let hits = std::rc::Rc::new(std::cell::Cell::new(0));
        SETTINGS_OWNER_LEASE_VERIFY_FAULT.with(|slot| {
            let mut slot = slot.borrow_mut();
            assert!(slot.is_none(), "lease verification faults cannot nest");
            *slot = Some(SettingsOwnerLeaseVerifyFault {
                path: path.clone(),
                armed: true,
                hits: std::rc::Rc::clone(&hits),
            });
        });
        Self { path, hits }
    }

    pub(crate) fn is_clear() -> bool {
        SETTINGS_OWNER_LEASE_VERIFY_FAULT.with(|slot| slot.borrow().is_none())
    }
}

#[cfg(all(test, windows))]
impl Drop for SettingsOwnerLeaseVerifyFaultGuard {
    fn drop(&mut self) {
        SETTINGS_OWNER_LEASE_VERIFY_FAULT.with(|slot| {
            let mut slot = slot.borrow_mut();
            if slot.as_ref().is_some_and(|fault| {
                fault.path == self.path && std::rc::Rc::ptr_eq(&fault.hits, &self.hits)
            }) {
                *slot = None;
            }
        });
    }
}

#[cfg(all(test, windows))]
pub(crate) fn take_verify_fault(path: &Path) -> bool {
    SETTINGS_OWNER_LEASE_VERIFY_FAULT.with(|slot| {
        let mut slot = slot.borrow_mut();
        let Some(fault) = slot.as_mut() else {
            return false;
        };
        if fault.armed && fault.path == path {
            fault.armed = false;
            fault.hits.set(fault.hits.get() + 1);
            true
        } else {
            false
        }
    })
}

/// The lifecycle lease: an exclusive lock on the stable owner sidecar inside a
/// retained physical directory. Dropping it unlocks; the sidecar is never
/// unlinked.
pub(crate) struct SettingsOwnerLease {
    pub(crate) _lock: SettingsFileLock,
    pub(crate) retained: crate::path_identity::RetainedDirectory,
    pub(crate) settings_path: PathBuf,
}

impl SettingsOwnerLease {
    pub(crate) fn acquire(
        settings_path: &Path,
        wait: std::time::Duration,
    ) -> Result<Self, SettingsOwnerError> {
        let identity = |reason: &str| SettingsOwnerError::Lifecycle(reason.to_string());
        let (retained, physical) = prepare_path(settings_path).map_err(identity)?;
        let lock = SettingsFileLock::acquire_named(
            &physical,
            SETTINGS_OWNER_LOCK_FILE_NAME,
            wait,
            "settings_owner_lifecycle",
        )
        .map_err(|error| match error.cause {
            SettingsSaveCause::Semantic(SettingsSaveReason::LockTimedOut) => {
                SettingsOwnerError::LifecycleTimedOut
            }
            _ => SettingsOwnerError::Lifecycle(owner_save_error_text(&error)),
        })?;
        retained
            .verify_current()
            .map_err(|_| identity("lock_identity_rejected"))?;
        Ok(Self {
            _lock: lock,
            retained,
            settings_path: physical,
        })
    }

    pub(crate) fn verify(&self) -> Result<(), SettingsOwnerError> {
        #[cfg(all(test, windows))]
        if take_verify_fault(&self.settings_path) {
            return Err(SettingsOwnerError::Lifecycle(
                "lock_identity_rejected".to_string(),
            ));
        }
        self.retained
            .verify_current()
            .map_err(|_| SettingsOwnerError::Lifecycle("lock_identity_rejected".to_string()))
    }
}
