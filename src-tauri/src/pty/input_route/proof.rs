//! Route proof methods for `PtyAuthorityRouteProof` and `NonWritingRouteProof`,
//! including generation-checked response-close commit verification and
//! policy-preserving notice writer acquisition. Sealed capability definitions
//! and constructors remain in the parent `input_route` module.
#![cfg_attr(not(test), warn(clippy::unwrap_used, clippy::expect_used))]

use super::{
    acquire_route_lifecycle, NonWritingRouteProof, PtyAuthorityRouteProof, PtyInputPermit,
    RouteRegistry,
};
use crate::errors::AppError;
use crate::pty::backend_kind::SessionBackendKind;
use crate::pty::response_close::{
    DetachedWork, ResponseCloseError, ResponseCloseState, ResponseCloseTicket, WorkMark,
};
use std::sync::{Arc, TryLockError};
use uuid::Uuid;

#[cfg(test)]
static ROUTE_REGISTRY_WOULD_BLOCK: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

#[cfg(test)]
type NoticeBarrier = (
    tokio::sync::oneshot::Sender<()>,
    tokio::sync::oneshot::Receiver<()>,
);

#[cfg(test)]
static NOTICE_PRE_PREPARE_BARRIER: std::sync::Mutex<Option<NoticeBarrier>> =
    std::sync::Mutex::new(None);

#[cfg(test)]
async fn pause_notice_pre_prepare_barrier() {
    let barrier = NOTICE_PRE_PREPARE_BARRIER
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .take();
    if let Some((entered, release)) = barrier {
        let _ = entered.send(());
        let _ = release.await;
    }
}

impl PtyAuthorityRouteProof {
    pub(crate) fn try_commit_observed(
        &self,
        state: &ResponseCloseState,
        ticket: &ResponseCloseTicket,
        now: std::time::Instant,
        work: DetachedWork,
        mark: WorkMark,
        validated_busy: &mut Option<DetachedWork>,
    ) -> Result<Uuid, ResponseCloseError> {
        let (session_id, generation, backend) = ticket.route_identity();
        if self.session_id != session_id || self.route_generation != generation {
            return Err(ResponseCloseError::Unknown);
        }
        let _lifecycle = match self.route_lifecycle.try_lock() {
            Ok(guard) => guard,
            Err(_error) => return Err(ResponseCloseError::Unavailable),
        };
        let registry = match self.route_registry.try_lock() {
            Ok(registry) => registry,
            Err(TryLockError::WouldBlock) => {
                #[cfg(test)]
                ROUTE_REGISTRY_WOULD_BLOCK.store(true, std::sync::atomic::Ordering::Release);
                return Err(ResponseCloseError::Unavailable);
            }
            Err(TryLockError::Poisoned(_)) => return Err(ResponseCloseError::Unavailable),
        };
        if !registry
            .routes
            .get(&self.session_id)
            .is_some_and(|route| route.generation == self.route_generation && route.kind == backend)
        {
            return Err(ResponseCloseError::Unknown);
        }
        state.try_commit_observed(ticket, now, work, mark, validated_busy)
    }

    pub(crate) async fn acquire_notice_writer(
        &self,
        expected_generation: u64,
        response_close: &ResponseCloseState,
    ) -> Result<PtyInputPermit, AppError> {
        if self.route_generation != expected_generation {
            return Err(AppError::PtyError("stale_pty_route".to_string()));
        }
        #[cfg(test)]
        pause_notice_pre_prepare_barrier().await;
        let registry = RouteRegistry {
            state: Arc::clone(&self.route_registry),
        };
        let prep = registry.prepare(self.session_id, response_close)?;
        if prep.generation != expected_generation {
            return Err(AppError::PtyError("stale_pty_route".to_string()));
        }
        prep.preserve_policy().acquire().await
    }

    pub(crate) fn lock_verified<'a>(
        &'a self,
        expected_kind: SessionBackendKind,
        expected_cwd: &crate::path_identity::VerifiedPathIdentity,
        expected_replica: Option<&crate::path_identity::VerifiedPathIdentity>,
    ) -> Result<std::sync::MutexGuard<'a, ()>, AppError> {
        let lifecycle_guard = acquire_route_lifecycle(&self.route_lifecycle)?;
        {
            let registry = self
                .route_registry
                .lock()
                .map_err(|_error| AppError::PtyError("route_registry_poisoned".to_string()))?;
            let current = registry
                .routes
                .get(&self.session_id)
                .ok_or_else(|| AppError::SessionNotFound(self.session_id.to_string()))?;
            let cwd_matches = current
                .canonical_cwd_identity
                .as_ref()
                .is_some_and(|identity| crate::path_identity::same_object(identity, expected_cwd));
            let replica_matches = match (current.verified_replica_anchor.as_ref(), expected_replica)
            {
                (Some(current), Some(expected)) => {
                    crate::path_identity::same_object(current, expected)
                }
                (None, None) => true,
                _ => false,
            };
            if current.generation != self.route_generation
                || current.kind != expected_kind
                || !cwd_matches
                || !replica_matches
            {
                return Err(AppError::PtyError("stale_pty_route".to_string()));
            }
        }
        Ok(lifecycle_guard)
    }

    #[cfg(test)]
    pub(crate) fn try_commit_response_close(
        &self,
        state: &ResponseCloseState,
        ticket: &ResponseCloseTicket,
        now: std::time::Instant,
    ) -> Result<Uuid, ResponseCloseError> {
        let mut ignored = None;
        let mark = WorkMark {
            session_id: ticket.session_id,
            nonce: ticket.nonce,
            work_epoch: ticket.work_epoch,
            sequence: 0,
        };
        self.try_commit_observed(state, ticket, now, DetachedWork::Clear, mark, &mut ignored)
    }

    #[cfg(test)]
    pub(crate) fn hold_route_registry_for_test(
        &self,
    ) -> (
        std::sync::mpsc::Receiver<()>,
        std::sync::mpsc::Sender<()>,
        std::thread::JoinHandle<()>,
    ) {
        let registry = Arc::clone(&self.route_registry);
        let (entered_tx, entered_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        let handle = std::thread::spawn(move || {
            let _guard = registry
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let _ = entered_tx.send(());
            let _ = release_rx.recv_timeout(std::time::Duration::from_secs(30));
        });
        (entered_rx, release_tx, handle)
    }

    #[cfg(test)]
    pub(crate) fn take_route_registry_would_block_for_test() -> bool {
        ROUTE_REGISTRY_WOULD_BLOCK.swap(false, std::sync::atomic::Ordering::AcqRel)
    }

    #[cfg(test)]
    pub(crate) fn arm_notice_pre_prepare_barrier_for_test(
        entered: tokio::sync::oneshot::Sender<()>,
        release: tokio::sync::oneshot::Receiver<()>,
    ) {
        let previous = NOTICE_PRE_PREPARE_BARRIER
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .replace((entered, release));
        assert!(previous.is_none(), "notice pre-prepare barrier armed");
    }

    #[cfg(test)]
    pub(crate) fn clear_notice_pre_prepare_barrier_for_test() {
        let _ = NOTICE_PRE_PREPARE_BARRIER
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
    }
}

impl NonWritingRouteProof {
    pub(crate) fn backend_kind(&self) -> SessionBackendKind {
        self.route_kind
    }

    pub(crate) fn saved_cwd(&self) -> &crate::path_identity::VerifiedPathIdentity {
        &self.saved_cwd
    }

    pub(crate) fn saved_cwd_matches_path(&self, path: &std::path::Path) -> bool {
        crate::path_identity::verify_directory(path)
            .is_ok_and(|actual| crate::path_identity::same_object(&actual, &self.saved_cwd))
    }

    pub(crate) fn saved_replica(&self) -> Option<&crate::path_identity::VerifiedPathIdentity> {
        self.saved_replica.as_ref()
    }

    pub(crate) fn matches_requester_route(
        &self,
        expected_kind: SessionBackendKind,
        expected_cwd: &crate::path_identity::VerifiedPathIdentity,
        expected_replica: Option<&crate::path_identity::VerifiedPathIdentity>,
    ) -> bool {
        let Ok(registry) = self.route_registry.lock() else {
            return false;
        };
        registry
            .routes
            .get(&self.session_id)
            .is_some_and(|current| {
                let replica_matches = match (
                    current.verified_replica_anchor.as_ref(),
                    self.saved_replica.as_ref(),
                    expected_replica,
                ) {
                    (Some(current), Some(saved), Some(expected)) => {
                        crate::path_identity::same_object(current, saved)
                            && crate::path_identity::same_object(current, expected)
                    }
                    (None, None, None) => true,
                    _ => false,
                };
                current.generation == self.route_generation
                    && current.kind == self.route_kind
                    && current.kind == expected_kind
                    && current
                        .canonical_cwd_identity
                        .as_ref()
                        .is_some_and(|identity| {
                            crate::path_identity::same_object(identity, expected_cwd)
                                && crate::path_identity::same_object(identity, &self.saved_cwd)
                        })
                    && replica_matches
            })
    }

    pub(crate) fn lock_verified<'a>(
        &'a self,
        expected_kind: SessionBackendKind,
        expected_cwd: &crate::path_identity::VerifiedPathIdentity,
        expected_replica: &crate::path_identity::VerifiedPathIdentity,
    ) -> Result<std::sync::MutexGuard<'a, ()>, AppError> {
        let lifecycle_guard = acquire_route_lifecycle(&self.route_lifecycle)?;
        {
            let registry = match self.route_registry.lock() {
                Ok(registry) => registry,
                Err(_) => return Err(AppError::PtyError("route_registry_poisoned".into())),
            };
            let Some(current) = registry.routes.get(&self.session_id) else {
                return Err(AppError::PtyError("stale_pty_route".into()));
            };
            let cwd_matches = current
                .canonical_cwd_identity
                .as_ref()
                .is_some_and(|identity| {
                    crate::path_identity::same_object(identity, expected_cwd)
                        && crate::path_identity::same_object(identity, &self.saved_cwd)
                });
            let replica_matches =
                current
                    .verified_replica_anchor
                    .as_ref()
                    .is_some_and(|identity| {
                        crate::path_identity::same_object(identity, expected_replica)
                            && self.saved_replica.as_ref().is_some_and(|saved| {
                                crate::path_identity::same_object(identity, saved)
                            })
                    });
            if current.generation != self.route_generation
                || current.kind != self.route_kind
                || current.kind != expected_kind
                || !cwd_matches
                || !replica_matches
            {
                return Err(AppError::PtyError("stale_pty_route".into()));
            }
        }
        Ok(lifecycle_guard)
    }

    pub(crate) fn matches_current(
        &self,
        expected_kind: SessionBackendKind,
        expected_cwd: &crate::path_identity::VerifiedPathIdentity,
        expected_replica: &crate::path_identity::VerifiedPathIdentity,
    ) -> bool {
        let Ok(registry) = self.route_registry.lock() else {
            return false;
        };
        registry
            .routes
            .get(&self.session_id)
            .is_some_and(|current| {
                current.generation == self.route_generation
                    && current.kind == self.route_kind
                    && current.kind == expected_kind
                    && current
                        .canonical_cwd_identity
                        .as_ref()
                        .is_some_and(|identity| {
                            crate::path_identity::same_object(identity, expected_cwd)
                                && crate::path_identity::same_object(identity, &self.saved_cwd)
                        })
                    && current
                        .verified_replica_anchor
                        .as_ref()
                        .is_some_and(|identity| {
                            crate::path_identity::same_object(identity, expected_replica)
                                && self.saved_replica.as_ref().is_some_and(|saved| {
                                    crate::path_identity::same_object(identity, saved)
                                })
                        })
            })
    }
}
