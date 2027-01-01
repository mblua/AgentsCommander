//! Named stage boundaries of a source transition: `source_durable_boundary` and
//! `source_before_fence_boundary`. They do nothing in production; in tests
//! `IdentityTransitionTestControls` makes one fail or wait at a chosen stage.

#[cfg(test)]
pub(crate) type SourceDurableCutState = (Option<(&'static str, usize)>, Vec<&'static str>);

#[cfg(test)]
#[derive(Default)]
pub(crate) struct IdentityTransitionTestControls {
    uuids: std::cell::Cell<usize>,
    durable_cut: std::cell::RefCell<SourceDurableCutState>,
    fence_effect_barrier: std::cell::RefCell<Option<std::sync::Arc<std::sync::Barrier>>>,
}

#[cfg(test)]
impl IdentityTransitionTestControls {
    pub(crate) fn uuid_count(&self) -> usize {
        self.uuids.get()
    }

    pub(super) fn count_uuid(&self) {
        self.uuids.set(self.uuids.get() + 1);
    }

    pub(crate) fn configure_durable_cut(&self, cut: Option<(&'static str, usize)>) {
        *self.durable_cut.borrow_mut() = (cut, Vec::new());
    }

    pub(crate) fn durable_cut_state(&self) -> std::cell::Ref<'_, SourceDurableCutState> {
        self.durable_cut.borrow()
    }

    pub(crate) fn set_fence_effect_barrier(&self, barrier: std::sync::Arc<std::sync::Barrier>) {
        *self.fence_effect_barrier.borrow_mut() = Some(barrier);
    }

    fn take_fence_effect_barrier(&self) -> Option<std::sync::Arc<std::sync::Barrier>> {
        self.fence_effect_barrier.borrow_mut().take()
    }
}

/// Fail-only seam after real durability, outside every publisher/PAIR guard.
pub(super) fn source_durable_boundary(
    _stage: &'static str,
    #[cfg(test)] controls: &IdentityTransitionTestControls,
) -> Result<(), crate::config::settings::SourceCoordinationError> {
    #[cfg(test)]
    return {
        let mut state = controls.durable_cut.borrow_mut();
        state.1.push(_stage);
        if let Some((stage, ordinal)) = state.0 {
            if stage == _stage && state.1.iter().filter(|seen| **seen == stage).count() == ordinal {
                state.0 = None;
                return Err(crate::config::settings::SourceCoordinationError::Io(
                    format!("durable cut: {_stage}"),
                ));
            }
        }
        Ok(())
    };
    #[cfg(not(test))]
    Ok(())
}

pub(super) fn source_before_fence_boundary(
    #[cfg(test)] controls: &IdentityTransitionTestControls,
) -> Result<(), crate::config::settings::SourceCoordinationError> {
    source_durable_boundary(
        "beforeFence",
        #[cfg(test)]
        controls,
    )?;
    #[cfg(test)]
    if let Some(barrier) = controls.take_fence_effect_barrier() {
        barrier.wait();
        barrier.wait();
    }
    Ok(())
}
