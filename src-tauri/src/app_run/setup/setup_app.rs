//! The borrowed Tauri `App` that the setup hook and its helpers share.

/// The single owner of the live Tauri `App` that the setup helpers borrow.
pub(in crate::app_run) struct SetupApp<'a, A>(pub(super) &'a A);

impl<A> Clone for SetupApp<'_, A> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<A> Copy for SetupApp<'_, A> {}

impl<A> std::ops::Deref for SetupApp<'_, A> {
    type Target = A;

    fn deref(&self) -> &A {
        self.0
    }
}
