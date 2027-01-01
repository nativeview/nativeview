//! View-layer reactive hooks: [`NodeRef`] / [`use_node_ref`], [`use_node_rect`], and
//! [`use_controlled_signal`].

use core::cell::Cell;
use std::rc::Rc;

use nativeview_engine::LayoutRect;
use nativeview_reactive::{
    Callback, LocalSignal, ReadSignal, create_effect_with_payload_in_scope, current_scope_id,
    on_node_cleanup_in_scope,
};
use nativeview_store::NodeId;

use crate::context::with_mount_cx;
use crate::prop::OptProp;

/// Reactive handle tracking the mounted [`NodeId`] of a [`crate::Node`] or [`crate::LeafNode`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct NodeRef {
    node: LocalSignal<Option<NodeId>>,
}

impl NodeRef {
    /// Creates a new unbound [`NodeRef`] owned by the current scope.
    #[inline]
    pub fn new() -> Self {
        Self {
            node: LocalSignal::new(None),
        }
    }

    /// Reads the bound [`NodeId`] reactively (`None` before mount or after unmount).
    #[track_caller]
    #[inline]
    pub fn get(self) -> Option<NodeId> {
        self.node.get()
    }

    /// Reads the bound [`NodeId`] without subscribing the active reactive observer.
    #[inline]
    pub fn peek(self) -> Option<NodeId> {
        self.node.peek()
    }

    /// Returns a read-only [`ReadSignal<Option<NodeId>>`] view of this ref.
    #[inline]
    pub fn read_only(self) -> ReadSignal<Option<NodeId>> {
        self.node.read_only()
    }

    /// Binds this ref to `node`.
    #[inline]
    pub(crate) fn bind(self, node: NodeId) {
        let _ = self.node.try_set(Some(node));
    }

    /// Clears this ref if it still points to `node`.
    #[inline]
    pub(crate) fn unbind(self, node: NodeId) {
        if self.node.is_alive() && self.node.peek() == Some(node) {
            let _ = self.node.try_set(None);
        }
    }
}

impl Default for NodeRef {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

/// Creates a scope-owned [`NodeRef`] bound via `.node_ref(r)` on a [`crate::Node`] or
/// [`crate::LeafNode`].
#[inline]
pub fn use_node_ref() -> NodeRef {
    NodeRef::new()
}

/// Observes the laid-out [`LayoutRect`] of the node bound to `node_ref` only while `active`
/// returns `true`.
///
/// Lazily subscribes to `LayoutEvent::Layout` when `active` becomes `true` and unregisters
/// immediately (clearing the cached rect) when `active` becomes `false`, `node_ref` rebinds, or
/// the calling scope disposes.
pub fn use_node_rect_when(
    node_ref: NodeRef,
    active: impl Fn() -> bool + 'static,
) -> ReadSignal<Option<LayoutRect>> {
    let scope = current_scope_id();
    let rect_sig = LocalSignal::new_in_scope(scope, None::<LayoutRect>);
    let writer = rect_sig.write_only();
    let bound_node: Rc<Cell<Option<NodeId>>> = Rc::new(Cell::new(None));
    let bound_for_effect = Rc::clone(&bound_node);

    create_effect_with_payload_in_scope(scope, move |payload| {
        let next_node = if active() { node_ref.get() } else { None };
        if next_node == bound_for_effect.get() {
            return;
        }
        let old = bound_for_effect.replace(next_node);
        let _ = with_mount_cx(payload, |cx| {
            if let Some(old_id) = old {
                cx.unregister_node_rect(old_id, writer);
                let _ = writer.try_set(None);
            }
            if let Some(new_id) = next_node {
                cx.register_node_rect(new_id, writer);
            }
        });
    });

    on_node_cleanup_in_scope(scope, scope, move |payload, _| {
        if let Some(bound) = bound_node.take() {
            let _ = with_mount_cx(payload, |cx| {
                cx.unregister_node_rect(bound, writer);
            });
        }
    });

    rect_sig.read_only()
}

/// Observes the laid-out [`LayoutRect`] of the node bound to `node_ref`.
///
/// Automatically subscribes to `LayoutEvent::Layout` on the bound node (syncing `Layout::LISTENERS`)
/// and unregisters cleanly when `node_ref` rebinds or the calling scope disposes.
pub fn use_node_rect(node_ref: NodeRef) -> ReadSignal<Option<LayoutRect>> {
    use_node_rect_when(node_ref, || true)
}

/// Subscribes to `event` on the surface root (`NodeId::ROOT`) while `active` returns `true`, automatically detaching when `active`
/// becomes `false` or the calling scope disposes.
///
/// `PointerMove` arrives there by bubbling, `PointerLeave` when the pointer leaves the surface.
/// Enables out-of-flow overlays (`HoverCard`, `Tooltip`) to evaluate safe-polygon hover
/// corridors across viewport gaps and background siblings without capturing pointer events.
pub fn use_root_pointer(
    event: nativeview_abi::InteractionEvent,
    active: impl Fn() -> bool + 'static,
    handler: impl Fn(&mut crate::EventCx<'_, nativeview_store::ValidatedEvent<'_>>) + 'static,
) {
    let scope = current_scope_id();
    let listener: crate::EventListener = Rc::new(handler);
    let token_cell: Rc<Cell<Option<crate::ListenerToken>>> = Rc::new(Cell::new(None));
    let token_effect = Rc::clone(&token_cell);

    create_effect_with_payload_in_scope(scope, move |payload| {
        let should_listen = active();
        let cur = token_effect.get();
        if should_listen && cur.is_none() {
            let l = Rc::clone(&listener);
            let _ = with_mount_cx(payload, |cx| {
                nativeview_tables::usage::POINTER_EVENTS.mark();
                let has_obs = cx.node_rects.has_observers(NodeId::ROOT);
                let tok = cx
                    .events
                    .add_typed_listener_with_rect_observer::<nativeview_tables::tables::Interaction>(
                        &mut cx.tx,
                        NodeId::ROOT,
                        event,
                        l,
                        scope,
                        has_obs,
                    );
                token_effect.set(Some(tok));
            });
        } else if !should_listen && let Some(tok) = token_effect.take() {
            let _ = with_mount_cx(payload, |cx| {
                nativeview_tables::usage::POINTER_EVENTS.mark();
                let has_obs = cx.node_rects.has_observers(NodeId::ROOT);
                cx.events.remove_listener_with_rect_observer(
                    &mut cx.tx,
                    NodeId::ROOT,
                    tok,
                    false,
                    has_obs,
                );
            });
        }
    });

    on_node_cleanup_in_scope(scope, scope, move |payload, _| {
        if let Some(tok) = token_cell.take() {
            let _ = with_mount_cx(payload, |cx| {
                nativeview_tables::usage::POINTER_EVENTS.mark();
                let has_obs = cx.node_rects.has_observers(NodeId::ROOT);
                cx.events.remove_listener_with_rect_observer(
                    &mut cx.tx,
                    NodeId::ROOT,
                    tok,
                    false,
                    has_obs,
                );
            });
        }
    });
}

/// Unified controlled / uncontrolled state handle returned by [`use_controlled_signal`].
pub struct ControlledSignal<T: Clone + 'static> {
    external: Option<nativeview_reactive::CopyProp<Option<T>>>,
    internal: LocalSignal<T>,
    on_change: Option<Callback<T>>,
}

impl<T: Clone + 'static> Clone for ControlledSignal<T> {
    #[inline]
    fn clone(&self) -> Self {
        *self
    }
}

impl<T: Clone + 'static> Copy for ControlledSignal<T> {}

impl<T: Clone + 'static> ControlledSignal<T> {
    /// Returns the effective value (controlled external value when `Some`, otherwise internal
    /// uncontrolled state), subscribing the active observer.
    #[track_caller]
    #[inline]
    pub fn get(self) -> T {
        if let Some(ext) = self.external
            && let Ok(Some(val)) = ext.try_with(Clone::clone)
        {
            return val;
        }
        self.internal.get()
    }

    /// Returns `true` when currently driven by a `Some` external value.
    #[track_caller]
    #[inline]
    pub fn is_controlled(self) -> bool {
        self.external
            .is_some_and(|ext| ext.try_with(Option::is_some).unwrap_or(false))
    }

    /// Requests a state transition to `next`:
    /// - Updates internal state when uncontrolled.
    /// - Always invokes `on_change(next)` if provided.
    pub fn set(self, next: T) {
        let controlled = self.external.is_some_and(|ext| {
            nativeview_reactive::untrack(|| ext.try_with(Option::is_some).unwrap_or(false))
        });
        if !controlled {
            let _ = self.internal.try_set(next.clone());
        }
        if let Some(cb) = self.on_change {
            let _ = cb.try_call(next);
        }
    }

    /// Updates the current value via `f` and forwards the result to [`Self::set`].
    pub fn update(self, f: impl FnOnce(T) -> T) {
        let cur = nativeview_reactive::untrack(|| self.get());
        self.set(f(cur));
    }
}

/// Manages controlled vs uncontrolled component state cleanly across both static and reactive
/// optional props.
///
/// When `external` evaluates to `Some(v)`, reads return `v` and writes forward to `on_change`
/// without mutating internal state; when `None`, reads/writes operate on a scope-owned
/// `LocalSignal` initialized to `default_value` and still notify `on_change`.
pub fn use_controlled_signal<T: Clone + 'static>(
    external: OptProp<T>,
    default_value: T,
    on_change: Option<Callback<T>>,
) -> ControlledSignal<T> {
    let internal = LocalSignal::new(default_value);
    let external = match external {
        OptProp::Static(None) => None,
        other => Some(other.into_copy()),
    };
    ControlledSignal {
        external,
        internal,
        on_change,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_abi::{FrameId, LayoutEvent, SurfaceId};
    use nativeview_reactive::Signal;
    use nativeview_tables::tables::Layout;

    use crate::{Node, ReactiveSurface};

    #[test]
    fn use_node_rect_when_live_rebind_clears_stale_rect_and_stops_old_node_leaks() {
        let nr_slot: Rc<Cell<Option<NodeRef>>> = Rc::default();
        let active_slot: Rc<Cell<Option<Signal<bool>>>> = Rc::default();
        let rect_slot: Rc<Cell<Option<ReadSignal<Option<LayoutRect>>>>> = Rc::default();
        let (cap_nr, cap_active, cap_rect) = (
            Rc::clone(&nr_slot),
            Rc::clone(&active_slot),
            Rc::clone(&rect_slot),
        );

        let mut surf = ReactiveSurface::new(SurfaceId::ROOT, move || {
            let nr = use_node_ref();
            let active = Signal::new(true);
            let rect = use_node_rect_when(nr, move || active.get());
            cap_nr.set(Some(nr));
            cap_active.set(Some(active));
            cap_rect.set(Some(rect));
            // Both siblings stay live for the entire test (no Match/unmount).
            Node::new()
                .child(Node::new().node_ref(nr))
                .child(Node::new())
        });

        let _ = surf.reconcile(FrameId(1));
        let root = surf.store().children(NodeId::ROOT)[0];
        let children = surf.store().children(root);
        let (n1, n2) = (children[0], children[1]);
        assert_ne!(n1, n2);
        assert!(surf.store().is_live(n1) && surf.store().is_live(n2));
        assert!(
            surf.store()
                .row::<Layout>(n1)
                .listeners()
                .contains(LayoutEvent::Layout)
        );
        assert!(
            surf.store()
                .try_row::<Layout>(n2)
                .is_none_or(|l| !l.listeners().contains(LayoutEvent::Layout))
        );

        let rect_sig = rect_slot.get().unwrap();
        assert!(surf.set_node_rect(
            n1,
            LayoutRect {
                x: 0.0,
                y: 0.0,
                width: 100.0,
                height: 42.0
            }
        ));
        let _ = surf.reconcile(FrameId(2));
        assert_eq!(
            surf.in_root_scope(|| rect_sig.get()).map(|r| r.height),
            Some(42.0)
        );

        // Rebind NodeRef directly from live n1 -> live n2 without unmounting n1.
        surf.in_root_scope(|| nr_slot.get().unwrap().bind(n2));
        let _ = surf.reconcile(FrameId(3));
        assert!(surf.store().is_live(n1) && surf.store().is_live(n2));
        assert_eq!(
            surf.in_root_scope(|| rect_sig.get()),
            None,
            "rebinding Some(live n1) -> Some(live n2) must immediately clear stale rect"
        );
        assert!(
            surf.store()
                .try_row::<Layout>(n1)
                .is_none_or(|l| !l.listeners().contains(LayoutEvent::Layout)),
            "old live node n1 must unsubscribe from LayoutEvent::Layout"
        );
        assert!(
            surf.store()
                .row::<Layout>(n2)
                .listeners()
                .contains(LayoutEvent::Layout),
            "new live node n2 must subscribe to LayoutEvent::Layout"
        );

        // Subsequent layout updates on still-live n1 must NOT leak into rect_sig.
        assert!(!surf.set_node_rect(
            n1,
            LayoutRect {
                x: 0.0,
                y: 0.0,
                width: 100.0,
                height: 99.0
            }
        ));
        let _ = surf.reconcile(FrameId(4));
        assert_eq!(surf.in_root_scope(|| rect_sig.get()), None);

        // Layout update on n2 populates rect_sig cleanly.
        assert!(surf.set_node_rect(
            n2,
            LayoutRect {
                x: 0.0,
                y: 0.0,
                width: 120.0,
                height: 64.0
            }
        ));
        let _ = surf.reconcile(FrameId(5));
        assert_eq!(
            surf.in_root_scope(|| rect_sig.get()).map(|r| r.height),
            Some(64.0)
        );

        // Disabling `active` clears rect_sig and unsubscribes n2.
        surf.in_root_scope(|| active_slot.get().unwrap().set(false));
        let _ = surf.reconcile(FrameId(6));
        assert_eq!(surf.in_root_scope(|| rect_sig.get()), None);
        assert!(
            surf.store()
                .try_row::<Layout>(n2)
                .is_none_or(|l| !l.listeners().contains(LayoutEvent::Layout))
        );
        assert!(!surf.set_node_rect(
            n2,
            LayoutRect {
                x: 0.0,
                y: 0.0,
                width: 120.0,
                height: 80.0
            }
        ));
    }
}
