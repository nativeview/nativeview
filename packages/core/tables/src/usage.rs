//! Link-time capability usage witnesses (`UsageWitness`) for zero-feature-flag dead-code
//! elimination of optional backend subsystems under LTO (`lto = "fat"`).

use nativeview_abi::{EventSet, InteractionEvent, LayoutEvent};
use nativeview_store::{
    NvTable, UsageWitness, CONST_PATCH_WITNESS, TOKEN_PALETTE_WITNESS, WIRE_DECODER_WITNESS,
};

use crate::tables::{
    DragDrop, GridItem, GridLayout, Layout, Overlay, Responsive, Scroll, SharedTransition,
    Transform, Typography, Visual,
};

/// Marked whenever any `Responsive::anchor_*` field or `AnchorStyle` builder is written.
pub static ANCHOR: UsageWitness = UsageWitness::new();

/// Marked whenever any `Visual::{border_shape, clip_path, corner_shape, corner_curve}` or
/// `BoxShape` / `ShapeEdit` builder is written.
pub static BOX_SHAPE: UsageWitness = UsageWitness::new();

/// Marked whenever `Visual::corner_radius_mode` (`CornerRadiusMode::Concentric`) is written.
pub static CONCENTRIC_CORNERS: UsageWitness = UsageWitness::new();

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

/// Marked whenever `Responsive::style_rules` is written (runtime conditional/state CSS rules).
pub static STYLE_RULES: UsageWitness = UsageWitness::new();

/// Marked whenever `Responsive::{show_on_widths, show_on_env}` is written (`@media` visibility).
pub static SHOW_ON: UsageWitness = UsageWitness::new();

/// Marked whenever `Responsive::selector_meta` is written (`group/<name>`, `peer/<name>`, `data-*`).
pub static SELECTOR_META: UsageWitness = UsageWitness::new();

/// Marked whenever `Layout::calc_exprs` is written (`calc()` CSS expressions).
pub static CALC_EXPRS: UsageWitness = UsageWitness::new();

/// Marked whenever `Visual::{filter, backdrop_filter}` is written.
pub static FILTER: UsageWitness = UsageWitness::new();

/// Marked whenever `Visual::mask_image` is written.
pub static MASK_IMAGE: UsageWitness = UsageWitness::new();

/// Marked whenever `Visual::text_highlights` is written (selection / find-in-page highlights).
pub static TEXT_HIGHLIGHTS: UsageWitness = UsageWitness::new();

/// Marked whenever `Visual::box_borders` is written (per-side borders / focus ring).
pub static BOX_BORDERS: UsageWitness = UsageWitness::new();

/// Marked whenever `Visual::box_shadows` is written.
pub static BOX_SHADOWS: UsageWitness = UsageWitness::new();

/// Marked whenever `Visual::background_fill` is written (gradients).
pub static BACKGROUND_FILL: UsageWitness = UsageWitness::new();

/// Marked whenever `Typography::{font_variations, font_features}` is written.
pub static FONT_SETTINGS: UsageWitness = UsageWitness::new();

/// Marked whenever `Typography::{list_style_type, list_style_position, list_marker, marker_color}` is written.
pub static LIST_STYLE: UsageWitness = UsageWitness::new();

/// Marked whenever CSS-emitting `Interaction` fields (`cursor`, `is_group`, `is_peer`, `pointer_events`,
/// `touch_action`, `hit_outset_*`) are written.
pub static INTERACTION_CSS: UsageWitness = UsageWitness::new();

/// Marked whenever a `WebTableSystem` with `STYLE` or `STRUCTURAL_CSS` capability is registered.
pub static STYLE_PROVIDER_SYSTEM: UsageWitness = UsageWitness::new();

/// Marked whenever a compile-time `ConstPackedStyle` is constructed (`tw!()` const-packed path).
pub static CONST_PACKED_SPEC: UsageWitness = UsageWitness::new();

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
        || set.contains(InteractionEvent::Wheel)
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
    BOX_SHAPE.is_used()
        || CONCENTRIC_CORNERS.is_used()
        || WIRE_DECODER_WITNESS.is_used()
        || CONST_PATCH_WITNESS.is_used()
}

/// Returns `true` if concentric corner radius propagation is reachable.
#[inline(always)]
pub fn concentric_corners_used() -> bool {
    CONCENTRIC_CORNERS.is_used() || WIRE_DECODER_WITNESS.is_used() || CONST_PATCH_WITNESS.is_used()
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

/// Returns `true` if runtime conditional/state `StyleRules` CSS compilation is reachable.
#[inline(always)]
pub fn style_rules_used() -> bool {
    STYLE_RULES.is_used() || WIRE_DECODER_WITNESS.is_used()
}

/// Returns `true` if `Responsive::show_on` `@media` visibility compilation is reachable.
#[inline(always)]
pub fn show_on_used() -> bool {
    SHOW_ON.is_used() || WIRE_DECODER_WITNESS.is_used()
}

/// Returns `true` if `Responsive::selector_meta` (`group/<name>`, `peer/<name>`) is reachable.
#[inline(always)]
pub fn selector_meta_used() -> bool {
    SELECTOR_META.is_used() || WIRE_DECODER_WITNESS.is_used()
}

/// Returns `true` if `Layout::calc_exprs` CSS `calc()` emission is reachable.
#[inline(always)]
pub fn calc_exprs_used() -> bool {
    CALC_EXPRS.is_used() || WIRE_DECODER_WITNESS.is_used()
}

/// Returns `true` if `GridLayout` or `GridItem` CSS emission is reachable.
#[inline(always)]
pub fn grid_used() -> bool {
    GridLayout::was_written()
        || GridItem::was_written()
        || WIRE_DECODER_WITNESS.is_used()
        || CONST_PATCH_WITNESS.is_used()
}

/// Returns `true` if `Visual::{filter, backdrop_filter}` CSS emission is reachable.
#[inline(always)]
pub fn filter_used() -> bool {
    FILTER.is_used() || WIRE_DECODER_WITNESS.is_used()
}

/// Returns `true` if `Visual::mask_image` CSS emission is reachable.
#[inline(always)]
pub fn mask_image_used() -> bool {
    MASK_IMAGE.is_used() || WIRE_DECODER_WITNESS.is_used()
}

/// Returns `true` if `Visual::text_highlights` (selection / find-in-page spans) is reachable.
#[inline(always)]
pub fn text_highlights_used() -> bool {
    TEXT_HIGHLIGHTS.is_used() || WIRE_DECODER_WITNESS.is_used()
}

/// Returns `true` if `Visual::box_borders` (per-side borders / focus ring) CSS emission is reachable.
#[inline(always)]
pub fn box_borders_used() -> bool {
    BOX_BORDERS.is_used() || WIRE_DECODER_WITNESS.is_used()
}

/// Returns `true` if `Visual::box_shadows` CSS emission is reachable.
#[inline(always)]
pub fn box_shadows_used() -> bool {
    BOX_SHADOWS.is_used() || WIRE_DECODER_WITNESS.is_used()
}

/// Returns `true` if `Visual::background_fill` gradient CSS emission is reachable.
#[inline(always)]
pub fn background_fill_used() -> bool {
    BACKGROUND_FILL.is_used() || WIRE_DECODER_WITNESS.is_used()
}

/// Returns `true` if `Transform` CSS emission is reachable.
#[inline(always)]
pub fn transform_used() -> bool {
    Transform::was_written() || WIRE_DECODER_WITNESS.is_used() || CONST_PATCH_WITNESS.is_used()
}

/// Returns `true` if `Typography::{font_variations, font_features}` CSS emission is reachable.
#[inline(always)]
pub fn font_settings_used() -> bool {
    FONT_SETTINGS.is_used() || WIRE_DECODER_WITNESS.is_used()
}

/// Returns `true` if `Typography` list-style/marker CSS emission is reachable.
#[inline(always)]
pub fn list_style_used() -> bool {
    LIST_STYLE.is_used() || WIRE_DECODER_WITNESS.is_used() || CONST_PATCH_WITNESS.is_used()
}

/// Returns `true` if `TokenTable` semantic color palettes or `@property` rules are reachable.
#[inline(always)]
pub fn token_palette_used() -> bool {
    TOKEN_PALETTE_WITNESS.is_used() || WIRE_DECODER_WITNESS.is_used()
}

/// Returns `true` if any compile-time `ConstPackedStyle` spec is reachable in the binary.
#[inline(always)]
pub fn const_packed_spec_used() -> bool {
    CONST_PACKED_SPEC.is_used() || CONST_PATCH_WITNESS.is_used()
}

/// Returns `true` if any runtime CSS-generating table or style-provider plugin is reachable.
///
/// When `false` under LTO, `WebBackend` on `wasm32` dead-strips the entire runtime
/// `StyleSheetCache` compiler and uses only static pre-extracted class tokens + inline styles.
#[inline(always)]
pub fn runtime_css_used() -> bool {
    Layout::was_written()
        || Visual::was_written()
        || Typography::was_written()
        || Transform::was_written()
        || Scroll::was_written()
        || GridLayout::was_written()
        || GridItem::was_written()
        || Responsive::was_written()
        || Overlay::was_written()
        || INTERACTION_CSS.is_used()
        || TOKEN_PALETTE_WITNESS.is_used()
        || STYLE_PROVIDER_SYSTEM.is_used()
        || WIRE_DECODER_WITNESS.is_used()
        || CONST_PATCH_WITNESS.is_used()
}
