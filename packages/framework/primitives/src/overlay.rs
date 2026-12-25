//! Shared top-layer overlay primitives: [`CloseLatch`] deduplication and canonical [`Overlay`]
//! core-table binding (`OverlayLayer`, `OverlayFlags::OPEN`, `"close"` event routing).

use nativeview_reactive::{create_effect, untrack, Callback, CopyProp, Signal, StoredValue};
use nativeview_tables::tables::{Overlay, OverlayFlags, OverlayLayer};
use nativeview_view::{table_effect, AnyModifier, ControlledSignal, ModifierList, Node, Prop};

/// Latched open state of an overlay, reporting `on_open_change(false)` at most once per open
/// period across app triggers, backdrop clicks, and runtime close requests (`Escape` / Back).
#[derive(Clone, Copy)]
pub struct CloseLatch {
    open: CopyProp<bool>,
    close_pending: StoredValue<bool>,
    reconcile_tick: Signal<u32>,
}

/// Tracks reactive `open` transitions (`on_transition(is_open)`) and deduplicates same-batch
/// close requests.
pub fn use_close_latch_with(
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
    }
}

/// [`use_close_latch_with`] without a transition callback.
#[inline]
pub fn use_close_latch(open: CopyProp<bool>) -> CloseLatch {
    use_close_latch_with(open, |_| {})
}

impl CloseLatch {
    /// `true` while the overlay is open and has not already emitted a close in this batch.
    #[inline]
    pub fn is_open(self) -> bool {
        untrack(|| self.open.get()) && !self.close_pending.get()
    }

    /// Invokes `on_close` once per open period; returns `true` if this call closed the overlay.
    pub fn close(self, on_close: impl FnOnce()) -> bool {
        if !self.is_open() {
            return false;
        }
        self.close_pending.set(true);
        on_close();
        if let Ok(cur) = self.reconcile_tick.try_peek() {
            let _ = self.reconcile_tick.try_set(cur.wrapping_add(1));
        }
        true
    }

    /// Reports `on_open_change(false)` at most once per open period; returns `true` if this call
    /// closed the overlay.
    pub fn close_callback(self, on_open_change: Option<Callback<bool>>) -> bool {
        self.close(move || {
            if let Some(handler) = on_open_change {
                let _ = handler.try_call(false);
            }
        })
    }

    /// Trigger toggle: closes through the latch when open, or requests opening via
    /// `on_open_change(true)` when closed.
    pub fn toggle_callback(self, on_open_change: Option<Callback<bool>>) {
        if self.is_open() {
            let _ = self.close_callback(on_open_change);
        } else if let Some(handler) = on_open_change {
            let _ = handler.try_call(true);
        }
    }

    /// Drives the controlled `open` state: opening sets it (when closed); closing goes through
    /// [`Self::close`] so it is reported once per open period.
    pub fn set_open(self, open: &ControlledSignal<bool>, next: bool) {
        if next {
            if !untrack(|| open.get()) {
                open.set(true);
            }
        } else {
            let sig = open.clone();
            let _ = self.close(move || sig.set(false));
        }
    }
}

/// Builds a modifier list attaching a canonical `Overlay` core table row (`layer`,
/// `OverlayFlags::OPEN`, `CLOSE_ON_ESCAPE`, `LIGHT_DISMISS`).
pub fn overlay_modifiers(
    layer: OverlayLayer,
    open: CopyProp<bool>,
    close_on_escape: CopyProp<bool>,
    close_on_backdrop: CopyProp<bool>,
) -> ModifierList {
    let mut mods = ModifierList::new();
    let flags_prop = Prop::Derived(Box::new(move || {
        let mut flags = OverlayFlags::empty();
        if open.get() {
            flags |= OverlayFlags::OPEN;
        }
        if close_on_escape.get() {
            flags |= OverlayFlags::CLOSE_ON_ESCAPE;
        }
        if close_on_backdrop.get() {
            flags |= OverlayFlags::LIGHT_DISMISS;
        }
        flags
    }));
    mods.push(AnyModifier::new(table_effect(flags_prop, move |tx, node, flags| {
        tx.edit::<Overlay>(node).layer(layer).options(*flags);
    })));
    mods
}

/// Wires the canonical `"close"` custom event listener onto an overlay [`Node`].
#[inline]
pub fn with_overlay_close(node: Node, open: CopyProp<bool>, on_close: Callback<()>) -> Node {
    node.on_custom("close", move |_| {
        if untrack(|| open.get()) {
            let _ = on_close.try_call(());
        }
    })
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use nativeview_reactive::{batch, CopyProp, FlushMode, ReactiveRuntime, Signal};

    use super::*;

    #[test]
    fn close_latch_deduplicates_reentrant_close_outside_batch_and_recovers_after_veto() {
        let rt = ReactiveRuntime::with_flush_mode(FlushMode::Auto);
        let _guard = rt.enter();
        let open = Signal::new(true);
        let latch = use_close_latch(CopyProp::from_signal(open));
        let calls = Rc::new(Cell::new(0u32));

        // 1. Re-entrant close inside `on_close` outside any batch (parent vetoes close).
        let calls_outer = Rc::clone(&calls);
        let closed = latch.close(|| {
            calls_outer.set(calls_outer.get() + 1);
            let nested = latch.close(|| {
                calls_outer.set(calls_outer.get() + 100);
            });
            assert!(!nested, "re-entrant close inside on_close must be deduplicated");
        });
        assert!(closed);
        assert_eq!(calls.get(), 1);
        // After parent vetoed (`open` still true), reconcile cleared `close_pending` so a later
        // close attempt succeeds.
        assert!(latch.is_open());

        // 2. Two closes inside the same batch fire `on_close` once.
        batch(|| {
            assert!(latch.close(|| {
                calls.set(calls.get() + 1);
                open.set(false);
            }));
            assert!(!latch.close(|| {
                calls.set(calls.get() + 100);
            }));
        });
        assert_eq!(calls.get(), 2);
        assert!(!latch.is_open());
    }

    #[test]
    fn close_latch_does_not_panic_when_on_close_disposes_its_scope() {
        use nativeview_reactive::{create_child_scope, current_scope_id, dispose_scope, in_scope};

        let rt = ReactiveRuntime::with_flush_mode(FlushMode::Auto);
        let _guard = rt.enter();
        let parent = current_scope_id();
        let child = create_child_scope(parent).expect("child scope");
        let open = Signal::new(true);
        let latch = in_scope(child, || use_close_latch(CopyProp::from_signal(open)));

        let closed = latch.close(|| {
            open.set(false);
            dispose_scope(child);
        });
        assert!(closed);
    }
}
