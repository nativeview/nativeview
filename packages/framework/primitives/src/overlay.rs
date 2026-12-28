//! Shared top-layer overlay primitives: [`CloseLatch`] deduplication and canonical [`Overlay`]
//! core-table binding (`OverlayLayer`, `OverlayFlags::OPEN`, `"close"` event routing).

use nativeview_reactive::{
    Callback, CopyProp, ScopeId, Signal, StoredValue, create_effect, current_scope_id,
    is_scope_alive, untrack,
};
use nativeview_tables::tables::{Overlay, OverlayFlags, OverlayLayer, Side};
use nativeview_view::{AnyModifier, ControlledSignal, ModifierList, Node, Prop, table_effect};

/// Latched open state of an overlay, reporting `on_open_change(false)` at most once per open
/// period across app triggers, backdrop clicks, and runtime close requests (`Escape` / Back).
#[derive(Clone, Copy)]
pub struct CloseLatch {
    open: CopyProp<bool>,
    owner_scope: ScopeId,
    close_pending: StoredValue<bool>,
    #[cfg(feature = "overlays")]
    origin_focus: StoredValue<Option<String>>,
    reconcile_tick: Signal<u32>,
}

/// Tracks reactive `open` transitions (`on_transition(is_open)`) and deduplicates same-batch
/// close requests.
pub fn use_close_latch_with(
    open: CopyProp<bool>,
    on_transition: impl Fn(bool) + 'static,
) -> CloseLatch {
    #[cfg(feature = "overlays")]
    crate::hover_intent::ensure_surface_focus_suppression();
    let owner_scope = current_scope_id();
    let was_open = StoredValue::new(false);
    let close_pending = StoredValue::new(false);
    #[cfg(feature = "overlays")]
    let origin_focus = StoredValue::new(Option::<String>::None);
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
            #[cfg(feature = "overlays")]
            if cur {
                let _ = origin_focus.try_set(crate::focus::current_focused_id());
            }
            untrack(|| on_transition(cur));
        }
    });

    CloseLatch {
        open,
        owner_scope,
        close_pending,
        #[cfg(feature = "overlays")]
        origin_focus,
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
        if !is_scope_alive(self.owner_scope) {
            return false;
        }
        untrack(|| self.open.get()) && !self.close_pending.try_with(|v| *v).unwrap_or(true)
    }

    /// Invokes `on_close` once per open period; returns `true` if this call closed the overlay.
    pub fn close(self, on_close: impl FnOnce()) -> bool {
        if !self.is_open() {
            return false;
        }
        let _ = self.close_pending.try_write(|v| *v = true);
        #[cfg(feature = "overlays")]
        let before_focus = crate::focus::current_focused_id();
        on_close();
        #[cfg(feature = "overlays")]
        {
            let still_open = is_scope_alive(self.owner_scope) && untrack(|| self.open.get());
            if !still_open {
                // Arm surface+target-bound suppression ONLY when a concrete restoration target is
                // known (either moved synchronously inside `on_close`, or captured as the overlay's
                // pre-open focus origin). Never emit a thread-global or untargeted wildcard; async
                // `FocusTrap` restoration arms its own exact target via
                // `notify_focus_scope_restored`.
                let after_focus = crate::focus::current_focused_id();
                let restored_target = after_focus
                    .filter(|a| Some(a) != before_focus.as_ref())
                    .or_else(|| self.origin_focus.try_with(Clone::clone).ok().flatten());
                if let Some(target) = restored_target {
                    crate::hover_intent::suppress_focus_return_for(
                        nativeview_timer::now_ms(),
                        Some(target),
                    );
                }
            }
        }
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
        let is_open = open.get();
        let esc = close_on_escape.get();
        let bd = close_on_backdrop.get();
        if is_open {
            flags |= OverlayFlags::OPEN;
        }
        if esc {
            flags |= OverlayFlags::CLOSE_ON_ESCAPE;
        }
        if bd {
            flags |= OverlayFlags::LIGHT_DISMISS;
        }
        if is_open && !esc && !bd && matches!(layer, OverlayLayer::Popover | OverlayLayer::Menu) {
            flags |= OverlayFlags::MANUAL;
        }
        flags
    }));
    mods.push(AnyModifier::new(table_effect(
        flags_prop,
        move |tx, node, flags| {
            tx.edit::<Overlay>(node).layer(layer).options(*flags);
        },
    )));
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

/// Returns an inward `(tx, ty)` displacement vector of magnitude `distance_px` pointing away
/// from `side` (e.g. `Bottom -> (0, -distance_px)`, `Left -> (distance_px, 0)`).
#[cfg_attr(not(any(feature = "overlays", feature = "button")), allow(dead_code))]
#[inline]
pub(crate) const fn side_inward_offset(side: Side, distance_px: f32) -> (f32, f32) {
    match side {
        Side::Top => (0.0, distance_px),
        Side::Bottom => (0.0, -distance_px),
        Side::Left => (distance_px, 0.0),
        Side::Right => (-distance_px, 0.0),
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use nativeview_reactive::{CopyProp, FlushMode, ReactiveRuntime, Signal, batch};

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
            assert!(
                !nested,
                "re-entrant close inside on_close must be deduplicated"
            );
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
    fn close_latch_does_not_panic_when_on_close_disposes_derived_prop_scope() {
        use nativeview_reactive::{create_child_scope, current_scope_id, dispose_scope, in_scope};

        let rt = ReactiveRuntime::with_flush_mode(FlushMode::Auto);
        let _guard = rt.enter();
        let parent = current_scope_id();
        let child = create_child_scope(parent).expect("child scope");
        let latch = in_scope(child, || {
            let open = Signal::new(true);
            let derived = CopyProp::from_derived(move || open.get());
            use_close_latch(derived)
        });

        let closed = latch.close(|| {
            dispose_scope(child);
        });
        assert!(closed);
        assert!(!latch.is_open());
    }
}
