//! Link-time capability usage witnesses (`UsageWitness`) for zero-feature-flag dead-code
//! elimination of optional backend subsystems under LTO (`lto = "fat"`).

use nativeview_abi::{EventSet, InteractionEvent, LayoutEvent};
use nativeview_store::{NvTable, UsageWitness, CONST_PATCH_WITNESS, WIRE_DECODER_WITNESS};

use crate::tables::{DragDrop, Overlay, Scroll, SharedTransition};

/// Marked whenever any `Responsive::anchor_*` field or `AnchorStyle` builder is written.
pub static ANCHOR: UsageWitness = UsageWitness::new();

/// Marked whenever any `Visual::{border_shape, clip_path, corner_shape, corner_curve}` or
/// `BoxShape` / `ShapeEdit` builder is written.
pub static BOX_SHAPE: UsageWitness = UsageWitness::new();

/// Marked whenever a non-default `Visual::color_scheme` is written.
pub static COLOR_SCHEME: UsageWitness = UsageWitness::new();

/// Marked whenever a `DragPayloadContributor` is registered on a backend/runtime.
pub static DRAG_CONTRIBUTOR: UsageWitness = UsageWitness::new();

/// Marked whenever `Scroll::maintain_visible_content_position(true)` is written.
pub static MAINTAIN_SCROLL: UsageWitness = UsageWitness::new();

/// Marked whenever keyboard events (`KeyDown`/`KeyUp`), `global_key_target`, key interceptors,
/// key default actions, or `VALUE_CONTROL` table systems are used.
pub static KEY_EVENTS: UsageWitness = UsageWitness::new();

/// Marked whenever pointer/context-menu events (`PointerDown`/`Up`/`Move`/`Cancel`/`Enter`/`Leave`,
/// `ContextMenu`) or primary pointer capture are used.
pub static POINTER_EVENTS: UsageWitness = UsageWitness::new();

/// Marked whenever `LayoutEvent::{Layout, Resize}` subscriptions are registered.
pub static LAYOUT_EVENTS: UsageWitness = UsageWitness::new();

/// Records fine-grained link-time witnesses for `Interaction` event listener bitsets.
#[inline(always)]
pub fn mark_interaction_events(set: EventSet<InteractionEvent>) {
    if set.contains(InteractionEvent::KeyDown) || set.contains(InteractionEvent::KeyUp) {
        KEY_EVENTS.mark();
    }
    if set.contains(InteractionEvent::PointerDown)
        || set.contains(InteractionEvent::PointerUp)
        || set.contains(InteractionEvent::PointerMove)
        || set.contains(InteractionEvent::PointerCancel)
        || set.contains(InteractionEvent::PointerEnter)
        || set.contains(InteractionEvent::PointerLeave)
        || set.contains(InteractionEvent::ContextMenu)
    {
        POINTER_EVENTS.mark();
    }
}

/// Records fine-grained link-time witnesses for `Layout` event listener bitsets.
#[inline(always)]
pub fn mark_layout_events(set: EventSet<LayoutEvent>) {
    if !set.is_empty() {
        LAYOUT_EVENTS.mark();
    }
}

/// Returns `true` if overlay or in-tree anchor positioning is reachable in the binary.
#[inline(always)]
pub fn anchor_used() -> bool {
    Overlay::was_written() || ANCHOR.is_used() || WIRE_DECODER_WITNESS.is_used()
}

/// Returns `true` if custom box shapes, clip paths, or non-round corner shapes are reachable.
#[inline(always)]
pub fn box_shape_used() -> bool {
    BOX_SHAPE.is_used() || WIRE_DECODER_WITNESS.is_used() || CONST_PATCH_WITNESS.is_used()
}

/// Returns `true` if per-subtree `Visual::color_scheme` is reachable.
#[inline(always)]
pub fn color_scheme_used() -> bool {
    COLOR_SCHEME.is_used() || WIRE_DECODER_WITNESS.is_used() || CONST_PATCH_WITNESS.is_used()
}

/// Returns `true` if drag-and-drop (`DragDrop` rows or payload contributors) is reachable.
#[inline(always)]
pub fn drag_drop_used() -> bool {
    DragDrop::was_written() || DRAG_CONTRIBUTOR.is_used()
}

/// Returns `true` if any `Scroll` container or scroll-snap style is reachable.
#[inline(always)]
pub fn scroll_used() -> bool {
    Scroll::was_written() || CONST_PATCH_WITNESS.is_used()
}

/// Returns `true` if `Scroll::maintain_visible_content_position` is reachable.
#[inline(always)]
pub fn maintain_scroll_used() -> bool {
    MAINTAIN_SCROLL.is_used() || WIRE_DECODER_WITNESS.is_used()
}

/// Returns `true` if `SharedTransition` (view transitions) is reachable.
#[inline(always)]
pub fn shared_transition_used() -> bool {
    SharedTransition::was_written()
}

/// Returns `true` if keyboard delegation (`keydown`/`keyup`/arrow-owner/value-controls) is reachable.
#[inline(always)]
pub fn key_events_used() -> bool {
    KEY_EVENTS.is_used() || WIRE_DECODER_WITNESS.is_used()
}

/// Returns `true` if pointer/hover/capture/contextmenu delegation is reachable.
#[inline(always)]
pub fn pointer_events_used() -> bool {
    POINTER_EVENTS.is_used() || WIRE_DECODER_WITNESS.is_used()
}

/// Returns `true` if `LayoutEvent` (`ResizeObserver`) delegation is reachable.
#[inline(always)]
pub fn layout_events_used() -> bool {
    LAYOUT_EVENTS.is_used() || WIRE_DECODER_WITNESS.is_used()
}
