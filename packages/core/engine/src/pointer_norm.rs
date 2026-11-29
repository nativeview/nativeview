//! Shared `TARGET_LOCAL_NORM` annotation for every NVE-layout host (`SurfaceRuntime` C-ABI hosts,
//! the Skia desktop shell): pointer coordinates normalized to the box of the pointer's *owner*, so
//! a slider track maps a drag 1:1 even while the pointer is outside it or the track is scrolled
//! or transformed. Hosts with their own layout (Web DOM rects) attach norms at ingress instead;
//! events that already carry a norm are left untouched.

use nve_abi::{EventBatchBuf, EventFlags, InteractionEvent, NodeId};
use nve_store::NodeStore;
use nve_tables::tables::{Interaction, PointerCaptureMode};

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

/// Whether any pointer event of `events` still lacks a norm (callers copy a borrowed batch only
/// then).
pub fn needs_pointer_norms(events: nve_abi::ValidatedEvents<'_>) -> bool {
    events.iter().any(|ev| {
        ev.interaction().is_some_and(carries_position)
            && !ev.flags().contains(EventFlags::TARGET_LOCAL_NORM)
    })
}

/// Attaches norms in place to every positioned pointer event (`PointerDown` / `Move` / `Up`)
/// that lacks one. `rect_of(owner)` returns the owner's visual `(left, top, width, height)` in the
/// events' coordinate space (scroll offsets and transforms applied). Allocation-free.
pub fn annotate_pointer_norms(
    store: &NodeStore,
    events: &mut EventBatchBuf,
    mut rect_of: impl FnMut(NodeId) -> Option<(f32, f32, f32, f32)>,
) {
    for index in 0..events.len() {
        let Some(ev) = events.as_validated().get(index) else {
            break;
        };
        let flags = ev.flags();
        if !ev.interaction().is_some_and(carries_position)
            || flags.contains(EventFlags::TARGET_LOCAL_NORM)
        {
            continue;
        }
        let owner = pointer_norm_owner(store, ev.node());
        let (x, y) = (ev.x(), ev.y());
        if let Some((left, top, w, h)) = rect_of(owner)
            && let Some((nx, ny)) = nve_abi::target_local_norm(left, top, w, h, x, y)
        {
            events.set_target_local_norm(index, nx, ny);
        }
    }
}
