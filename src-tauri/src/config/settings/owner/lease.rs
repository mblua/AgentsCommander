//! Prepare the retained physical path before the owner locks its sidecar.
//! Windows tests can inject a single verification failure for that path.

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
