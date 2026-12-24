use super::limiter::RollingState;
#[cfg(test)]
use super::test_support::TerminalSnapshotTestState;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::Semaphore;

pub(crate) const SNAPSHOT_INGRESS_LIMIT: usize = 8;
pub(crate) const SNAPSHOT_ARTIFACT_DIRECTORY_CAP: usize = 4_096;
pub(crate) const SNAPSHOT_ARTIFACT_FILE_CAP: usize = 8_192;
pub(crate) const SNAPSHOT_ARTIFACT_TTL: Duration = Duration::from_secs(60);

pub(crate) trait TerminalSnapshotArtifactCleanupTaskScope {
    fn spawn_owned(&self, future: futures::future::BoxFuture<'static, ()>);
}

pub(crate) struct TerminalSnapshotState {
    pub(super) ingress: Arc<Semaphore>,
    pub(super) limiter: Arc<Mutex<RollingState>>,
    pub(super) artifacts: Arc<Mutex<ArtifactRegistry>>,
    pub(super) shutdown: crate::shutdown::ShutdownSignal,
    #[cfg(test)]
    pub(super) test_state: TerminalSnapshotTestState,
}

impl TerminalSnapshotState {
    pub(crate) fn new(shutdown: crate::shutdown::ShutdownSignal) -> Arc<Self> {
        Arc::new(Self {
            ingress: Arc::new(Semaphore::new(SNAPSHOT_INGRESS_LIMIT)),
            limiter: Arc::new(Mutex::new(RollingState::default())),
            artifacts: Arc::new(Mutex::new(ArtifactRegistry::default())),
            shutdown,
            #[cfg(test)]
            test_state: TerminalSnapshotTestState::default(),
        })
    }
}

#[derive(Clone)]
pub(crate) struct TrackedArtifactDirectory {
    pub(crate) identity: crate::path_identity::VerifiedPathIdentity,
    pub(crate) retained: crate::path_identity::RetainedDirectory,
}

#[derive(Clone)]
pub(crate) struct TrackedArtifactFile {
    pub(crate) directory: crate::path_identity::FileObjectId,
    pub(crate) path: PathBuf,
    pub(crate) identity: crate::path_identity::VerifiedPathIdentity,
    pub(crate) expires_at: Instant,
    #[cfg(unix)]
    pub(crate) witness: crate::path_identity::RetainedUnixFileWitness,
    #[cfg(unix)]
    pub(crate) operation_generation: u64,
    #[cfg(unix)]
    pub(crate) operation_owner: Option<u64>,
}

#[derive(Default)]
pub(crate) struct ArtifactRegistry {
    pub(crate) directories: HashMap<crate::path_identity::FileObjectId, TrackedArtifactDirectory>,
    pub(crate) files: HashMap<crate::path_identity::FileObjectId, TrackedArtifactFile>,
    pub(crate) reservations: usize,
    pub(crate) directory_reservations: HashMap<crate::path_identity::FileObjectId, usize>,
}
