//! Cross-platform core word tables ([`tables`]), responsive/state style patches ([`StylePatchExt`]),
//! typed paint fills ([`paint`]), 2D transforms ([`transform`]), and accessibility semantics
//! ([`semantics`]) for Native View Engine.
//!
//! ![NodeStore Data-Oriented Layout](https://nativeview.org/assets/docs/nodestore-layout.svg)
//!
//! Most applications depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella
//! crate. Depend on `nativeview-tables` directly when building layout engines, compositors,
//! accessibility adapters, or capability modules that read/write core [`nativeview_store::NodeStore`]
//! tables (`Layout`, `Visual`, `Typography`, `TextContent`, `Interaction`, `Scroll`, `Overlay`,
//! `Transform`, `Responsive`, `Accessibility`, `DragDrop`) with zero runtime CSS string parsing.
//!
//! ## Quick Start
//!
//! Build a typed [`RowPatch`] using [`StylePatchExt`] and apply it directly to a
//! [`nativeview_store::NodeStore`] node:
//!
//! ```rust
//! use nativeview_abi::ColorRgba;
//! use nativeview_store::{ChangeSet, FlatResource, Length, NodeStore, Rgba, RowPatch, RowPatchView};
//! use nativeview_tables::tables::{register_core_tables, FlexDirection, Layout, Visual};
//! use nativeview_tables::StylePatchExt;
//!
//! register_core_tables();
//! let mut store = NodeStore::new();
//! let mut changes = ChangeSet::default();
//!
//! let patch = RowPatch::new()
//!     .width_pct(100.0)
//!     .height_px(64.0)
//!     .flex_row()
//!     .padding(16.0)
//!     .bg(ColorRgba::rgb(15, 23, 42))
//!     .radius(8.0);
//!
//! let mut words = Vec::new();
//! assert!(patch.write_words(&mut words));
//! let view = RowPatchView::from_words(&words).expect("valid patch");
//!
//! let node = {
//!     let mut tx = store.tx();
//!     let node = tx.create();
//!     tx.apply_row_patch(node, view);
//!     tx.commit_into(&mut changes);
//!     node
//! };
//!
//! let layout = store.row::<Layout>(node);
//! assert_eq!(layout.width(), Length::percent(100.0));
//! assert_eq!(layout.flex_direction(), FlexDirection::Row);
//! assert_eq!(store.row::<Visual>(node).background(), Rgba::rgb(15, 23, 42));
//! ```
//!
//! ## Architecture & Key Modules
//!
//! - [`tables`] — Core `#[derive(NvTable)]` schemas (`Layout`, `Visual`, `Typography`,
//!   `TextContent`, `Transform`, `Scroll`, `Overlay`, `Interaction`, `Accessibility`, `DragDrop`,
//!   `Responsive`, `DebugId`) and their flat resources.
//! - [`style`] — Ergonomic [`StylePatchExt`] fluent builder over [`RowPatch`] and cascade layer
//!   helpers ([`style_layers`]).
//! - [`media`] & [`container`] — Zero-string CSS `@media` and `@container` size/name query
//!   predicates and flat rule tables.
//! - [`interaction`] — Pseudo-state [`InteractionState`] bitflags, [`CursorKind`],
//!   `:focus-visible` modality rules, and zero-alloc cascade traversal.
//! - [`filter`] — CSS `filter` / `backdrop-filter` lists, their spec color matrices, lowering to
//!   blur / color-matrix / drop-shadow stages, and list interpolation.
//! - [`paint`] & [`transform`] — Linear/radial gradients, premultiplied color interpolation, and
//!   2D affine transforms.
//! - [`semantics`] & [`a11y_action`] — WAI-ARIA role/accname resolution, semantic queries, and
//!   platform-independent assistive-technology actions.
//! - [`snapshots`] & [`layout_ext`] — Compact layout/visual snapshots, CSS Grid types, and
//!   `position: sticky` clamping math; [`reveal`] — one-axis scroll-into-view deltas.
//! - [`keyboard`] & [`client_hints`] — Cross-platform soft-keyboard insets, [`keyboard::KeyboardMode`],
//!   browser keyboard geometry, and RFC 8941 SSR
//!   `Sec-CH-*` Client Hints parsing.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

pub mod a11y_action;
pub mod client_hints;
pub mod document_head;
pub mod filter;
pub mod glass;
pub mod container;
pub mod font_settings;
pub mod interaction;
pub mod keyboard;
pub mod layout_ext;
pub mod media;
pub mod paint;
pub mod reveal;
pub mod semantics;
pub use semantics::query as semantics_query;
pub mod shape;
pub mod test_id;
pub mod snapshots;
pub mod style;
pub use style::ext as style_ext;
pub use style::layers as style_layers;
pub mod tables;
pub mod transform;
pub mod wide_color;

pub use shape::{
    BoxShape, BoxShapeRes, BoxShapeView, CONTINUOUS_CORNER_EXTENSION, Callout,
    ContinuousCornerParams, Corner, CornerKind, CornerSpec, Cutout, DimCoord, EdgeNotch, PathVerb,
    PolyVertex, PolyVerticesView, ShapeCmd, ShapeCmdsView, box_shape_contains_point,
    box_shape_view_contains_point, emit_box_shape, emit_box_shape_view, emit_continuous_rrect, pct,
    px, rrect_contains_point,
};
pub use client_hints::{
    ClientHintsSnapshot, DeviceTier, EffectiveConnectionType, SSR_ACCEPT_CH_HEADER,
    SSR_CRITICAL_CH_HEADER, SSR_VARY_HEADER,
};
pub use style_layers::{
    dim_to_length, effective_text_color, STYLE_LAYER_ALL, STYLE_LAYER_LAYOUT,
    STYLE_LAYER_TYPOGRAPHY, STYLE_LAYER_VISUAL,
};
pub use container::{
    CONTAINER_FLAG_HAS_MAX_HEIGHT, CONTAINER_FLAG_HAS_MAX_WIDTH, CONTAINER_FLAG_HAS_MIN_HEIGHT,
    CONTAINER_FLAG_HAS_MIN_WIDTH, ContainerEnv, ContainerQuery, ContainerRule, ContainerRules,
    ContainerRulesIter, ContainerRulesView,
};
pub use font_settings::{
    Axes, Features, FontFeature, FontFeatures, FontFeaturesView, FontNumeric,
    FontSetting, FontSettingKind, FontSettings, FontSettingsView, FontTag, FontVariationAxis,
    FontVariations, FontVariationsView, MAX_FONT_FEATURE_VALUE, MAX_FONT_SETTINGS,
};
pub use tables::AnimationPreset;
pub use wide_color::{f16_to_f32, f32_to_f16, ColorSpace, WideColor};
pub use interaction::{
    resolve_focus_visible, visit_state_rules_in_cascade, CursorKind, FocusModality,
    InteractionState, StateStyleRule,
};
pub use keyboard::{
    effective_bottom_inset, keyboard_insets_from_visual_viewport, KeyboardInsetFlags,
    KeyboardInsets, KeyboardMode, VISUAL_VIEWPORT_KEYBOARD_THRESHOLD_PX,
};
pub use layout_ext::{
    compute_sticky_offset, GridItemPlacement, GridLayout, GridLine, GridSingleTrack, GridTrack,
    GridTrackPlacement, GridTrackUnit, LayoutDirection, LayoutExt, LogicalInlineEdges,
    PositionInsets, PositionMode,
};
pub use media::{
    ColorScheme, MediaEnv, MediaPointer, MediaQuery, ResponsiveRule, MEDIA_FLAG_HAS_MAX_WIDTH,
    MEDIA_FLAG_HAS_MIN_WIDTH, MEDIA_FLAG_HAS_REDUCED_MOTION, MEDIA_FLAG_REDUCED_MOTION_VAL,
};
pub use nativeview_store::{RowPatch, RowPatchView};
pub use paint::{
    lerp_color_premul, normalize_stops, sample_gradient_stops, sample_normalized_stops,
    stops_are_normalized, BackgroundFill, GradientStop, LinearGradient, RadialGradient,
};
pub use snapshots::{
    apply_patch_to_layout, apply_patch_to_layout_ext, apply_patch_to_visual,
    apply_patch_view_to_layout, apply_patch_view_to_layout_ext, apply_patch_view_to_visual,
    transform_from_patch, transform_from_patch_view, LayoutSnapshot, VisualSnapshot,
};
pub use style_ext::StylePatchExt;
pub use test_id::TestIdExt;
pub use tables::{
    Alignment, ColorSchemeHint, ContainerType, CornerCurve, Display, FadingEdgeExtents, FlexWrap, Isolation,
    KeyboardDismissMode, MaintainVisibleContentPosition, OPACITY_OPAQUE_THRESHOLD, Overflow,
    OverflowAnchor, Overlay, OverlayFlags, OverlayLayer, OverlayPlacement, OverlayPresentation,
    HeroTransitionMode, OverscrollBehavior, SharedTransition, SharedTransitionRole,
    ViewTransitionNameScope, VIEW_TRANSITION_NAME_PREFIX, derive_view_transition_name,
    HitOutset, PointerCaptureMode, PointerEvents, Side, TextAlign, TouchAction, UserSelect,
    compute_fading_edge_extents, fading_edge_mask_stops, is_translucent_opacity,
};
pub use transform::{affine_concat, affine_inverse_map_point, affine_map_point, Transform2D};

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_abi::ColorRgba;
    use nativeview_store::{ChangeSet, FlatResource, Length, NodeStore, Rgba};

    #[test]
    fn applies_typed_row_patch_directly_to_nodestore_word_tables() {
        tables::register_core_tables();
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let patch = RowPatch::new()
            .width_pct(100.0)
            .height_px(64.0)
            .flex_row()
            .gap(12.0)
            .padding(16.0)
            .bg(ColorRgba::rgb(15, 23, 42))
            .color(ColorRgba::WHITE)
            .radius(8.0)
            .font_weight(700);
        let mut words = Vec::new();
        assert!(patch.write_words(&mut words));
        let view = RowPatchView::from_words(&words).expect("valid patch view");

        let n = {
            let mut tx = store.tx();
            let n = tx.create();
            tx.apply_row_patch(n, view);
            tx.commit_into(&mut changes);
            n
        };

        let l = store.try_row::<tables::Layout>(n).unwrap();
        assert_eq!(l.width(), Length::percent(100.0));
        assert_eq!(l.height(), Length::points(64.0));
        assert_eq!(l.flex_direction(), tables::FlexDirection::Row);
        assert_eq!(l.row_gap(), Length::points(12.0));
        assert_eq!(l.column_gap(), Length::points(12.0));
        assert_eq!(l.padding_top(), Length::points(16.0));

        let v = store.try_row::<tables::Visual>(n).unwrap();
        assert_eq!(v.background(), Rgba::rgb(15, 23, 42));
        assert_eq!(v.border_radius(), 8.0);

        let t = store.try_row::<tables::Typography>(n).unwrap();
        assert_eq!(t.color(), Rgba::WHITE);
        assert_eq!(t.font_weight(), 700);

        for expected in [
            tables::Display::Inline,
            tables::Display::InlineBlock,
            tables::Display::InlineFlex,
            tables::Display::Contents,
            tables::Display::Block,
            tables::Display::Grid,
            tables::Display::None,
        ] {
            let dp = RowPatch::new().display(expected);
            words.clear();
            assert!(dp.write_words(&mut words));
            let dp_view = RowPatchView::from_words(&words).expect("valid display patch view");
            let mut tx = store.tx();
            tx.apply_row_patch(n, dp_view);
            tx.commit_into(&mut changes);
            assert_eq!(store.try_row::<tables::Layout>(n).unwrap().display(), expected);
        }
    }
}
