//! Core `#[derive(NvTable)]` word tables, shared resource codecs, and realization priority order.
//!
//! Every node in `NodeStore` is a bare `NodeId` with attached tables. Backends derive a uniform
//! `primary_slot: TableSlot` from attached tables using [`core_realization_order`]; modules
//! (SVG, Canvas, Blur, WebView, Video, Camera, WebElement, WebHtml, 3P plugins) define their own
//! tables in standalone crates under `packages/modules/<cap>/`.

pub mod accessibility;
pub mod box_shadow;
pub mod drag_drop;
pub mod interaction;
pub mod layout;
pub mod list_marker;
pub mod overlay;
pub mod resources;
pub mod responsive;
pub mod scroll;
pub mod shared_transition;
pub mod text;
pub mod text_transform;
pub mod visual;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod validation_tests;

pub use box_shadow::BoxShadow;
pub use drag_drop::{DragAcceptMask, DragDrop, DragDropMut, DragDropRef, DropEffect};
pub use interaction::{
    Accessibility, AccessibilityMut, AccessibilityRef, AriaAutoComplete, AriaCurrent, AriaHasPopup,
    AriaLive, AriaOrientation, AriaRole, AriaTriState, ControlCoreAttrs, CursorKind, DebugId,
    DebugIdMut, DebugIdRef, FocusRequestToken, HitOutset, Interaction, InteractionMut,
    InteractionRef, KeyModifiers, MenuInputs, PointerCaptureMode, PointerEvents, TabIndex, TouchAction,
};
pub use layout::{
    AlignContent, AlignItems, AlignSelf, BoxSizing, ContainerType, Direction, Display,
    FlexDirection, FlexWrap, GridAutoFlow, GridItem, GridItemMut, GridItemRef, GridLayout,
    GridLayoutMut, GridLayoutRef, GridLine, JustifyContent, LAYOUT_WORDS, Layout, LayoutMut,
    LayoutRef, Position, ScrollSnapAlign, ScrollSnapStop, has_visual_children, is_node_rtl,
    resolve_node_rtl,
};
pub use overlay::{
    Alignment, AnchorFallbackKind, AnchorFlags, AnchorPlacement, AnchorSizeMatch, Overlay,
    OverlayFlags, OverlayLayer, OverlayMut, OverlayPlacement, OverlayPresentation, OverlayRef,
    ResolvedAnchorFallback, Side, TopLayerState, DEFAULT_OVERLAY_BACKDROP,
};
pub use resources::{
    calc_field, AriaRelations, AriaRelationsView, BackgroundFillRes, BackgroundFillView,
    BOX_BORDERS_MAX_WORDS, BOX_SHADOWS_RECORD, MASK_IMAGE_RECORD, BorderSideMask, BoxBorders,
    BoxBordersView, BoxShadows, BoxShadowsIter, BoxShadowsView,
    CalcEvalEnv, CalcExpr, CalcExprView, CalcOp, CalcOpsIter, CalcTable, CalcTableIter,
    CalcTableView, CutoutShapesIter, CutoutShapesView, DashAlign, DashPattern, EdgeStripe,
    EdgeStripeSide, GradientStopsIter, GradientStopsView, GridRepeatView, GridSingleTracksIter,
    GridTrackView, GridTracks, GridTracksIter, GridTracksView, GRID_TRACKS_FLAG_SUBGRID,
    MAX_CALC_ENTRIES, MAX_CALC_PROGRAM_WORDS, MAX_CALC_STACK, MAX_REPEAT_TRACKS, MaskImage,
    MaskImageKind, MaskImageRes, MaskImageView, MaskMode, NodeSelectors, NodeSelectorsAttrIter,
    NodeSelectorsView, ResolvedBoxBorders, ResolvedEdgeStripe, ResolvedRing, ResolvedSideBorder,
    RingFlags, RuleSummaryMask,
    SEM_SLOT_BOTTOM, SEM_SLOT_LEFT, SEM_SLOT_RIGHT, SEM_SLOT_RING, SEM_SLOT_RING_OFFSET,
    SEM_SLOT_TOP, StrokeCap, StyleRule, StyleRuleView, StyleRules, StyleRulesIter, StyleRulesView,
    ring_outset_extent, FIND_ACTIVE_FILL_DARK, FIND_ACTIVE_FILL_LIGHT, FIND_PASSIVE_FILL_DARK,
    FIND_PASSIVE_FILL_LIGHT, MAX_TEXT_HIGHLIGHT_SPANS, SELECTION_FILL_DARK, SELECTION_FILL_LIGHT,
    SELECTION_HANDLE_DARK, SELECTION_HANDLE_LIGHT, TEXT_HIGHLIGHT_FLAG_DARK_SCHEME,
    TEXT_HIGHLIGHT_FLAG_END_HANDLE, TEXT_HIGHLIGHT_FLAG_START_HANDLE, TEXT_HIGHLIGHT_POLICY,
    TextHighlightKind, TextHighlightSpan, TextHighlights, TextHighlightsView,
    resolve_highlight_color, selection_handle_color,
};
pub use responsive::{Responsive, ResponsiveMut, ResponsiveRef};
pub use scroll::{
    FadingEdgeExtents, KeyboardDismissMode, MaintainVisibleContentPosition, OverflowAnchor,
    OverscrollBehavior, Scroll, ScrollAxes, ScrollChildIndex, ScrollMut, ScrollRef,
    ScrollSnapAxis, ScrollSnapStrictness, Scrollbars, compute_fading_edge_extents, compute_fading_edge_extents_rtl,
    fading_edge_mask_stops,
};
pub use shared_transition::{
    HeroTransitionMode, SharedTransition, SharedTransitionMut, SharedTransitionRef,
    SharedTransitionRole,
};
pub use list_marker::{GeneratedText, ListStylePosition, ListStyleType, MarkerPart};
pub use text::{
    FontStyle, OverflowWrap, TextAlign, TextContent, TextContentMut, TextContentRef,
    TextDecoration, TextDecorationStyle, TextOverflow, TextTransform, TextWrap, Typography,
    TypographyMut, TypographyRef, UserSelect, VerticalAlign, WhiteSpace, WordBreak,
    resolve_inherited_font, resolve_inherited_font_explicit, resolve_inherited_font_or_override,
    resolve_inherited_text_overflow, resolve_inherited_text_overflow_ids,
};
pub use visual::{
    BackfaceVisibility, BlendMode, BorderCornerJoin, BorderStyle, CornerCurve, CornerRadiusMode,
    CornerShapeKind, Isolation, OPACITY_OPAQUE_THRESHOLD, OutlineOuterBox, Overflow,
    TRANSFORM_WORDS, Transform, TransformMut, TransformRef, TransformStyle, TransformValue,
    Visibility, Visual, VisualMut, VisualRef, is_translucent_opacity, outline_outset_extent,
};

pub use nativeview_abi::{DragDropEvent, EventSet, InteractionEvent, LayoutEvent, ScrollEvent};
use nativeview_store::{NvTable, RealizationOrder, TableSet};

/// Standard `watched_slots()` bitset (`Visual | Typography | Interaction | Layout`) shared by
/// interactive control plugins across backends.
#[inline]
pub fn interactive_watched_slots() -> TableSet {
    TableSet(
        Visual::slot().bit()
            | Typography::slot().bit()
            | Interaction::slot().bit()
            | Layout::slot().bit(),
    )
}

/// `watched_slots()` bitset (`Layout | Visual | Typography`) of a leaf that paints its box and text
/// itself.
#[inline]
pub fn paint_watched_slots() -> TableSet {
    TableSet::of([Layout::slot(), Visual::slot(), Typography::slot()])
}

/// Default `watched_slots()` bitset (`Visual | Typography | Interaction | Layout | Accessibility`)
/// shared by interactive control plugins that also reflect accessibility state.
#[inline]
pub fn default_control_watched_slots() -> TableSet {
    TableSet(interactive_watched_slots().raw() | Accessibility::slot().bit())
}

const _: () = {
    assert!(Interaction::KEY.0 == nativeview_abi::NV_TABLE_INTERACTION.0);
    assert!(Scroll::KEY.0 == nativeview_abi::NV_TABLE_SCROLL.0);
    assert!(Layout::KEY.0 == nativeview_abi::NV_TABLE_LAYOUT.0);
    assert!(DragDrop::KEY.0 == nativeview_abi::NV_TABLE_DRAG_DROP.0);
};

macro_rules! define_core_tables {
    ($($table:ident),+ $(,)?) => {
        /// Canonical descriptor list of every cross-platform core table.
        pub const CORE_TABLE_DESCS: &[&nativeview_store::TableDesc] = &[$(&$table::DESC),+];

        /// Registers every cross-platform core table in the process-global table registry.
        /// Idempotent and fast after the first call.
        pub fn register_core_tables() {
            $(let _ = $table::slot();)+
            nativeview_store::NodeStore::register_inline_box_rule(
                Layout::slot(),
                usize::from(Layout::DISPLAY.word()),
                Layout::DISPLAY.shift(),
                Layout::DISPLAY.mask() >> Layout::DISPLAY.shift(),
                (1u16 << (Display::InlineBlock as u16)) | (1u16 << (Display::InlineFlex as u16)),
            );
        }
    };
}

define_core_tables!(
    Layout,
    GridLayout,
    GridItem,
    Visual,
    Typography,
    TextContent,
    Transform,
    Responsive,
    Interaction,
    DragDrop,
    Accessibility,
    DebugId,
    Scroll,
    Overlay,
    SharedTransition,
);

/// Every core resource whose host readers are generated from its descriptor.
pub const CORE_FLAT_RECORDS: &[&nativeview_codec::FlatRecordDesc] =
    &[&MASK_IMAGE_RECORD, &BOX_SHADOWS_RECORD, &crate::filter::FILTER_LIST_RECORD];

/// Deterministic 64-bit XXH64 schema digest over [`CORE_TABLE_DESCS`].
///
/// Independent of process-global lazy table registration order or optional module tables (such as
/// `Canvas` or `Svg`), so cold Frame-0 pre-warm always matches saved `frame0.nv02` footers.
pub fn core_tables_schema_hash() -> u64 {
    nativeview_store::tables_schema_hash(CORE_TABLE_DESCS)
}

/// Returns `true` when `id` owns an [`Overlay`] row whose [`OverlayFlags::OPEN`] flag is unset
/// (matching Web's `.nv:is(dialog:not([open]),[popover]:not(:popover-open)){display:none}`).
#[inline]
pub fn is_closed_overlay(store: &nativeview_store::NodeStore, id: nativeview_store::NodeId) -> bool {
    store
        .try_row::<Overlay>(id)
        .is_some_and(|ov| !ov.options().contains(OverlayFlags::OPEN))
}

/// Returns `true` when `id` owns an [`Overlay`] row whose [`OverlayFlags::OPEN`] flag is set.
#[inline]
pub fn is_open_overlay(store: &nativeview_store::NodeStore, id: nativeview_store::NodeId) -> bool {
    store
        .try_row::<Overlay>(id)
        .is_some_and(|ov| ov.options().contains(OverlayFlags::OPEN))
}

/// Returns `true` when `id` is excluded from layout, paint, hit-testing, and focus
/// (`Layout::display == Display::None` or a closed [`Overlay`] whose `OverlayFlags::OPEN` bit is unset).
#[inline]
pub fn is_node_display_none(store: &nativeview_store::NodeStore, id: nativeview_store::NodeId) -> bool {
    is_display_none_with(
        store,
        id,
        store.try_row::<Layout>(id).map_or(Display::default(), |l| l.display()),
    )
}

/// [`is_node_display_none`] for a caller-resolved `display` value (e.g. after live `StateRules`
/// patches), keeping closed-overlay exclusion single-sourced.
#[inline]
pub fn is_display_none_with(
    store: &nativeview_store::NodeStore,
    id: nativeview_store::NodeId,
    display: Display,
) -> bool {
    display == Display::None || is_closed_overlay(store, id)
}

/// `display: contents`: `id` generates no box; its children are laid out, painted, and hit-tested
/// as children of its parent box. A `display: none` node (including a closed [`Overlay`]) is never
/// contents: it removes its whole subtree instead.
#[inline]
pub fn is_display_contents(store: &nativeview_store::NodeStore, id: nativeview_store::NodeId) -> bool {
    store
        .try_row::<Layout>(id)
        .is_some_and(|l| l.display() == Display::Contents)
        && !is_closed_overlay(store, id)
}

/// Whether `id` generates a box: every node except non-root `display: contents` nodes (the
/// layout root always generates the viewport box). `display: none` nodes are *not* excluded here:
/// they and their subtree are skipped separately via [`is_node_display_none`].
#[inline]
pub fn generates_box(store: &nativeview_store::NodeStore, id: nativeview_store::NodeId) -> bool {
    id == nativeview_store::NodeId::ROOT || !is_display_contents(store, id)
}

/// `id`'s [`Visual`] row when `id` paints a box: a box-less node has no background, border,
/// opacity, stacking, shadows, transform, or clip; inherited text styling is unaffected.
#[inline]
pub fn box_visual(store: &nativeview_store::NodeStore, id: nativeview_store::NodeId) -> Option<VisualRef<'_>> {
    store
        .try_row::<Visual>(id)
        .filter(|_| generates_box(store, id))
}

/// Whether `id`'s box clips its descendants (`overflow` hidden / scroll / auto on either axis).
#[inline]
pub fn node_clips_overflow(store: &nativeview_store::NodeStore, id: nativeview_store::NodeId) -> bool {
    box_visual(store, id).is_some_and(|v| visual_clips_overflow(&v))
}

/// Whether a box with this [`Visual`] row clips its descendants; for callers that already know
/// the node generates a box.
#[inline]
pub fn visual_clips_overflow(v: &VisualRef<'_>) -> bool {
    v.overflow_x().clips() || v.overflow_y().clips()
}

/// Returns `true` when `id` or any ancestor is excluded from layout, paint, hit-testing, and focus
/// (`Layout::display == Display::None` or a closed [`Overlay`]).
#[inline]
pub fn is_subtree_display_none(store: &nativeview_store::NodeStore, id: nativeview_store::NodeId) -> bool {
    let mut cur = id;
    for _ in 0..nativeview_store::MAX_TREE_DEPTH {
        if is_node_display_none(store, cur) {
            return true;
        }
        let Some(parent) = store.parent(cur) else {
            break;
        };
        if parent == cur {
            break;
        }
        cur = parent;
    }
    false
}

/// Per-subtree color-scheme hint for native OS controls and scrollbars (CSS `color-scheme`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, nativeview_store::WordEnum)]
pub enum ColorSchemeHint {
    /// Inherit color scheme from ancestor or host OS.
    #[default]
    Auto = 0,
    /// Light appearance (`color-scheme: light`).
    Light = 1,
    /// Dark appearance (`color-scheme: dark`).
    Dark = 2,
}

impl From<nativeview_abi::ColorScheme> for ColorSchemeHint {
    #[inline(always)]
    fn from(scheme: nativeview_abi::ColorScheme) -> Self {
        match scheme {
            nativeview_abi::ColorScheme::Light => Self::Light,
            nativeview_abi::ColorScheme::Dark => Self::Dark,
        }
    }
}

impl From<Option<nativeview_abi::ColorScheme>> for ColorSchemeHint {
    #[inline(always)]
    fn from(scheme: Option<nativeview_abi::ColorScheme>) -> Self {
        scheme.map_or(Self::Auto, Self::from)
    }
}

/// Built-in looping keyframe animation preset (`animate-*`); keyframes are evaluated by
/// `nativeview-motion`.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AnimationPreset {
    /// Explicitly disables keyframe animation (`animate-none`), overriding presets merged from
    /// earlier style layers.
    None = 0,
    /// Full `360deg` rotation per second, linear, infinite (`animate-spin`).
    Spin = 1,
    /// Opacity `1 -> 0.5 -> 1` over 2 s with `cubic-bezier(0.4, 0, 0.6, 1)`, infinite
    /// (`animate-pulse`).
    Pulse = 2,
    /// Vertical `translateY(-25%) <-> 0` bounce over 1 s, infinite (`animate-bounce`).
    Bounce = 3,
    /// Scale `1 -> 2` while fading opacity `1 -> 0` over 1 s with `cubic-bezier(0, 0, 0.2, 1)`,
    /// infinite (`animate-ping`).
    Ping = 4,
}

impl AnimationPreset {
    /// All [`AnimationPreset`] variants in discriminant order.
    pub const ALL: &'static [Self] = &[Self::None, Self::Spin, Self::Pulse, Self::Bounce, Self::Ping];
}

/// Default cross-platform core realization priority order (`TextContent`).
/// Container modifiers (`Scroll`, `Blur`, `Accessibility`, etc.) have `realization_priority = 0`
/// and never override a node's realizing leaf. Higher-priority module tables (static or dynamic
/// `cdylib` slots `96..127`) are merged automatically from `TableDesc::realization_priority` when
/// their columns install onto a [`nativeview_store::NodeStore`].
///
/// Also registers every core table first: replicas are built with this order, and a wire
/// declaration for a core table must resolve to the static slot typed lookups use — not to a
/// dynamic slot because this process happened not to touch that table yet.
pub fn core_realization_order() -> RealizationOrder {
    register_core_tables();
    RealizationOrder::new().with::<TextContent>()
}
