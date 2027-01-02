//! Shared `TARGET_LOCAL_NORM` annotation: pointer coordinates normalized to the box of the
//! pointer's *owner*, so a slider track maps a drag 1:1 even while the pointer is outside it or
//! the track is scrolled or transformed. The box comes from a [`PointerGeometry`] (the laid-out
//! scene for `SurfaceRuntime` hosts, live Skia visual rects in the desktop shell, DOM rects on
//! the Web); events that already carry a norm are left untouched.

use nativeview_abi::{EventBatchBuf, EventFlags, InteractionEvent, MenuInput, NodeId};
use nativeview_store::NodeStore;
use nativeview_tables::tables::{Interaction, PointerCaptureMode};

use super::PointerGeometry;

/// The one capture-owner walk every host shares: the nearest `capture_on_primary_down`
/// ancestor-or-self of `target`, or `None` when there is none or `target` lies in a disabled
/// subtree (a disabled ancestor anywhere up to the root disables capture, as `:disabled`
/// inherits). One `O(depth)` walk.
pub fn capture_owner(store: &NodeStore, target: NodeId) -> Option<NodeId> {
    let mut owner = None;
    let mut cur = target;
    for _ in 0..nativeview_store::MAX_TREE_DEPTH {
        if let Some(i) = store.try_row::<Interaction>(cur) {
            if i.disabled() {
                return None;
            }
            if owner.is_none() && i.capture_mode() == PointerCaptureMode::OnPrimaryDown {
                owner = Some(cur);
            }
        }
        match store.parent(cur) {
            Some(p) if p != cur => cur = p,
            _ => break,
        }
    }
    owner
}

/// The node whose box a pointer event's norm is relative to: the [`capture_owner`] of the target
/// (the control that captures, or already captured, the drag: captured events target that owner,
/// a capturing `PointerDown` may target a child such as a thumb), else the target itself.
#[inline]
pub fn pointer_norm_owner(store: &NodeStore, target: NodeId) -> NodeId {
    capture_owner(store, target).unwrap_or(target)
}

/// `id` itself listens for `ev` on the `Interaction` table.
#[inline]
pub fn has_direct_listener(store: &NodeStore, id: NodeId, ev: InteractionEvent) -> bool {
    store.try_row::<Interaction>(id).is_some_and(|i| i.listeners().contains(ev))
}

/// `id` itself listens for context menus that are asked for with `input`.
#[inline]
pub fn takes_menu_request(store: &NodeStore, id: NodeId, input: MenuInput) -> bool {
    store
        .try_row::<Interaction>(id)
        .is_some_and(|i| i.listeners().contains(InteractionEvent::ContextMenu) && i.menu_inputs().take(input))
}

/// The nearest node from `start` up that listens for `ev`: the first one a bubbling event reaches.
pub fn nearest_listener(store: &NodeStore, start: NodeId, ev: InteractionEvent) -> Option<NodeId> {
    nearest(store, start, |id| has_direct_listener(store, id, ev))
}

/// The nearest node from `start` up that `accepts`.
pub fn nearest(store: &NodeStore, start: NodeId, accepts: impl Fn(NodeId) -> bool) -> Option<NodeId> {
    let mut cur = start;
    for _ in 0..nativeview_store::MAX_TREE_DEPTH {
        if accepts(cur) {
            return Some(cur);
        }
        match store.parent(cur) {
            Some(p) if p != cur => cur = p,
            _ => return None,
        }
    }
    None
}

/// `start` or an ancestor listens for `ev` (a bubbling event reaches a listener).
#[inline]
pub fn has_ancestor_listener(store: &NodeStore, start: NodeId, ev: InteractionEvent) -> bool {
    nearest_listener(store, start, ev).is_some()
}

#[inline]
const fn carries_position(kind: InteractionEvent) -> bool {
    matches!(
        kind,
        InteractionEvent::PointerDown | InteractionEvent::PointerMove | InteractionEvent::PointerUp
    )
}

/// `(x, y)` normalized to `owner`'s box in `geometry`; `None` without a usable box.
#[inline]
pub fn local_norm<G: PointerGeometry + ?Sized>(
    geometry: &G,
    owner: NodeId,
    x: f32,
    y: f32,
) -> Option<(f32, f32)> {
    let r = geometry.local_rect(owner)?;
    nativeview_abi::target_local_norm(r.x, r.y, r.width, r.height, x, y)
}

/// Whether any pointer event of `events` still lacks a norm (callers copy a borrowed batch only
/// then).
pub fn needs_pointer_norms(events: nativeview_abi::ValidatedEvents<'_>) -> bool {
    events.iter().any(|ev| {
        ev.interaction().is_some_and(carries_position)
            && !ev.flags().contains(EventFlags::TARGET_LOCAL_NORM)
    })
}

/// Attaches norms in place to every positioned pointer event (`PointerDown` / `Move` / `Up`)
/// that lacks one: one [`PointerGeometry::local_rect`] call per such event, none otherwise.
/// Allocation-free.
pub fn annotate_pointer_norms<G: PointerGeometry + ?Sized>(
    store: &NodeStore,
    events: &mut EventBatchBuf,
    geometry: &G,
) {
    for index in 0..events.len() {
        let Some(ev) = events.as_validated().get(index) else {
            break;
        };
        if !ev.interaction().is_some_and(carries_position) || ev.flags().contains(EventFlags::TARGET_LOCAL_NORM) {
            continue;
        }
        let (node, x, y) = (ev.node(), ev.x(), ev.y());
        if let Some((nx, ny)) = local_norm(geometry, pointer_norm_owner(store, node), x, y) {
            events.set_target_local_norm(index, nx, ny);
        }
    }
}
