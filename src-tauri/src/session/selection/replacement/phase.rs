//! Ordered two-track milestone state for `ReplacementProgress`.
//!
//! Replaces seven monotonic `bool` fields (`activity_completed`, `retired`,
//! `retirement_cleanup_completed`, `preparing_released`, `rollback_completed`,
//! `work_transferred`, `reservations_released`) with a closed ten-state enum so
//! commit and rollback milestones cannot mix or advance out of order.
//! Has no dependency on `super` or any external crate.

/// Strictly ordered lifecycle milestones of an owned session replacement.
///
/// Two mutually exclusive tracks branch from `Initial`:
/// - Commit: `Initial` -> `ActivityCompleted` -> `Retired` ->
///   `RetirementCleaned` -> `PreparingReleased` -> `WorkTransferred` -> `Settled`.
/// - Rollback: `Initial` -> `RollbackPreparingReleased` -> `RolledBack` ->
///   `RollbackSettled`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum ReplacementPhase {
    #[default]
    Initial,
    ActivityCompleted,
    Retired,
    RetirementCleaned,
    PreparingReleased,
    WorkTransferred,
    Settled,
    RollbackPreparingReleased,
    RolledBack,
    RollbackSettled,
}

impl ReplacementPhase {
    fn advance(&mut self, from: Self, to: Self) -> bool {
        if *self == from {
            *self = to;
            true
        } else {
            false
        }
    }

    pub(crate) fn mark_activity_completed(&mut self) -> bool {
        self.advance(Self::Initial, Self::ActivityCompleted)
    }

    pub(crate) fn mark_retired(&mut self) -> bool {
        self.advance(Self::ActivityCompleted, Self::Retired)
    }

    pub(crate) fn mark_retirement_cleanup_completed(&mut self) -> bool {
        self.advance(Self::Retired, Self::RetirementCleaned)
    }

    pub(crate) fn mark_commit_preparing_released(&mut self) -> bool {
        self.advance(Self::RetirementCleaned, Self::PreparingReleased)
    }

    pub(crate) fn mark_work_transferred(&mut self) -> bool {
        self.advance(Self::PreparingReleased, Self::WorkTransferred)
    }

    pub(crate) fn mark_reservations_released(&mut self) -> bool {
        self.advance(Self::WorkTransferred, Self::Settled)
    }

    pub(crate) fn mark_rollback_preparing_released(&mut self) -> bool {
        self.advance(Self::Initial, Self::RollbackPreparingReleased)
    }

    pub(crate) fn mark_rolled_back(&mut self) -> bool {
        self.advance(Self::RollbackPreparingReleased, Self::RolledBack)
    }

    pub(crate) fn mark_rollback_settled(&mut self) -> bool {
        self.advance(Self::RolledBack, Self::RollbackSettled)
    }

    #[cfg(test)]
    pub(crate) const fn activity_completed(self) -> bool {
        matches!(
            self,
            Self::ActivityCompleted
                | Self::Retired
                | Self::RetirementCleaned
                | Self::PreparingReleased
                | Self::WorkTransferred
                | Self::Settled
        )
    }

    pub(crate) const fn retired(self) -> bool {
        matches!(
            self,
            Self::Retired
                | Self::RetirementCleaned
                | Self::PreparingReleased
                | Self::WorkTransferred
                | Self::Settled
        )
    }

    pub(crate) const fn retirement_cleanup_completed(self) -> bool {
        matches!(
            self,
            Self::RetirementCleaned
                | Self::PreparingReleased
                | Self::WorkTransferred
                | Self::Settled
        )
    }

    pub(crate) const fn is_commit_preparing_released(self) -> bool {
        matches!(
            self,
            Self::PreparingReleased | Self::WorkTransferred | Self::Settled
        )
    }

    pub(crate) const fn preparing_released(self) -> bool {
        matches!(
            self,
            Self::PreparingReleased
                | Self::WorkTransferred
                | Self::Settled
                | Self::RollbackPreparingReleased
                | Self::RolledBack
                | Self::RollbackSettled
        )
    }

    pub(crate) const fn rollback_completed(self) -> bool {
        matches!(self, Self::RolledBack | Self::RollbackSettled)
    }

    pub(crate) const fn work_transferred(self) -> bool {
        matches!(
            self,
            Self::WorkTransferred | Self::Settled | Self::RollbackSettled
        )
    }

    pub(crate) const fn reservations_released(self) -> bool {
        matches!(self, Self::Settled | Self::RollbackSettled)
    }
}
