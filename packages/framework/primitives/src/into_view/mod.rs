//! Composable, zero-allocation-steady-state scroll-into-view primitive ([`use_scroll_into_view`],
//! [`use_scroll_into_view_controller`], [`use_roving_scroll_into_view`], [`compute_scroll_into_view_plan`]).
//! Consumes `nativeview_layout::StyleCascade`, owns one persistent surface-root `FrameJob`,
//! isolates `ReducedMotion` per animation scope, and walks up to `MAX_TREE_DEPTH`.

mod observer;
mod reveal;
mod state;
mod types;

pub use reveal::{scroll_into_view_in_cx, scroll_into_view_range_in_cx};
pub use types::{
    DEFAULT_SCROLL_INTO_VIEW_DURATION_MS, MAX_SCROLL_ANCESTORS, RevealAlign, ScrollAncestorMetric,
    ScrollIntoViewBehavior, ScrollIntoViewOptions, ScrollIntoViewStep,
    compute_scroll_into_view_plan,
};

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_engine::LayoutRect;
use nativeview_interop::traits::{HostToolkit, ReducedMotion, use_trait};
use nativeview_reactive::{
    LocalSignal, Trigger, create_effect_with_payload_in_scope, current_scope_id,
    on_node_cleanup_in_scope, untrack,
};
use nativeview_store::NodeId;
use nativeview_view::{Modifier, MountCx, NodeRef, with_mount_cx};

use crate::focus::RovingFocus;
use reveal::{RevealOutcome, RevealRequest, SubReveal, read_media_env, run_scroll_into_view};
use state::{SCROLL_METRICS_STATE_KEY, SurfaceScrollState};

/// Modifier subscribing a scroll container to live layout & scroll metrics (post-style, node lifetime).
#[derive(Debug, Clone, Copy, Default)]
pub struct ScrollIntoViewContainer;

impl Modifier for ScrollIntoViewContainer {
    fn apply(self, cx: &mut MountCx<'_>, node: NodeId) {
        let Some(state) = cx.surface_state(SCROLL_METRICS_STATE_KEY, SurfaceScrollState::default)
        else {
            return;
        };
        let media = read_media_env(&state);
        SurfaceScrollState::ensure_subscribed(&state, cx, node, Some(&media));
        let node_scope = cx.node_scope(node).unwrap_or_else(current_scope_id);
        let st_post = Rc::clone(&state);
        create_effect_with_payload_in_scope(node_scope, move |payload| {
            let _ = with_mount_cx(payload, |cx| {
                if cx.store().is_live(node) {
                    let media = read_media_env(&st_post);
                    SurfaceScrollState::ensure_subscribed(&st_post, cx, node, Some(&media));
                }
            });
        });
    }
}

/// Modifier registering an item node under a string key on a [`ScrollIntoViewController`].
pub struct ScrollIntoViewItem {
    controller: ScrollIntoViewController,
    key: String,
}

impl Modifier for ScrollIntoViewItem {
    fn apply(self, cx: &mut MountCx<'_>, node: NodeId) {
        if let Some(state) = cx.surface_state(SCROLL_METRICS_STATE_KEY, SurfaceScrollState::default)
        {
            let media = read_media_env(&state);
            SurfaceScrollState::ensure_subscribed(&state, cx, node, Some(&media));
        }
        self.controller.register_item(&self.key, node);
        let (ctl, key_for_drop, scope) = (self.controller, self.key, current_scope_id());
        on_node_cleanup_in_scope(scope, scope, move |_, _| {
            ctl.unregister_item(&key_for_drop, node);
        });
    }
}

#[derive(Default, Clone, PartialEq)]
enum PendingTarget {
    #[default]
    None,
    Node(NodeId, Option<SubReveal>),
    Id(String),
    Ref(NodeRef),
}

#[derive(Default)]
struct ControllerInner {
    items: RefCell<Vec<(String, NodeId)>>,
    pending: RefCell<PendingTarget>,
    options: Cell<ScrollIntoViewOptions>,
    awaiting_item: Cell<bool>,
    cancel_rev: Cell<u32>,
}

/// Composable controller coordinating scroll-into-view across keyed items (such as [`RovingFocus`]).
#[derive(Clone, Copy)]
pub struct ScrollIntoViewController {
    inner: nativeview_reactive::StoredValue<Rc<ControllerInner>>,
    trigger: Trigger,
    items_trigger: Trigger,
    metrics_trigger: Trigger,
}

impl ScrollIntoViewController {
    /// Returns a [`ScrollIntoViewContainer`] modifier for subscribing an enclosing scroll container.
    #[inline]
    pub const fn container(self) -> ScrollIntoViewContainer {
        ScrollIntoViewContainer
    }
    /// Returns a [`ScrollIntoViewItem`] modifier registering a node under `id`.
    #[inline]
    pub fn item(self, id: impl Into<String>) -> ScrollIntoViewItem {
        ScrollIntoViewItem {
            controller: self,
            key: id.into(),
        }
    }
    /// Updates the default [`ScrollIntoViewOptions`] used for subsequent scroll requests.
    #[inline]
    pub fn set_options(self, options: ScrollIntoViewOptions) {
        let _ = self.inner.try_with(|rc| rc.options.set(options));
    }
    /// Cancels any pending scroll target and bumps the cancellation generation.
    #[inline]
    pub fn cancel(self) {
        let _ = self.inner.try_with(|rc| {
            *rc.pending.borrow_mut() = PendingTarget::None;
            rc.awaiting_item.set(false);
            rc.cancel_rev.set(rc.cancel_rev.get().wrapping_add(1));
        });
    }
    /// Scrolls the item registered under `id` into view (deferring until mounted if not yet registered).
    pub fn scroll_to_id(self, id: &str) {
        if let Some(node) = self.lookup_id(id) {
            self.scroll_to_node(node);
            return;
        }
        let _ = self.inner.try_with(|rc| {
            *rc.pending.borrow_mut() = PendingTarget::Id(id.to_owned());
            rc.awaiting_item.set(true);
        });
        self.trigger.notify();
    }
    /// Scrolls the node referenced by `node_ref` into view once mounted.
    #[inline]
    pub fn scroll_to_ref(self, node_ref: NodeRef) {
        let _ = self
            .inner
            .try_with(|rc| *rc.pending.borrow_mut() = PendingTarget::Ref(node_ref));
        self.trigger.notify();
    }
    /// Scrolls `node` into view using the controller's active [`ScrollIntoViewOptions`].
    #[inline]
    pub fn scroll_to_node(self, node: NodeId) {
        let _ = self
            .inner
            .try_with(|rc| *rc.pending.borrow_mut() = PendingTarget::Node(node, None));
        self.trigger.notify();
    }
    /// Scrolls a node-local sub-rectangle into view.
    #[inline]
    pub fn scroll_to_node_rect(self, node: NodeId, local_rect: LayoutRect) {
        let _ = self.inner.try_with(|rc| {
            *rc.pending.borrow_mut() = PendingTarget::Node(node, Some(SubReveal::Rect(local_rect)))
        });
        self.trigger.notify();
    }
    /// Scrolls UTF-8 byte range `start_byte..end_byte` of text node `node` into view at its measured content width.
    #[inline]
    pub fn scroll_to_node_range(self, node: NodeId, start_byte: usize, end_byte: usize) {
        let _ = self.inner.try_with(|rc| {
            *rc.pending.borrow_mut() =
                PendingTarget::Node(node, Some(SubReveal::ByteRange(start_byte, end_byte)))
        });
        self.trigger.notify();
    }
    fn lookup_id(self, id: &str) -> Option<NodeId> {
        self.inner
            .try_with(|rc| {
                rc.items
                    .borrow()
                    .iter()
                    .find(|(k, _)| k == id)
                    .map(|&(_, n)| n)
            })
            .ok()
            .flatten()
    }
    fn cancel_rev(self) -> u32 {
        self.inner.try_with(|rc| rc.cancel_rev.get()).unwrap_or(0)
    }
    fn register_item(self, key: &str, node: NodeId) {
        let notify = self
            .inner
            .try_with(|rc| {
                let mut list = rc.items.borrow_mut();
                if let Some(slot) = list.iter_mut().find(|(k, _)| k == key) {
                    slot.1 = node;
                } else {
                    list.push((key.to_owned(), node));
                }
                rc.awaiting_item.replace(false)
            })
            .unwrap_or(false);
        if notify {
            self.items_trigger.notify();
        }
    }
    fn unregister_item(self, key: &str, node: NodeId) {
        let _ = self.inner.try_with(|rc| {
            rc.items
                .borrow_mut()
                .retain(|(k, n)| !(k == key && *n == node))
        });
    }
}

/// Creates a scope-owned [`ScrollIntoViewController`] configured with `options`.
pub fn use_scroll_into_view_controller(options: ScrollIntoViewOptions) -> ScrollIntoViewController {
    let scope = current_scope_id();
    let rc = Rc::new(ControllerInner {
        items: RefCell::new(Vec::new()),
        pending: RefCell::new(PendingTarget::None),
        options: Cell::new(options),
        awaiting_item: Cell::new(false),
        cancel_rev: Cell::new(0),
    });
    let inner = nativeview_reactive::StoredValue::new_in_scope(scope, rc);
    let (trigger, items_trigger, metrics_trigger) = (
        Trigger::new_in_scope(scope),
        Trigger::new_in_scope(scope),
        Trigger::new_in_scope(scope),
    );

    create_effect_with_payload_in_scope(scope, move |payload| {
        trigger.track();
        items_trigger.track();
        metrics_trigger.track();
        let (pending_snap, opts) =
            match inner.try_with(|rc| (rc.pending.borrow().clone(), rc.options.get())) {
                Ok(v) => v,
                Err(_) => return,
            };
        let (target, sub_rect) = match &pending_snap {
            PendingTarget::None => return,
            PendingTarget::Node(n, sr) => (*n, *sr),
            PendingTarget::Ref(r) => match r.get() {
                Some(n) => (n, None),
                None => return,
            },
            PendingTarget::Id(id) => match inner
                .try_with(|rc| {
                    rc.items
                        .borrow()
                        .iter()
                        .find(|(k, _)| k == id)
                        .map(|&(_, n)| n)
                })
                .ok()
                .flatten()
            {
                Some(n) => (n, None),
                None => {
                    let _ = inner.try_with(|rc| rc.awaiting_item.set(true));
                    return;
                }
            },
        };
        let (reduced, is_headless, mut outcome) = (
            use_trait::<ReducedMotion>(),
            untrack(use_trait::<HostToolkit>) == HostToolkit::Headless,
            RevealOutcome::AlreadyVisible,
        );
        let _ = with_mount_cx(payload, |cx| {
            outcome = run_scroll_into_view(
                cx,
                RevealRequest {
                    target,
                    sub: sub_rect,
                    options: opts,
                    reduced_motion: reduced,
                    is_headless,
                    waiter: Some(metrics_trigger),
                    owner_scope: scope,
                    allow_smooth_job: true,
                },
            );
        });
        if outcome != RevealOutcome::PendingMetrics {
            let _ = inner.try_with(|rc| {
                if *rc.pending.borrow() == pending_snap {
                    *rc.pending.borrow_mut() = PendingTarget::None;
                }
            });
        }
    });
    ScrollIntoViewController {
        inner,
        trigger,
        items_trigger,
        metrics_trigger,
    }
}

/// Reactively scrolls `target_ref` into view whenever `active()` returns `true`.
pub fn use_scroll_into_view(
    target_ref: NodeRef,
    active: impl Fn() -> bool + 'static,
    options: ScrollIntoViewOptions,
) {
    let (scope, metrics_trigger) = (
        current_scope_id(),
        Trigger::new_in_scope(current_scope_id()),
    );
    create_effect_with_payload_in_scope(scope, move |payload| {
        if !active() {
            return;
        }
        let Some(target) = target_ref.get() else {
            return;
        };
        metrics_trigger.track();
        let (reduced, is_headless) = (
            use_trait::<ReducedMotion>(),
            untrack(use_trait::<HostToolkit>) == HostToolkit::Headless,
        );
        let _ = with_mount_cx(payload, |cx| {
            let _ = run_scroll_into_view(
                cx,
                RevealRequest {
                    target,
                    sub: None,
                    options,
                    reduced_motion: reduced,
                    is_headless,
                    waiter: Some(metrics_trigger),
                    owner_scope: scope,
                    allow_smooth_job: true,
                },
            );
        });
    });
}

/// Composes [`ScrollIntoViewController`] with [`RovingFocus`] (zero allocs on steady steps).
pub fn use_roving_scroll_into_view(
    roving: LocalSignal<RovingFocus>,
    options: ScrollIntoViewOptions,
) -> ScrollIntoViewController {
    let (ctl, scope, last_revealed) = (
        use_scroll_into_view_controller(options),
        current_scope_id(),
        Rc::new(Cell::new((None, None, 0))),
    );
    create_effect_with_payload_in_scope(scope, move |payload| {
        ctl.items_trigger.track();
        ctl.metrics_trigger.track();
        let (idx, target) = roving.with(|r| {
            (
                r.active_index(),
                r.active_id().and_then(|id| ctl.lookup_id(id)),
            )
        });
        let rev = ctl.cancel_rev();
        let Some(target_node) = target else {
            last_revealed.set((None, None, rev));
            if idx.is_some() {
                let _ = ctl.inner.try_with(|rc| rc.awaiting_item.set(true));
            }
            return;
        };
        if last_revealed.get() == (idx, Some(target_node), rev) {
            return;
        }
        let (reduced, is_headless, mut outcome) = (
            use_trait::<ReducedMotion>(),
            untrack(use_trait::<HostToolkit>) == HostToolkit::Headless,
            RevealOutcome::PendingMetrics,
        );
        let _ = with_mount_cx(payload, |cx| {
            outcome = run_scroll_into_view(
                cx,
                RevealRequest {
                    target: target_node,
                    sub: None,
                    options,
                    reduced_motion: reduced,
                    is_headless,
                    waiter: Some(ctl.metrics_trigger),
                    owner_scope: scope,
                    allow_smooth_job: true,
                },
            );
        });
        if outcome != RevealOutcome::PendingMetrics {
            last_revealed.set((idx, Some(target_node), rev));
        }
    });
    ctl
}
