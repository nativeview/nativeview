//! View-layer reactive hooks: [`NodeRef`] / [`use_node_ref`], [`use_node_rect`], and
//! [`use_controlled_signal`].

use nativeview_abi::LayoutEvent;
use nativeview_engine::LayoutRect;
use nativeview_reactive::{
    create_effect_with_payload_in_scope, current_scope_id, on_node_cleanup_in_scope, Callback,
    LocalSignal, ReadSignal,
};
use nativeview_store::NodeId;
use nativeview_tables::tables::Layout;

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

/// Observes the laid-out [`LayoutRect`] of the node bound to `node_ref`.
///
/// Automatically subscribes to `LayoutEvent::Layout` on the bound node (syncing `Layout::LISTENERS`)
/// and unregisters cleanly when `node_ref` rebinds or the calling scope disposes.
pub fn use_node_rect(node_ref: NodeRef) -> ReadSignal<Option<LayoutRect>> {
    let scope = current_scope_id();
    let rect_sig = LocalSignal::new_in_scope(scope, None::<LayoutRect>);
    let writer = rect_sig.write_only();
    let mut prev_node: Option<NodeId> = None;

    create_effect_with_payload_in_scope(scope, move |payload| {
        let next_node = node_ref.get();
        if next_node == prev_node {
            return;
        }
        let old = prev_node.take();
        prev_node = next_node;
        let _ = with_mount_cx(payload, |cx| {
            if let Some(old_id) = old {
                cx.unregister_node_rect(old_id, writer);
            }
            if let Some(new_id) = next_node {
                cx.register_node_rect(new_id, writer);
                if cx.tx.store().is_live(new_id) {
                    let cur = cx
                        .tx
                        .store()
                        .try_row::<Layout>(new_id)
                        .map_or(nativeview_abi::EventSet::EMPTY, |r| r.listeners());
                    let next = cur.with(LayoutEvent::Layout);
                    if next != cur {
                        cx.tx.set(new_id, Layout::LISTENERS, next);
                    }
                }
            } else {
                let _ = writer.try_set(None);
            }
        });
    });

    on_node_cleanup_in_scope(scope, scope, move |payload, _| {
        if let Some(bound) = node_ref.peek() {
            let _ = with_mount_cx(payload, |cx| {
                cx.unregister_node_rect(bound, writer);
            });
        }
    });

    rect_sig.read_only()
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
            && let Some(val) = ext.get()
        {
            return val;
        }
        self.internal.get()
    }

    /// Returns `true` when currently driven by a `Some` external value.
    #[track_caller]
    #[inline]
    pub fn is_controlled(self) -> bool {
        self.external.is_some_and(|ext| ext.get().is_some())
    }

    /// Requests a state transition to `next`:
    /// - Updates internal state when uncontrolled.
    /// - Always invokes `on_change(next)` if provided.
    pub fn set(self, next: T) {
        let controlled = self
            .external
            .is_some_and(|ext| nativeview_reactive::untrack(|| ext.get().is_some()));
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
