//! Cross-platform core word tables (`tables::*`), responsive/state style patches, paint fills,
//! and 2D transforms (zero runtime CSS string parsing).
//!
//! Zero dependencies on optional capability modules (`motion`, `svg`, `canvas`, `blur`, `webview`,
//! `video`, `camera`, `web-element`, `web-html`).

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

pub mod client_hints;
pub mod input_hints;
pub mod interaction;
pub mod keyboard;
pub mod layout_ext;
pub mod media;
pub mod paint;
pub mod semantics;
mod semantics_accname;
pub mod semantics_query;
mod semantics_role;
mod semantics_types;
pub mod shortcuts;
pub mod shortcuts_keys;
pub mod snapshots;
pub mod style_ext;
pub mod style_layers;
pub mod tables;
pub mod transform;

pub use client_hints::{
    ClientHintsSnapshot, SSR_ACCEPT_CH_HEADER, SSR_CRITICAL_CH_HEADER, SSR_VARY_HEADER,
};
pub use input_hints::{AutofillHint, InputMode};
pub use interaction::{
    CursorKind, FocusModality, InteractionState, StateStyleRule, resolve_cursor_from_view,
    resolve_focus_visible, resolve_layout_and_style_from_view, resolve_patch_from_view,
    resolve_style_from_view, visit_state_rules_in_cascade,
};
pub use keyboard::{
    KeyboardInsetFlags, KeyboardInsets, VISUAL_VIEWPORT_KEYBOARD_THRESHOLD_PX,
    effective_bottom_inset, keyboard_insets_from_visual_viewport,
};
pub use layout_ext::{
    GridItemPlacement, GridLayout, GridLine, GridSingleTrack, GridTrack, GridTrackPlacement,
    GridTrackUnit, LayoutDirection, LayoutExt, LogicalInlineEdges, PositionInsets, PositionMode,
    compute_sticky_offset,
};
pub use media::{
    ColorScheme, MEDIA_FLAG_HAS_MAX_WIDTH, MEDIA_FLAG_HAS_MIN_WIDTH, MEDIA_FLAG_HAS_REDUCED_MOTION,
    MEDIA_FLAG_REDUCED_MOTION_VAL, MediaEnv, MediaPointer, MediaQuery, ResponsiveRule,
};
pub use nve_store::{RowPatch, RowPatchView};
pub use paint::{
    BackgroundFill, GradientStop, LinearGradient, RadialGradient, lerp_color_premul,
    normalize_stops, sample_gradient_stops, sample_normalized_stops, stops_are_normalized,
};
pub use semantics::{
    MAX_SEMANTIC_TREE_DEPTH, NativeRole, ResolvedRole, SemanticScratch, SemanticStyleOracle,
    StaticSemanticOracle, compute_accessible_name_into, has_semantic_inline_descendant,
    is_open_modal, is_presentational_conflict_focusable, is_semantic_inline_node,
    is_semantically_excluded, is_subtree_closed_overlay, is_subtree_pruned, is_within_subtree,
    node_matches_role, resolve_effective_disabled, resolve_effective_visibility_hidden,
    resolve_node_role, resolve_semantic_role, text_input_resolved_role, topmost_open_modal,
    topmost_open_modal_with_oracle, walk_inline_descendants,
};
pub use semantics_query::{RoleQuery, SemanticQueryError, SemanticTree, TextMatch};
pub use shortcuts::{
    KeyTrigger, PackedShortcutRule, ShortcutId, ShortcutInput, ShortcutInputPolicy,
    ShortcutRegistry, ShortcutScopeId, ShortcutSpec,
};
pub use shortcuts_keys::{
    KeyMatchKind, ModFlags, NamedShortcutKey, PhysicalKeyCode, PlatformKeyStyle, ResolvedMods,
};
pub use snapshots::{
    LayoutSnapshot, VisualSnapshot, apply_patch_to_layout, apply_patch_to_layout_ext,
    apply_patch_to_visual, apply_patch_view_to_layout, apply_patch_view_to_layout_ext,
    apply_patch_view_to_visual, transform_from_patch, transform_from_patch_view,
};
pub use style_ext::StylePatchExt;
pub use style_layers::{
    STYLE_LAYER_ALL, STYLE_LAYER_LAYOUT, STYLE_LAYER_TYPOGRAPHY, STYLE_LAYER_VISUAL, dim_to_length,
    effective_text_color,
};
pub use tables::{
    Alignment, Display, FlexWrap, Isolation, OPACITY_OPAQUE_THRESHOLD, Overflow, OverflowAnchor,
    Overlay, OverlayFlags, OverlayLayer, OverlayPlacement, OverscrollBehavior, PointerCaptureMode,
    PointerEvents, Side, TextAlign, UserSelect, is_translucent_opacity,
};
pub use transform::{Transform2D, affine_concat, affine_inverse_map_point, affine_map_point};

#[cfg(test)]
mod tests {
    use super::*;
    use nve_abi::ColorRgba;
    use nve_store::{ChangeSet, FlatResource, Length, NodeStore, Rgba};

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
            assert_eq!(
                store.try_row::<tables::Layout>(n).unwrap().display(),
                expected
            );
        }
    }
}
