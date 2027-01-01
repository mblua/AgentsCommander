//! `LifecycleEntryAuthority` and the parts it owns: the target lease, verified source identity,
//! create-owner reservation and an optional manual-discard carrier, plus the `interrupted` flag.
//! Answers questions about what it holds and releases it; `lifecycle` prepares, revalidates and
//! retires it.

use std::path::Path;
use std::sync::{Arc, Mutex};

use uuid::Uuid;

pub(crate) struct LifecycleSourceIdentity {
    pub(super) id: Uuid,
    pub(super) token: Uuid,
    pub(super) version: u64,
    pub(super) saved_cwd: String,
    pub(super) directory: crate::path_identity::VerifiedPathIdentity,
    pub(super) replica: Option<crate::path_identity::VerifiedPathIdentity>,
}

pub(crate) enum LifecycleTargetLease {
    Keyed {
        key: String,
        destination: crate::path_identity::VerifiedPathIdentity,
        gate: Arc<crate::api::message_store::PtyInputTargetGate>,
        exact: crate::api::message_store::PtyInputTargetGuard,
        stripe: crate::api::message_store::PtyInputStripeGuard,
    },
    VerifiedNoReplica {
        destination: crate::path_identity::VerifiedPathIdentity,
    },
    MissingSource {
        requested: Uuid,
    },
}

pub(crate) struct LifecycleEntryAuthority {
    pub(super) lease: LifecycleTargetLease,
    pub(super) source: Option<LifecycleSourceIdentity>,
    pub(super) root_request: bool,
    pub(super) operation: Uuid,
    pub(super) reservation: Mutex<Option<crate::pty::manager::CreateOwnerReservation>>,
    pub(crate) interrupted: std::sync::atomic::AtomicBool,
    pub(super) discard: Option<crate::config::sessions_persistence::PublishedCarrier>,
    pub(crate) tracker: Option<crate::pty::manager::ResponseCloseState>,
}

impl std::fmt::Debug for LifecycleEntryAuthority {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LifecycleEntryAuthority")
            .field("operation", &self.operation)
            .finish_non_exhaustive()
    }
}

impl LifecycleEntryAuthority {
    pub(crate) fn release(self) -> bool {
        let claim = match self.reservation.lock() {
            Ok(mut claim) => claim.take(),
            Err(_) => return false,
        };
        let claimed = claim.is_some();
        let tracker = self.tracker.clone();
        drop(claim);
        drop(self);
        // Drop's with_inner error permanently latches tracker failure. A
        // positive health query after actual Drop proves that release;
        // false/unknown keeps this entry unsafe without inspecting newer claims.
        !claimed || tracker.is_some_and(|tracker| tracker.is_healthy())
    }
    pub(crate) fn has_owned_claim(&self) -> bool {
        self.reservation.lock().is_ok_and(|claim| claim.is_some())
    }

    pub(super) fn destination(&self) -> Option<&crate::path_identity::VerifiedPathIdentity> {
        match &self.lease {
            LifecycleTargetLease::Keyed { destination, .. }
            | LifecycleTargetLease::VerifiedNoReplica { destination } => Some(destination),
            LifecycleTargetLease::MissingSource { .. } => None,
        }
    }

    pub(super) fn physical_identity_is_current(&self) -> bool {
        let matches = |expected: &crate::path_identity::VerifiedPathIdentity| {
            crate::path_identity::verify_directory(&expected.canonical_path).is_ok_and(|actual| {
                actual.object_id == expected.object_id
                    && actual.canonical_path == expected.canonical_path
            })
        };
        self.destination().is_some_and(matches)
            && self.source.as_ref().is_none_or(|source| {
                matches(&source.directory) && source.replica.as_ref().is_none_or(matches)
            })
    }

    pub(crate) fn target_ownership(
        &self,
    ) -> Result<Option<crate::api::message_store::PtyInputTargetOwnership<'_>>, String> {
        match &self.lease {
            LifecycleTargetLease::Keyed {
                key,
                gate,
                stripe,
                exact,
                ..
            } => gate
                .target_ownership(key, stripe, exact)
                .map(Some)
                .map_err(|_| "invalidTargetCreateOwnership".to_string()),
            _ => Ok(None),
        }
    }

    pub(crate) fn validates_destination(&self, cwd: &str, key: Option<&str>) -> bool {
        let Some(expected) = self.destination() else {
            return false;
        };
        let Ok(current) = crate::path_identity::verify_directory(Path::new(cwd)) else {
            return false;
        };
        if current.object_id != expected.object_id
            || current.canonical_path != expected.canonical_path
        {
            return false;
        }
        match &self.lease {
            LifecycleTargetLease::Keyed { key: actual, .. } => key == Some(actual.as_str()),
            LifecycleTargetLease::VerifiedNoReplica { .. } => key.is_none(),
            LifecycleTargetLease::MissingSource { .. } => false,
        }
    }
}
