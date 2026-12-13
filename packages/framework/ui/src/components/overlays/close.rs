//! [`CloseLatch`]: reports an overlay's close to `on_open_change(false)` exactly once per open
//! period, whichever path initiated it: the app (trigger, item selection) or a target-only
//! `close` (light dismiss, a runtime close request for `Escape` / Back, a bridged browser close,
//! `popovertargetaction=hide`).

use nativeview_reactive::{create_effect, untrack, Callback, CopyProp, Signal, StoredValue};

#[cfg(feature = "shortcuts")]
use crate::shortcuts::{use_modal_shortcut_barrier, ModalShortcutBarrier};

/// Latched open state of an overlay, synchronized with its reactive `open` prop via a fine-grained
/// effect.
///
/// Prop transitions (`false -> true` / `true -> false`) are tracked separately from same-batch
/// close deduplication (`close_pending`) so a controlled parent that vetoes `on_open_change(false)`
/// (or omits `on_open_change`) self-heals on the next reconcile without permanently wedging the
/// latch or spuriously re-triggering open transitions.
#[derive(Clone, Copy)]
pub(crate) struct CloseLatch {
    open: CopyProp<bool>,
    close_pending: StoredValue<bool>,
    reconcile_tick: Signal<u32>,
    /// A modal's shortcut barrier ([`use_modal_close_latch`]), released by [`Self::close`].
    #[cfg(feature = "shortcuts")]
    barrier: Option<ModalShortcutBarrier>,
}

/// Tracks reactive `open` prop transitions (`on_transition(is_open)`) and deduplicates same-batch
/// close requests.
pub(crate) fn use_close_latch_with(
    open: CopyProp<bool>,
    on_transition: impl Fn(bool) + 'static,
) -> CloseLatch {
    let was_open = StoredValue::new(false);
    let close_pending = StoredValue::new(false);
    let reconcile_tick = Signal::new(0u32);

    create_effect(move || {
        let _ = reconcile_tick.get();
        let cur = open.get();
        let prev = was_open.get();
        if close_pending.get() {
            close_pending.set(false);
        }
        if prev != cur {
            was_open.set(cur);
            untrack(|| on_transition(cur));
        }
    });

    CloseLatch {
        open,
        close_pending,
        reconcile_tick,
        #[cfg(feature = "shortcuts")]
        barrier: None,
    }
}

/// [`use_close_latch_with`] without a transition callback.
#[inline]
pub(crate) fn use_close_latch(open: CopyProp<bool>) -> CloseLatch {
    use_close_latch_with(open, |_| {})
}

/// [`use_close_latch_with`] for a modal: also mounts its [`ModalShortcutBarrier`] over the calling
/// component's subtree, released by [`CloseLatch::close`] as the close is reported.
pub(crate) fn use_modal_close_latch_with(
    open: CopyProp<bool>,
    on_transition: impl Fn(bool) + 'static,
) -> CloseLatch {
    #[cfg_attr(not(feature = "shortcuts"), allow(unused_mut))]
    let mut latch = use_close_latch_with(open, on_transition);
    #[cfg(feature = "shortcuts")]
    {
        latch.barrier = Some(use_modal_shortcut_barrier(open));
    }
    latch
}

impl CloseLatch {
    /// `true` while the overlay is open and has not already emitted a close in the current batch.
    #[inline]
    pub(crate) fn is_open(self) -> bool {
        untrack(|| self.open.get()) && !self.close_pending.get()
    }

    /// Reports `on_open_change(false)` unless this open period already reported a close in the
    /// current batch, so a same-batch app close (e.g. a trigger press) plus a `close` event
    /// fires once. Returns `true` when this call closed the overlay.
    pub(crate) fn close(self, on_open_change: Option<Callback<bool>>) -> bool {
        if !self.is_open() {
            return false;
        }
        self.close_pending.set(true);
        #[cfg(feature = "shortcuts")]
        if let Some(barrier) = self.barrier {
            barrier.release();
        }
        let next = self.reconcile_tick.peek().wrapping_add(1);
        let _ = self.reconcile_tick.try_set(next);
        if let Some(handler) = on_open_change {
            let _ = handler.try_call(false);
        }
        true
    }

    /// Trigger toggle: closes through the latch, or requests opening.
    pub(crate) fn toggle(self, on_open_change: Option<Callback<bool>>) {
        if self.is_open() {
            let _ = self.close(on_open_change);
        } else if let Some(handler) = on_open_change {
            let _ = handler.try_call(true);
        }
    }
}
