//! Shared `TARGET_LOCAL_NORM` annotation: pointer coordinates normalized to the box of the
//! pointer's *owner*, so a slider track maps a drag 1:1 even while the pointer is outside it or
//! the track is scrolled or transformed. The box comes from a [`PointerGeometry`] (the laid-out
//! scene for `SurfaceRuntime` hosts, live Skia visual rects in the desktop shell, DOM rects on
//! the Web); events that already carry a norm are left untouched.

use nve_abi::{EventBatchBuf, EventFlags, InteractionEvent, NodeId};
use nve_store::NodeStore;
use nve_tables::tables::{Interaction, PointerCaptureMode};

use super::PointerGeometry;

/// The node whose box a pointer event's norm is relative to: the nearest enabled
/// `capture_on_primary_down` ancestor-or-self of the target (the control that captures, or
/// already captured, the drag: captured events target that owner, a capturing `PointerDown` may
/// target a child such as a thumb), else the target itself.
pub fn pointer_norm_owner(store: &NodeStore, target: NodeId) -> NodeId {
    let mut cur = target;
    loop {
        if store.try_row::<Interaction>(cur).is_some_and(|i| {
            i.capture_mode() == PointerCaptureMode::OnPrimaryDown && !i.disabled()
        }) {
            return cur;
        }
        match store.parent(cur) {
            Some(p) if p != cur => cur = p,
            _ => return target,
        }
    }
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
    nve_abi::target_local_norm(r.x, r.y, r.width, r.height, x, y)
}

/// Whether any pointer event of `events` still lacks a norm (callers copy a borrowed batch only
/// then).
pub fn needs_pointer_norms(events: nve_abi::ValidatedEvents<'_>) -> bool {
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
        if !ev.interaction().is_some_and(carries_position)
            || ev.flags().contains(EventFlags::TARGET_LOCAL_NORM)
        {
            continue;
        }
        let owner = pointer_norm_owner(store, ev.node());
        if let Some((nx, ny)) = local_norm(geometry, owner, ev.x(), ev.y()) {
            events.set_target_local_norm(index, nx, ny);
        }
    }
}
