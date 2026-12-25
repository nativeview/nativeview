//! Overlay close-latch helpers re-exported from [`nativeview_primitives::overlay`], plus
//! [`ModalCloseLatch`] which pairs [`CloseLatch`] with a [`ModalShortcutBarrier`].

use nativeview_reactive::{Callback, CopyProp};

pub use nativeview_primitives::overlay::{use_close_latch_with, CloseLatch};

#[cfg(feature = "shortcuts")]
use crate::shortcuts::{use_modal_shortcut_barrier, ModalShortcutBarrier};

/// Latched open state for modal overlays, composing [`CloseLatch`] from `nativeview-primitives`
/// with a [`ModalShortcutBarrier`] so closing the modal releases its shortcut barrier atomically.
#[derive(Clone, Copy)]
pub struct ModalCloseLatch {
    latch: CloseLatch,
    #[cfg(feature = "shortcuts")]
    barrier: ModalShortcutBarrier,
}

/// [`use_close_latch_with`] for a modal: also mounts its [`ModalShortcutBarrier`] over the calling
/// component's subtree, released by [`ModalCloseLatch::close`] as the close is reported.
pub fn use_modal_close_latch_with(
    open: CopyProp<bool>,
    on_transition: impl Fn(bool) + 'static,
) -> ModalCloseLatch {
    let latch = use_close_latch_with(open, on_transition);
    #[cfg(feature = "shortcuts")]
    let barrier = use_modal_shortcut_barrier(open);
    ModalCloseLatch {
        latch,
        #[cfg(feature = "shortcuts")]
        barrier,
    }
}

impl ModalCloseLatch {
    /// `true` while the modal is open and has not already emitted a close in the current batch.
    #[inline]
    pub fn is_open(self) -> bool {
        self.latch.is_open()
    }

    /// Reports `on_open_change(false)` at most once per open period and releases the modal's
    /// shortcut barrier. Returns `true` when this call closed the modal.
    pub fn close(self, on_open_change: Option<Callback<bool>>) -> bool {
        self.latch.close(move || {
            #[cfg(feature = "shortcuts")]
            self.barrier.release();
            if let Some(handler) = on_open_change {
                let _ = handler.try_call(false);
            }
        })
    }

    /// Trigger toggle: closes through the latch, or requests opening.
    pub fn toggle(self, on_open_change: Option<Callback<bool>>) {
        if self.is_open() {
            let _ = self.close(on_open_change);
        } else if let Some(handler) = on_open_change {
            let _ = handler.try_call(true);
        }
    }
}
