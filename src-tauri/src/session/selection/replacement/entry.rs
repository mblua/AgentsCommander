//! Leaf claim state for lifecycle entry owners (`EntryRestart` and `EntryRoot`).
//!
//! Owns the `EntryClaim` state machine. Has no dependency on `super` or any
//! external crate so the module edge stays strictly one-way.

/// Lifecycle of an entry owner's target lease claim and sidecar release.
///
/// Replaces three coupled booleans (`claim_reached`, `sidecar_released`,
/// `claim_released`): the impossible combination `(claim_reached = true,
/// sidecar_released = false, claim_released = true)` cannot be represented,
/// and `settle` cannot mark a `Claimed` entry `Released` before its sidecar
/// is released.
#[derive(Clone, Copy, Default)]
pub(crate) enum EntryClaim {
    #[default]
    Unclaimed,
    Claimed,
    SidecarReleased {
        claim_reached: bool,
    },
    Released {
        sidecar_released: bool,
    },
}

impl EntryClaim {
    pub(crate) fn reached(self) -> bool {
        matches!(
            self,
            Self::Claimed
                | Self::SidecarReleased {
                    claim_reached: true
                }
        )
    }

    pub(crate) fn sidecar_released(self) -> bool {
        matches!(
            self,
            Self::SidecarReleased { .. }
                | Self::Released {
                    sidecar_released: true
                }
        )
    }

    pub(crate) fn is_released(self) -> bool {
        matches!(self, Self::Released { .. })
    }

    pub(crate) fn record_claim(&mut self, reached: bool) {
        if reached {
            *self = match *self {
                Self::Unclaimed | Self::Claimed => Self::Claimed,
                Self::SidecarReleased { .. } => Self::SidecarReleased {
                    claim_reached: true,
                },
                Self::Released { sidecar_released } => Self::Released { sidecar_released },
            };
        }
    }

    pub(crate) fn record_sidecar_release(&mut self, released: bool) {
        if released {
            *self = match *self {
                Self::Unclaimed => Self::SidecarReleased {
                    claim_reached: false,
                },
                Self::Claimed => Self::SidecarReleased {
                    claim_reached: true,
                },
                Self::SidecarReleased { claim_reached } => Self::SidecarReleased { claim_reached },
                Self::Released { .. } => Self::Released {
                    sidecar_released: true,
                },
            };
        }
    }

    pub(crate) fn settle(&mut self) {
        *self = match *self {
            Self::Unclaimed => Self::Released {
                sidecar_released: false,
            },
            Self::Claimed => Self::Claimed,
            Self::SidecarReleased { .. } => Self::Released {
                sidecar_released: true,
            },
            Self::Released { sidecar_released } => Self::Released { sidecar_released },
        };
    }
}
