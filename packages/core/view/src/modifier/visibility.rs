//! Composable general viewport visibility modifier ([`OnVisibleModifier`]) backed by
//! `LayoutEvent::Visibility` and sparse [`VisibilityObserver`] parameters.
//!
//! Stores per-node single-active-owner LIFO registration stacks inside the surface's
//! [`EventRegistry`] (`surface_state`) so separate surfaces on the same thread never collide.
//! Because [`VisibilityObserver`] stores one sparse parameter row per node, mounting a nested
//! `on_visible` / `on_visible_with` modifier on the same node overrides in LIFO order: only the
//! top-of-stack registration owns the node's [`VisibilityObserver`] row and receives visibility
//! callbacks; disposing the inner registration pops the stack, restores the previous owner's
//! [`VisibilityObserver`] row, and reactivates the previous owner's callback. Mount on separate
//! nodes when you need simultaneous independent thresholds or `root_margin` values.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::hash::HashMap;
use nativeview_abi::{EventSet, LayoutEvent, VisibilityOptions};
use nativeview_reactive::{current_scope_id, on_node_cleanup_in_scope};
use nativeview_store::{HasEvents, NodeId, Transaction, ValidatedEvent};
use nativeview_tables::tables::Layout;
use smallvec::SmallVec;

use crate::context::{MountCx, with_mount_cx};
use crate::events::{EventCx, EventListener};
use crate::modifier::Modifier;

const VIS_SUBSCRIPTIONS_STATE_KEY: u64 =
    nativeview_abi::Key64::of("nv.view.visibility_subscriptions").0;

/// Writes `opts` for a LIFO owner transition. When `force_dirty` is `true` (an owner replaced
/// another owner on push or restored a previous owner on pop), forces `visibility_observer_dirty`
/// so native & Web observer tracking (`last_visible`, `fired_once`) resets for the new owner.
fn write_owner_visibility_options(
    tx: &mut Transaction<'_>,
    node: NodeId,
    opts: VisibilityOptions,
    force_dirty: bool,
) {
    tx.set_visibility_options(node, opts, force_dirty);
}

#[derive(Default)]
struct SurfaceVisibilityRegistry {
    next_reg_id: u64,
    stacks: HashMap<NodeId, SmallVec<[(u64, VisibilityOptions); 2]>>,
}

impl SurfaceVisibilityRegistry {
    /// Pushes `(reg_id, opts)` as the active LIFO owner, returning `(reg_id, replaced_existing)`.
    fn push(&mut self, node: NodeId, opts: VisibilityOptions) -> (u64, bool) {
        self.next_reg_id = self.next_reg_id.wrapping_add(1).max(1);
        let reg_id = self.next_reg_id;
        let stack = self.stacks.entry(node).or_default();
        let replaced_existing = !stack.is_empty();
        stack.push((reg_id, opts));
        (reg_id, replaced_existing)
    }

    #[inline]
    fn is_active(&self, node: NodeId, reg_id: u64) -> bool {
        self.stacks
            .get(&node)
            .and_then(|s| s.last())
            .is_some_and(|&(id, _)| id == reg_id)
    }

    /// Removes `reg_id` from `node`'s LIFO stack, returning `(was_active, next_owner_opts)`.
    fn pop(&mut self, node: NodeId, reg_id: u64) -> (bool, Option<VisibilityOptions>) {
        let (was_active, next_owner) = if let Some(entry) = self.stacks.get_mut(&node) {
            let active = entry.last().is_some_and(|&(id, _)| id == reg_id);
            if let Some(pos) = entry.iter().rposition(|&(id, _)| id == reg_id) {
                entry.remove(pos);
            }
            (active, entry.last().map(|&(_, opts)| opts))
        } else {
            (false, None)
        };
        if next_owner.is_none() {
            self.stacks.remove(&node);
        }
        (was_active, next_owner)
    }
}

fn visibility_registry(cx: &mut MountCx<'_>) -> Option<Rc<RefCell<SurfaceVisibilityRegistry>>> {
    cx.events.surface_state(VIS_SUBSCRIPTIONS_STATE_KEY, || {
        RefCell::new(SurfaceVisibilityRegistry::default())
    })
}

/// Composable node [`Modifier`] observing viewport visibility transitions (`on_visible`).
///
/// Attaches `LayoutEvent::Visibility` on `Layout` and writes non-default `threshold`, `root_margin`,
/// and `once` options into the sparse [`VisibilityObserver`] table. A single unstacked default
/// registration pays zero sparse-row bytes; stacked LIFO owner transitions attach/rewrite a
/// [`VisibilityObserver`] row (even when the new owner uses default options) so native and Web
/// backends deterministically reset cached `last_visible` / `fired_once` state.
/// Nested `on_visible` / `on_visible_with` modifiers on the same node override in LIFO order:
/// only the innermost active registration owns the sparse [`VisibilityObserver`] row and receives
/// callbacks, and disposing it restores the previous owner's options and callback. Use separate
/// nodes when simultaneous independent thresholds or `root_margin` values are needed.
pub struct OnVisibleModifier {
    options: VisibilityOptions,
    listener: EventListener,
}

impl OnVisibleModifier {
    /// Creates an [`OnVisibleModifier`] with explicit [`VisibilityOptions`].
    #[inline]
    pub fn new(
        options: VisibilityOptions,
        handler: impl Fn(&mut EventCx<'_, ValidatedEvent<'_>>) + 'static,
    ) -> Self {
        Self {
            options,
            listener: Rc::new(handler),
        }
    }
}

impl Modifier for OnVisibleModifier {
    fn apply(self, cx: &mut MountCx<'_>, node: NodeId) {
        Layout::mark_events(EventSet::one(LayoutEvent::Visibility));
        let cur_scope = current_scope_id();
        let node_scope = cx.node_scope(node).unwrap_or(cur_scope);
        let reg = visibility_registry(cx);
        let (reg_id, replaced_existing) = reg
            .as_ref()
            .map_or((0, false), |r| r.borrow_mut().push(node, self.options));
        write_owner_visibility_options(&mut cx.tx, node, self.options, replaced_existing);
        let once = self.options.once;
        let fired_once = Cell::new(false);
        let active_reg = reg.clone();
        let inner = self.listener;
        let guarded: EventListener = Rc::new(move |cx: &mut EventCx<'_, ValidatedEvent<'_>>| {
            if let Some(r) = &active_reg
                && !r.borrow().is_active(node, reg_id)
            {
                return;
            }
            if once {
                let Some(vc) = cx.visibility_change() else {
                    return;
                };
                if !vc.visible || fired_once.replace(true) {
                    return;
                }
            }
            inner(cx);
        });
        let has_rect_obs = cx.node_rects.has_observers(node);
        let token = cx.events.add_typed_listener_with_rect_observer::<Layout>(
            &mut cx.tx,
            node,
            LayoutEvent::Visibility,
            guarded,
            cur_scope,
            has_rect_obs,
        );
        on_node_cleanup_in_scope(
            cur_scope,
            node_scope,
            move |payload, node_scope_disposing| {
                let (was_active, remaining) = reg
                    .as_ref()
                    .map_or((false, None), |r| r.borrow_mut().pop(node, reg_id));
                let _ = with_mount_cx(payload, |cx| {
                    let has_rect_obs = cx.node_rects.has_observers(node);
                    cx.events.remove_listener_with_rect_observer(
                        &mut cx.tx,
                        node,
                        token,
                        node_scope_disposing,
                        has_rect_obs,
                    );
                    if !node_scope_disposing && cx.tx.store().is_live(node) {
                        match remaining {
                            Some(prev_opts) if was_active => {
                                write_owner_visibility_options(&mut cx.tx, node, prev_opts, true);
                            }
                            Some(_) => {}
                            None if cx.tx.store().has_visibility_observer(node) => {
                                cx.tx.clear_visibility_options(node);
                            }
                            None => {}
                        }
                    }
                });
            },
        );
    }
}

/// Composable modifier observing viewport visibility with default options (`threshold = 0.0`,
/// `root_margin = [0; 4]`, `once = false`). Nested modifiers on the same node override LIFO;
/// use separate nodes for simultaneous independent thresholds or `root_margin` values.
#[inline]
pub fn on_visible(
    handler: impl Fn(&mut EventCx<'_, ValidatedEvent<'_>>) + 'static,
) -> OnVisibleModifier {
    OnVisibleModifier::new(VisibilityOptions::DEFAULT, handler)
}

/// Composable modifier observing viewport visibility with custom [`VisibilityOptions`]. Nested
/// modifiers on the same node override LIFO; use separate nodes for simultaneous independent
/// thresholds or `root_margin` values.
#[inline]
pub fn on_visible_with(
    options: VisibilityOptions,
    handler: impl Fn(&mut EventCx<'_, ValidatedEvent<'_>>) + 'static,
) -> OnVisibleModifier {
    OnVisibleModifier::new(options, handler)
}
