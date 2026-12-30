//! Shared `NodeStore` layout engine, CSS stacking/scroll/overlay/focus scene graph, paragraph
//! compilation, and visual inspector primitives for Native View Engine.
//!
//! ![Native View Engine Architecture Overview](https://nativeview.org/assets/docs/arch-overview.svg)
//!
//! Most applications depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella
//! crate. Depend on `nativeview-layout` directly when implementing custom [`StoreLayoutEngine`]
//! backends (e.g., Yoga), custom [`TextMeasurer`] or [`ScrollPhysicsEngine`] integrations, or
//! renderer/host runtimes built around [`LaidOutScene`].
//!
//! ## Quick Start
//!
//! Build a tree in [`nativeview_store::NodeStore`], commit it into a [`LaidOutScene`] backed by
//! `TaffyStoreLayout` (requires the `taffy` feature), and query resolved layout rectangles:
//!
//! ```rust
//! use nativeview_engine::Viewport;
//! use nativeview_layout::{LaidOutScene, TaffyStoreLayout};
//! use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
//! use nativeview_tables::tables::{FlexDirection, Layout};
//!
//! let mut store = NodeStore::new();
//! let mut changes = ChangeSet::default();
//!
//! let child = {
//!     let mut tx = store.tx();
//!     tx.edit::<Layout>(NodeId::ROOT)
//!         .width(Length::points(300.0))
//!         .height(Length::points(200.0))
//!         .flex_direction(FlexDirection::Column)
//!         .padding_top(Length::points(16.0))
//!         .padding_left(Length::points(16.0));
//!     let child = tx.create();
//!     tx.append_child(NodeId::ROOT, child);
//!     tx.edit::<Layout>(child)
//!         .width(Length::points(120.0))
//!         .height(Length::points(40.0));
//!     tx.commit_into(&mut changes);
//!     child
//! };
//!
//! let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
//! scene.set_viewport(Viewport { width: 300.0, height: 200.0, scale_factor: 1.0 });
//! let outcome = scene.commit_frame(&store, &changes);
//! assert!(outcome.layout_ran);
//!
//! let rect = scene.layout_of(child).expect("child laid out");
//! assert_eq!((rect.x, rect.y, rect.width, rect.height), (16.0, 16.0, 120.0, 40.0));
//! ```
//!
//! ## Architecture & Key Modules
//!
//! - [`LaidOutScene`] — Per-surface laid-out view combining a [`StoreLayoutEngine`], viewport,
//!   [`TextMeasurer`], scroll offsets & [`ScrollPhysicsEngine`], top-layer [`OverlayState`],
//!   CSS 2.1 Appendix E [`StackingPlan`], hit-testing, and [`FocusTraversalPolicy`].
//! - `TaffyStoreLayout` (behind `feature = "taffy"`) — Opt-in incremental Taffy 0.17 layout
//!   engine operating directly over `NodeStore` word columns with zero tree copies.
//! - [`ParagraphStore`] — Zero-allocation steady-state inline paragraph compiler and run slabs.
//! - [`overlay`] — Pure-Rust anchored overlay flip/shift/auto-size solver and submenu safe-polygon
//!   hover corridor math.
//! - [`inspector`] — Backend-agnostic box-model edges, stacking-reason diagnostics, layout
//!   warnings, and zero-allocation paint-flash heat tracking.
//! - [`scene`] — Stacking trees, style cascade, pointer/gesture resolution, and top-layer
//!   conformance helpers.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

mod anchor;
mod drag;
pub mod edit_host;
mod engine;
pub mod inspector;
pub mod interaction;
mod leaf_hit_test;
mod leaf_measure;
mod measure;
pub mod overlay;
mod overlay_corridor;
mod paragraph;
mod pixel_grid;
pub mod responsive;
pub mod scene;
mod spatial;
#[cfg(feature = "taffy")]
mod taffy_store;
mod text;
use self::text as text_layout;
use self::text::inherit as text_inherit;
use self::text::metrics as text_metrics;
mod text_selection;
mod top;

pub use drag::{TextDragContributor, register_text_drag_contributor};
pub use edit_host::{
    A11yEditOp, EditCtx, EditHandler, EditImeEvent, EditKeyInput, EditKeyOutcome, EditOutcome,
};
pub use engine::{DynLayoutEngine, SizeConstraints, StoreLayoutEngine, SurfaceMeasure};
pub use leaf_hit_test::{
    ForegroundLeafHitHook, LeafHitOutcome, LeafHitTestContext, LeafHitTestHook,
};
pub use leaf_measure::{
    AvailableSpace, LeafInsets, LeafMeasureContext, LineWidths, LeafMeasureHook, Size, replaced_intrinsic_size,
};
#[cfg(feature = "devtools")]
pub use inspector::{
    DevToolsAgent, DevToolsContext, DevToolsEffects, DevToolsStore, NodeHeatInfo,
    compute_node_diagnostics,
};
pub use inspector::{
    CompactEdges, DEFAULT_FLASH_TTL, InspectorFlags, InspectorHeatTracker, InspectorNodeSnapshot,
    LayoutWarningFlags, MAX_FLASH_RECTS, NODE_HEAT_FLASHING, NODE_HEAT_OCCUPIED, NodeHeat,
    ResolvedBoxEdges, SceneDirtyKind, StackingReasonFlags, compute_layout_warnings,
    compute_stacking_reasons, margin_edge_bands, resolve_fallback_box_edges, ring_bands,
};
pub use measure::{
    HeuristicTextMeasurer, PlaceholderLayout, ResolvedTextOverflow, ResolvedTextStyle,
    TextMeasurer, TextStyle,
};
pub use text_inherit::resolve_inherited_text;
pub use text_layout::{
    cjk_break::{
        CjkLine, break_cjk_lines, can_break_between, cjk_break_penalty, contains_cjk,
        is_cjk_char, is_inseparable_pair, is_kinsoku_no_end, is_kinsoku_no_start,
    },
    StyledRange, TextCluster, TextLayout, TextLine,
};
pub use text_metrics::{
    CaretRect, TextHitPosition, TextMetrics, clamp_char_boundary, count_explicit_lines,
    fallback_line_metrics, paragraph_start_byte,
};
pub use text_selection::{
    FIND_ACTIVE_FILL_DARK, FIND_ACTIVE_FILL_LIGHT, FIND_PASSIVE_FILL_DARK, FIND_PASSIVE_FILL_LIGHT,
    MAX_TEXT_HIGHLIGHT_SPANS, SELECTION_FILL_DARK, SELECTION_FILL_LIGHT, SELECTION_HANDLE_DARK,
    SELECTION_HANDLE_HIT_RADIUS, SELECTION_HANDLE_KNOB_RADIUS, SELECTION_HANDLE_LIGHT,
    SELECTION_HANDLE_STEM_WIDTH, SelectionGeometry, SelectionHandleGeometry, SelectionHandleKind,
    SelectionMoveUnit, TEXT_HIGHLIGHT_FLAG_DARK_SCHEME, TEXT_HIGHLIGHT_FLAG_END_HANDLE,
    TEXT_HIGHLIGHT_FLAG_START_HANDLE, TextHighlightKind, TextHighlightSpan,
    TextHighlights, TextHighlightsView, compute_selection_handles, compute_selection_handles_at,
    hit_test_selection_handle, resolve_highlight_color, selection_handle_color,
    step_selection_offset, update_selection_highlight,
};
pub use paragraph::{InheritedText, ParagraphStore};
pub use paragraph::run::{FontSettingLen, FontSettingOffset, RunFontSettings, style_text_run};
pub use paragraph::measure_cache::{ParagraphMeasureCache, paragraph_view_layout_hash};
pub use paragraph::measure::{
    default_measure_paragraph, heuristic_hit_test_paragraph,
    heuristic_layout_paragraph_placeholders, heuristic_measure_paragraph,
    heuristic_paragraph_run_bounds, paragraph_run_features, paragraph_run_variations,
    paragraph_runs, paragraph_text_str, paragraph_wraps, paragraph_wraps_with, run_font_family,
    run_line_height_points, run_text_slice, sanitize_run_font_size, single_run_text_style,
};
pub use nativeview_abi::FocusMove;
pub use nativeview_engine::LayoutRect;
pub use spatial::SpatialGrid2D;
pub use scene::{
    BAND_CULL_MIN_ITEMS, BandAxis, CloseRequestAction, FocusTraversalCtx, FocusTraversalOutcome,
    FocusTraversalPolicy, FocusTraversalScratch, FocusTraverseFlags, FocusTraverseOutFlags,
    EpochTransformOverrides, HitOverrideSourceId, HitOverrides, TransformOverrides,
    ItemOutsetPads, SceneGeometry, ScopeBand, TabOrderPolicy, CS_CLIPS, CS_HAS_SCROLL,
    CS_IS_STICKY, CS_IS_TOP_LAYER, CS_IS_TRANSFORM, ClipScrollIdx, ClipScrollNode, CommitHooks,
    CommitOutcome, InteractionChange, InstantScrollPhysics, ItemCount, ItemPaintPhase,
    LAYOUT_HYSTERESIS_PX, LaidOutScene, NoCommitHooks, OverlayState, PressOutcome, ResolvedOverlay,
    SCOPE_ALL_DESC_CLIPPED, SCOPE_CLIPS, SCOPE_HAS_CLIPPING_DESCENDANT, SCOPE_HAS_SCROLL,
    SCOPE_IS_MODAL, SCOPE_IS_STICKY, SCOPE_IS_TOP_LAYER, SPATIAL_GRID_THRESHOLD,
    SceneStackingStyleSource, ScopeIdx, ScopeKind, ScopeSpatialGrid, AxisAnchorTarget, ScrollAxis, ScrollBoundsLookup, ScrollChainOutcome,
    ScrollContainerCtx, ScrollDeltaResult, ScrollGestureEnd, ScrollInputKind, ScrollOffsets,
    ScrollPhysicsEngine, ScrollTimestampMs, ScrollTouchPhase, AxisSnapParams, AxisSnapSolver,
    ResolvedSnapContainer, ResolvedSnapTarget,
    SnapItemIndex, SnapItemSpan, for_each_snap_item, item_snap_offset, resolve_axis_snap, resolve_axis_snap_iter,
    resolve_scene_active_snap_index, resolve_scene_axis_snap, scroll_snap_proximity_threshold,
    StackingBucket, StackingItem,
    StackingNodeRole, StackingOverrides, StackingPlan, StackingScope, StackingStyleSource,
    StyleCascade, EffectiveBox, ResponsivePatches, NoResponsivePatches, TopLayerScope,
    PressedOverlay, TopLayerPress, ZOrder, axis_anchor_is_partial, bucket_for_sc_z,
    close_request_owner, color_scheme_inputs_touched, compute_axis_anchor_target, hide_popovers_until, top_layer_press,
    topmost_modal_index, classify_node_sc_with_parent_display, compute_scroll_content_size,
    default_px_per_line, effective_scrollbar_content, for_each_scrollbar_thumb_geom, for_each_scrollbar_thumb_geom_rtl,
    intersect_rects, intersects_clip, layout_snapshot_of, outermost_color_scheme, scrollbar_thumb_drag_offset,
    scrollbar_thumb_drag_offset_rtl, scrollbar_thumbs, scrollbar_thumbs_rtl, shows_scrollbars, SCROLLBAR_THUMB_COLOR, normalize_shift_wheel,
    MaintainAnchorParams, ScrollAnchorBox, push_unique_node, resolve_node_sc_state,
    store_find_maintain_anchor, store_maintain_container_affected,
    store_resolve_maintain_list_parent, visible_item_band,
    visible_point_band, visual_snapshot_of,
};
pub use anchor::{
    AnchorIndex, AnchoredFallbackSubtreeRules, is_after_in_tree_order, is_ancestor_of,
    is_scroll_container, owner_anchor_scope, subtree_has_anchored_fallback_rules,
};
pub use pixel_grid::{round_to_pixel_grid, sanitize_scale_factor};
pub use responsive::text::ResponsiveTextEnv;
#[cfg(feature = "taffy")]
pub use taffy_store::TaffyStoreLayout;
pub use top::TopLayerIndex;
pub use scene::state_rules_patch_box;
pub use scene::pointer::{
    with_mouse_sample, CoreArenaView, GestureEngine, GestureEngineCx, PointerHitTest, PointerOutcomeFlags,
    PointerProbe, PointerResolution, TrackpadProbe,
};
pub use top::display::{DisplayEnv, MeasuredResponsiveEnv};

pub use nativeview_store::MAX_TREE_DEPTH;
