//! `SourceTransitionError`: why an identity source transition stopped.

#[derive(Debug, thiserror::Error)]
pub(crate) enum SourceTransitionError {
    #[error("sourceActivationRequired")]
    ActivationRequired,
    #[error("sourceTransitionPending: {operation_id}: {cause}")]
    Interrupted {
        operation_id: String,
        cause: Box<SourceTransitionError>,
    },
    #[error(transparent)]
    Coordination(#[from] crate::config::settings::SourceCoordinationError),
    #[error(transparent)]
    Pair(#[from] crate::config::settings::IdentityReferenceError),
    #[error(transparent)]
    Preparation(#[from] crate::config::settings::SourcePreparationError),
}
