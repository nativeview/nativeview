//! Cross-platform core word tables ([`tables`]), responsive/state style patches ([`StylePatchExt`]),
//! typed paint fills ([`paint`]), minimal shape IR ([`shape`]), and 2D transforms ([`transform`])
//! for Native View Engine.
//!
//! ![NodeStore Data-Oriented Layout](https://nativeview.org/assets/docs/nodestore-layout.svg)
//!
//! Most applications depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella
//! crate. Depend on `nativeview-tables` directly when building layout engines, compositors,
//! accessibility adapters, or capability modules that read/write core [`nativeview_store::NodeStore`]
//! tables (`Layout`, `GridLayout`, `GridItem`, `Visual`, `Typography`, `TextContent`, `Transform`,
//! `Responsive`, `Interaction`, `DragDrop`, `Accessibility`, `DebugId`, `Scroll`, `Overlay`,
//! `SharedTransition`) with zero runtime CSS string parsing.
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
//! - [`tables`] — Core `#[derive(NvTable)]` schemas (`Layout`, `GridLayout`, `GridItem`, `Visual`,
//!   `Typography`, `TextContent`, `Transform`, `Responsive`, `Interaction`, `DragDrop`,
//!   `Accessibility`, `DebugId`, `Scroll`, `Overlay`, `SharedTransition`) and their flat resources.
//! - [`style`] — Ergonomic [`StylePatchExt`] fluent builder over [`RowPatch`] and cascade layer
//!   helpers ([`style_layers`]).
//! - [`media`] & [`container`] — Zero-string CSS `@media` and `@container` size/name query
//!   predicates and flat rule tables.
//! - [`interaction`] — Pseudo-state [`InteractionState`] bitflags, [`CursorKind`],
//!   `:focus-visible` modality rules, and zero-alloc cascade traversal.
//! - [`filter`] — CSS `filter` / `backdrop-filter` lists, their spec color matrices, lowering to
//!   blur / color-matrix / drop-shadow stages, and list interpolation.
//! - [`font_settings`] & [`wide_color`] — OpenType font variation/feature `FlatResource` codecs
//!   and wide-gamut color space encodings.
//! - [`paint`], [`shape`], [`layout_ext`], & [`transform`] — Linear/radial gradients, minimal
//!   `BoxShapeRes` wire/table IR, CSS Grid & sticky layout types, and 2D affine transforms.
//! - [`test_id`] — `DebugId::test_id` lookup helper ([`TestIdExt`]).

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

pub use nativeview_abi::{keyboard, reveal};
pub mod filter;
pub mod container;
pub mod font_settings;
pub mod interaction;
pub mod layout_ext;
pub mod media;
pub mod paint;
pub mod shape;
pub mod test_id;
pub mod style;
pub use style::ext as style_ext;
pub use style::layers as style_layers;
pub mod tables;
pub use tables::resources::rules;
pub mod transform;
pub mod usage;
pub mod wide_color;

pub use shape::{
    BoxShape, BoxShapeRes, BoxShapeView, Corner, CornerKind, CornerSpec, DimCoord, PolyVertex,
    PolyVerticesView, ShapeCmd, ShapeCmdsView, ShapeFillRule, ShapePath, pct, px,
};
pub use style_layers::{
    dim_to_length, effective_text_color, STYLE_LAYER_ALL, STYLE_LAYER_LAYOUT,
    STYLE_LAYER_TYPOGRAPHY, STYLE_LAYER_VISUAL,
};
pub use container::{
    CONTAINER_FLAG_HAS_MAX_HEIGHT, CONTAINER_FLAG_HAS_MAX_WIDTH, CONTAINER_FLAG_HAS_MIN_HEIGHT,
    CONTAINER_FLAG_HAS_MIN_WIDTH, ContainerEnv, ContainerQuery,
};
pub use font_settings::{
    Axes, Features, FontFeature, FontFeatures, FontFeaturesView, FontNumeric,
    FontSetting, FontSettingKind, FontSettings, FontSettingsView, FontTag, FontVariationAxis,
    FontVariations, FontVariationsView, MAX_FONT_FEATURE_VALUE, MAX_FONT_SETTINGS,
};
pub use tables::AnimationPreset;
pub use tables::text::{resolve_inherited_text_color, text_of_test_id};
pub use wide_color::{f16_to_f32, f32_to_f16, ColorSpace, WideColor};
pub use interaction::{
    node_selectors_of, resolve_focus_visible, style_rules_of, visit_state_style_rules_in_cascade,
    CursorKind, FocusModality, InteractionState,
};
pub use layout_ext::{
    clamp_sticky_axis, compute_sticky_offset, compute_sticky_offset_directed, GridItemPlacement,
    GridLayout, GridLine, GridSingleTrack, GridTrack,
    GridTrackPlacement, GridTrackUnit, LayoutDirection, LayoutExt, LogicalInlineEdges,
    PositionInsets, PositionMode, RepeatCount,
};
pub use media::{
    ColorScheme, MediaContrast, MediaContrastPref, MediaEnv, MediaOrientation, MediaPointer,
    MediaQuery, MEDIA_FLAG_FORCED_COLORS_VAL, MEDIA_FLAG_HAS_FORCED_COLORS,
    MEDIA_FLAG_HAS_MAX_WIDTH, MEDIA_FLAG_HAS_MIN_WIDTH, MEDIA_FLAG_HAS_REDUCED_MOTION,
    MEDIA_FLAG_NOT_PRINT, MEDIA_FLAG_PRINT, MEDIA_FLAG_REDUCED_MOTION_VAL,
};
pub use rules::{
    AttrMatch, AttrMatchView, ContainerAtom, ContainerAtomView, HasChildPredicate,
    HasChildPredicateView, LAYER_COUNT, LAYER_NAMES, MAX_ATTR_ATOMS, MAX_CONTAINER_ATOMS,
    NodeSelectors, NodeSelectorsAttrIter, NodeSelectorsView, RulePredicate, RulePredicateView,
    RuleSummaryMask, StatePredicate, StructuralFlags, StyleRule, StyleRuleView, StyleRules,
    StyleRulesIter, StyleRulesView, TargetStateMatch, TargetStateMatchView, layer_name,
};
pub use nativeview_store::{RowPatch, RowPatchView};
pub use paint::{
    lerp_color_premul, normalize_stops, sample_gradient_stops, sample_normalized_stops,
    stops_are_normalized, BackgroundFill, ConicGradient, GradientStop, LinearGradient,
    RadialGradient,
};
pub use style_ext::StylePatchExt;
pub use test_id::{TestIdError, TestIdExt};
pub use tables::{
    calc_field, Alignment, BlendMode, BorderCornerJoin, BorderStyle, BoxBorders, BoxBordersView,
    CalcEvalEnv, CalcExpr, CalcExprView, CalcOp, CalcTable, CalcTableView, ColorSchemeHint,
    ContainerType, CornerCurve, CornerRadiusMode, CornerShapeKind, CutoutShapesIter,
    CutoutShapesView, DashAlign, DashPattern, Display, EdgeStripe, EdgeStripeSide,
    FadingEdgeExtents, FlexWrap, GridAutoFlow, Isolation, KeyboardDismissMode,
    MaintainVisibleContentPosition, MaskImage, MaskImageKind, MaskImageRes, MaskImageView,
    MaskMode, OPACITY_OPAQUE_THRESHOLD, Overflow, OverflowAnchor, Overlay, OverlayFlags,
    OverlayLayer, OverlayPlacement, OverlayPresentation, HeroTransitionMode, OverscrollBehavior,
    ResolvedBoxBorders, ResolvedEdgeStripe, ResolvedRing, ResolvedSideBorder, SharedTransition,
    SharedTransitionRole, HitOutset, KeyModifiers, MenuInputs, PointerCaptureMode, PointerEvents, Side, StrokeCap,
    TextAlign, TextDecorationStyle, TouchAction, UserSelect, compute_fading_edge_extents,
    fading_edge_mask_stops, is_translucent_opacity, ring_outset_extent,
};
pub use transform::{
    affine_concat, affine_inverse_map_point, affine_map_point, safe_skew_deg, safe_skew_tan,
    Mat4, MAX_SKEW_DEG, Transform2D, Transform3D,
};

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
