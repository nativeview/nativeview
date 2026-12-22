//! Framework-agnostic typed style builder ([`TypedStyle`], aliased [`Style`]), `Arc`-shared
//! interaction/responsive/container rules, and O(1) [`StyleOverrideMask`] application directly
//! onto `NodeStore` word tables with zero CSS string parsing.
//!
//! `nativeview-style` writes layout, visual, typography, grid, scroll, transform, interaction,
//! and responsive rules directly into typed `NodeStore` rows (`Layout`, `Visual`, `Typography`,
//! `GridLayout`, `GridItem`, `Scroll`, `Transform`, `Interaction`, `Responsive`). Most
//! applications use [`TypedStyle`] via the [`nativeview`](https://crates.io/crates/nativeview)
//! umbrella crate (`nativeview::prelude::TypedStyle`).
//!
//! ![nativeview-style TypedStyle and StyleCascade](https://nativeview.org/assets/docs/core-style.svg)
//!
//! ## Quick Start
//!
//! Build a composable [`TypedStyle`] with layout, visual styling, hover/focus state rules, and
//! responsive breakpoints, then apply it directly to a `NodeStore` transaction:
//!
//! ```rust
//! use nativeview_abi::{ColorRgba, FlexAlign};
//! use nativeview_store::{ChangeSet, NodeId, NodeStore};
//! use nativeview_style::TypedStyle;
//! use nativeview_tables::tables::{register_core_tables, Layout, Visual};
//! use nativeview_tables::StylePatchExt;
//!
//! # register_core_tables();
//! let card_style = TypedStyle::col()
//!     .padding(16.0)
//!     .gap(8.0)
//!     .radius(12.0)
//!     .align_items(FlexAlign::FlexStart)
//!     .bg(ColorRgba::rgb(0x1E, 0x29, 0x3B))
//!     .on_hover_with(|p| p.bg(ColorRgba::rgb(0x33, 0x41, 0x55)));
//!
//! let mut store = NodeStore::new();
//! let mut changes = ChangeSet::default();
//! let node = {
//!     let mut tx = store.tx();
//!     let nid = tx.create();
//!     tx.set_children(NodeId::ROOT, &[nid]);
//!     card_style.apply_to_tx(&mut tx, nid);
//!     tx.commit_into(&mut changes);
//!     nid
//! };
//!
//! assert_eq!(store.row::<Layout>(node).row_gap().value(), 8.0);
//! assert_eq!(store.row::<Visual>(node).border_radius(), 12.0);
//! ```
//!
//! ## Feature Flags
//!
//! | Feature | Default | Description |
//! | :--- | :---: | :--- |
//! | `macros` | **Yes** | Re-exports compile-time style macros (`tw!`, `recipe!`, `define_tokens!`, `create_theme!`, `css_theme!`, `include_css_theme!`). |
//! | `physics` | No | Enables spring and easing transition curves backed by `nativeview-physics`. |
//!
//! ## Architecture & Key Types
//!
//! - [`TypedStyle`] (aliased [`Style`]) — fluent binary style builder with bitmask field tracking
//!   and zero-alloc `Arc::clone` sharing for state, `@media`, and `@container` rule vectors.
//! - [`PendingStylePatch`] & [`PendingRule`] — staged table patches for `:hover`/`:focus`/`:active`,
//!   viewport `@media`, `@container`, `group`, `peer`, `data-*`, `:has()`, and structural rules.
//!   queries, and ancestor `@container` queries.
//! - [`LayoutMask`], [`StyleMask`], [`LayoutExtMask`], & [`StyleOverrideMask`] — O(1) bitmasks
//!   coordinating standalone fast-lane modifiers with `.style(...)` updates and clears.
//! - [`StyleExtension`] — table-agnostic extension hook allowing capability modules (such as
//!   `nativeview-adaptive-paint`) to attach sparse style metadata without adding module deps.
//! - [`ShowOn`] & [`pack_media_query`] — conditional visibility by viewport/environment query.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

extern crate self as nativeview_style;

pub mod color;
pub mod tokens;

mod apply;
mod builders;
mod calc;
mod clear;
mod ext;
mod extra;
mod filter;
mod layout;
mod layout_ext;
mod mask;
pub mod material;
mod merge;
#[cfg(feature = "physics")]
mod transition;
mod paint;
mod payload;
mod pending_patch;
mod spec;
mod text_ext;
mod font_features;
mod transform;

pub use builders::{parse_flex_align, parse_flex_direction, parse_flex_justify};
#[cfg(feature = "macros")]
pub use nativeview_style_macros::{
    create_theme, css_theme, define_tokens, include_css_theme, recipe, tw,
};
pub use color::{
    apca_contrast, best_foreground, composite, mix_oklab, mix_srgb, relative_luminance,
    scale_alpha, wcag_contrast, with_alpha, Oklch, MAX_CHROMA,
};
pub use nativeview_store::{SemanticColorBindings, SemanticColorSlot, TokenPaletteId};
pub use payload::{ConstPackedStyle, ConstStyleBuilder, StylePayload};
pub use spec::{
    cn, with_thread_style_cache, DynamicStyleFn, IntoStyleSpec, PackedStyle, SlotRecipe,
    SlotRecipeResolved, StyleList, StyleSpec, ThemeStyleCache,
};
pub use tokens::{
    clear_runtime_platform_kind, radii_from_base, scoped_runtime_platform_kind,
    set_runtime_platform_kind, BorderStyle, ChannelOp, ColorExpr, ColorRef, CornerShapeKind,
    CssPropertyDef, CssPropertySyntax, CssThemePack, CustomVariantDef, IntoColorExpr,
    IntoTokenValue, LengthExpr, LineHeight, PlatformKind, Polarity, RuntimePlatformKindGuard,
    SafeAreaEdge, SemanticColor, SemanticRadius, SemanticShadow, SemanticTextSize, StyleEnv,
    ThemeOverride, ThemeValues, TokenId, TokenValue, DEFAULT_TEXT_SIZES,
};
pub use nativeview_tables::tables::{BlendMode, BoxBorders, MaskImage, MaskImageKind, MaskMode};
pub use nativeview_tables::rules::{
    AttrMatch, ContainerAtom, HasChildPredicate, NodeSelectors, RulePredicate, StatePredicate,
    StructuralFlags, TargetStateMatch,
};
pub use pending_patch::{PendingRule, PendingStylePatch};
pub use extra::{AnchorStyle, TypedStyleExtra};
pub(crate) use extra::ApplyHook;
pub use text_ext::TextExt;
pub use ext::{StyleExtension, STYLE_COLOR_BG, STYLE_COLOR_BORDER, STYLE_COLOR_TEXT};
#[cfg(feature = "physics")]
pub use transition::{
    register_motion_patch_hook, register_motion_style_hook, AnimationPreset, MotionApplierFn,
    MotionClearerFn, MotionPatchLowerFn, MotionStyleSpec, TransitionTarget,
    DEFAULT_TRANSITION_DURATION_MS, MAX_STYLE_TRANSITIONS,
};
pub use mask::{
    LayoutExtMask, LayoutMask, StyleMask, E_ASPECT_RATIO, E_COL_GAP, E_CONTAINER_TYPE, E_DIRECTION,
    E_DISPLAY, E_FLEX_BASIS, E_GRID_COLS, E_GRID_COL_ITEM, E_GRID_ITEM_ANY, E_GRID_LAYOUT_ANY,
    E_GRID_ROWS, E_GRID_ROW_ITEM, E_INSET_BOTTOM, E_INSET_LEFT, E_INSET_RIGHT, E_INSET_TOP,
    E_LAYOUT_TABLE_BITS, E_MAR_INLINE_ANY, E_MAR_INLINE_END, E_MAR_INLINE_START, E_PAD_INLINE_ANY,
    E_PAD_INLINE_END, E_PAD_INLINE_START, E_PAD_PHYS_X, E_POSITION, E_ROW_GAP, L_ALIGN_ITEMS,
    L_ALIGN_SELF,
    L_FLEX_DIR, L_FLEX_GROW, L_FLEX_SHRINK, L_GAP, L_HEIGHT, L_JUSTIFY, L_MAR_ALL, L_MAR_BOTTOM,
    L_MAR_LEFT, L_MAR_RIGHT, L_MAR_TOP, L_MAR_X, L_MAR_Y, L_MAX_HEIGHT, L_MAX_WIDTH, L_MIN_HEIGHT,
    L_MIN_WIDTH, L_PAD_ALL, L_PAD_BOTTOM, L_PAD_LEFT, L_PAD_RIGHT, L_PAD_TOP, L_PAD_X, L_PAD_Y,
    L_WIDTH, S_BG, S_BORDER_COLOR, S_BORDER_RADIUS, S_BORDER_STYLE, S_BORDER_WIDTH, S_COLOR_SCHEME,
    S_CORNERS_LOGICAL, S_CORNER_CURVE, S_CORNER_SHAPE, S_FONT_SIZE, S_OPACITY, S_OUTLINE_COLOR,
    S_OUTLINE_OFFSET, S_OUTLINE_STYLE, S_OUTLINE_WIDTH, S_TEXT_COLOR, S_TYPO_BITS, S_VISUAL_BITS,
    S_Z_INDEX,
};
pub use mask::overrides::{
    color_channels_from_style_mask, style_mask_from_color_channels, StyleOverrideMask,
    OVERRIDE_ANCHOR, OVERRIDE_ANCHOR_DECL, OVERRIDE_ANCHOR_POS, OVERRIDE_BACKGROUND_FILL,
    OVERRIDE_BORDER_SHAPE, OVERRIDE_BOX_BORDERS, OVERRIDE_BOX_SHADOWS, OVERRIDE_CAPTURE_MODE,
    OVERRIDE_CLIP_PATH,
    OVERRIDE_CURSOR, OVERRIDE_FADING_EDGE_LENGTH, OVERRIDE_FLEX_WRAP,
    OVERRIDE_SCROLL_AXES, OVERRIDE_SCROLL_PADDING, OVERRIDE_SCROLL_SNAP_ALIGN,
    OVERRIDE_SCROLL_SNAP_AXIS, OVERRIDE_SCROLL_SNAP_STOP, OVERRIDE_SCROLL_SNAP_STRICTNESS,
    OVERRIDE_FONT_FAMILY, OVERRIDE_FONT_STYLE, OVERRIDE_FONT_VARIATIONS, OVERRIDE_FONT_WEIGHT,
    OVERRIDE_HIT_OUTSET, OVERRIDE_INTERACTION_EXTRA_BITS, OVERRIDE_IS_GROUP, OVERRIDE_IS_PEER,
    OVERRIDE_LAYOUT_EXTRA_BITS, OVERRIDE_LETTER_SPACING, OVERRIDE_LINE_HEIGHT,
    OVERRIDE_OVERFLOW_ANCHOR, OVERRIDE_OVERFLOW_BOTH, OVERRIDE_OVERFLOW_WRAP, OVERRIDE_OVERFLOW_X,
    OVERRIDE_OVERFLOW_Y, OVERRIDE_OVERSCROLL_X, OVERRIDE_OVERSCROLL_Y, OVERRIDE_POINTER_EVENTS,
    OVERRIDE_DATA_ATTRS, OVERRIDE_GROUP_NAME, OVERRIDE_PEER_NAME, OVERRIDE_RESPONSIVE_EXTRA_BITS,
    OVERRIDE_SCROLL_EXTRA_BITS, OVERRIDE_SELECTOR_META,
    OVERRIDE_SHOW_ON, OVERRIDE_STYLE_RULES, OVERRIDE_TEXT_ALIGN, OVERRIDE_TEXT_DECORATION,
    OVERRIDE_TEXT_TRANSFORM, OVERRIDE_TOUCH_ACTION, OVERRIDE_TRANSFORM, OVERRIDE_TYPO_EXTRA_BITS,
    OVERRIDE_USER_SELECT, OVERRIDE_VISUAL_EXTRA_BITS, OVERRIDE_WHITE_SPACE,
};
pub use nativeview_engine::shape::{BoxShapeExt, Callout, Cutout, EdgeNotch};
pub use nativeview_tables::shape::{
    BoxShape, Corner, CornerKind, CornerSpec, DimCoord, PolyVertex, ShapeCmd, pct, px,
};
pub use nativeview_tables::tables::Side;
pub use material::{sanitize_blur_intensity, BlurMaterial};
pub use nativeview_tables::filter::{ColorMatrix, Filter, FilterList};

use std::sync::Arc;

use nativeview_abi::{ColorRgba, Dimension};
use nativeview_store::Length;
use nativeview_tables::interaction::CursorKind;
use nativeview_tables::layout_ext::LayoutExt;
use nativeview_tables::media::MediaQuery;
use nativeview_tables::tables::{
    BoxShadow, FlexWrap, FontStyle, Isolation, Overflow, OverflowWrap, PointerEvents, TextAlign,
    TextDecoration, TextTransform, TouchAction, UserSelect, HitOutset, Visibility, WhiteSpace,
};
use nativeview_tables::transform::Transform2D;
use nativeview_engine::{LayoutSnapshot, VisualSnapshot};

/// Concise alias for [`TypedStyle`].
pub type Style = TypedStyle;

/// Standalone wrapper carrying a [`MediaQuery`] for conditional visibility (`show_on`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ShowOn(
    /// Media query under which the target node remains visible.
    pub MediaQuery,
);

impl From<MediaQuery> for ShowOn {
    #[inline]
    fn from(query: MediaQuery) -> Self {
        Self(query)
    }
}

/// Direct binary layout + visual + typography + interaction + responsive style payload.
///
/// Writes directly into `NodeStore` word tables (`Layout`, `Visual`, `Typography`, `Transform`,
/// `Interaction`, `Responsive`, `GridLayout`, `GridItem`, `Scroll`) without formatting or parsing
/// any CSS strings.
#[derive(Debug, Clone)]
pub struct TypedStyle {
    pub(crate) layout: LayoutSnapshot,
    pub(crate) style: VisualSnapshot,
    pub(crate) layout_mask: LayoutMask,
    pub(crate) style_mask: StyleMask,
    pub(crate) layout_ext_mask: LayoutExtMask,
    pub(crate) overflow_axes: u8,
    pub(crate) overflow: Option<(Overflow, Overflow)>,
    /// Flex container wrapping mode (`nowrap`, `wrap`, `wrap-reverse`).
    pub flex_wrap: Option<FlexWrap>,
    /// Line height as points or percentage ratio.
    pub line_height: Option<Length>,
    /// CSS `letter-spacing` in logical pixels (px).
    pub letter_spacing: Option<f32>,
    /// Numeric font weight (`1..=1000`).
    pub font_weight: Option<u16>,
    /// Font style (`Normal`, `Italic`, `Oblique`).
    pub font_style: Option<FontStyle>,
    /// Horizontal text alignment.
    pub text_align: Option<TextAlign>,
    /// Whitespace collapsing and wrapping behavior.
    pub white_space: Option<WhiteSpace>,
    /// Line-breaking overflow wrap policy.
    pub overflow_wrap: Option<OverflowWrap>,
    /// Text decoration line (underline, line-through, etc.).
    pub text_decoration: Option<TextDecoration>,
    /// Text case transformation (`None`, `Uppercase`, `Lowercase`, `Capitalize`).
    pub text_transform: Option<TextTransform>,
    /// Text selection policy (`Auto`, `None`, `Text`, `All`).
    pub user_select: Option<UserSelect>,
    /// Pointer cursor shape when hovering this node.
    pub cursor: Option<CursorKind>,
    /// Pointer hit-testing participation (`Auto` or `None`).
    pub pointer_events: Option<PointerEvents>,
    /// Inherited CSS `visibility` (`Visible`, `Hidden`, `Inherit`).
    pub visibility: Option<Visibility>,
    pub(crate) semantic_colors: SemanticColorBindings,
    pub(crate) extension: ext::StyleExtensions,
    /// Shared cold-path style properties (`None` for 0-alloc common styles; `Arc` for 0-alloc clones).
    pub extra: Option<Arc<TypedStyleExtra>>,
}

impl PartialEq for TypedStyle {
    fn eq(&self, other: &Self) -> bool {
        self.layout == other.layout
            && self.style == other.style
            && self.layout_mask == other.layout_mask
            && self.style_mask == other.style_mask
            && self.layout_ext_mask == other.layout_ext_mask
            && self.overflow_axes == other.overflow_axes
            && self.overflow == other.overflow
            && self.flex_wrap == other.flex_wrap
            && self.line_height == other.line_height
            && self.letter_spacing == other.letter_spacing
            && self.font_weight == other.font_weight
            && self.font_style == other.font_style
            && self.text_align == other.text_align
            && self.white_space == other.white_space
            && self.overflow_wrap == other.overflow_wrap
            && self.text_decoration == other.text_decoration
            && self.text_transform == other.text_transform
            && self.user_select == other.user_select
            && self.cursor == other.cursor
            && self.pointer_events == other.pointer_events
            && self.visibility == other.visibility
            && self.semantic_colors == other.semantic_colors
            && self.extension == other.extension
            && match (&self.extra, &other.extra) {
                (None, None) => true,
                (Some(a), Some(b)) => a == b,
                (Some(e), None) | (None, Some(e)) => e.is_empty(),
            }
    }
}

impl Default for TypedStyle {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

impl TypedStyle {
    /// Creates an empty [`TypedStyle`] with all field masks cleared and zero heap allocations.
    #[inline]
    pub fn new() -> Self {
        Self {
            layout: LayoutSnapshot::default(),
            style: VisualSnapshot {
                text_color: ColorRgba::TRANSPARENT,
                font_size: 0.0,
                ..VisualSnapshot::default()
            },
            layout_mask: LayoutMask::EMPTY,
            style_mask: StyleMask::EMPTY,
            layout_ext_mask: LayoutExtMask::EMPTY,
            overflow_axes: 0,
            overflow: None,
            flex_wrap: None,
            line_height: None,
            letter_spacing: None,
            font_weight: None,
            font_style: None,
            text_align: None,
            white_space: None,
            overflow_wrap: None,
            text_decoration: None,
            text_transform: None,
            user_select: None,
            cursor: None,
            pointer_events: None,
            visibility: None,
            semantic_colors: SemanticColorBindings::EMPTY,
            extension: ext::StyleExtensions::Empty,
            extra: None,
        }
    }

    /// Shorthand for [`Self::new()`] with `flex-direction: row`.
    #[inline]
    pub fn row() -> Self {
        Self::new().flex_row()
    }

    /// Shorthand for [`Self::new()`] with `flex-direction: column`.
    #[inline]
    pub fn col() -> Self {
        Self::new().flex_col()
    }

    /// Read-only view of the typed layout properties (mutate via builder methods so field masks
    /// stay in sync).
    #[inline]
    pub const fn layout(&self) -> &LayoutSnapshot {
        &self.layout
    }

    /// Read-only view of the typed visual style properties (mutate via builder methods so field
    /// masks stay in sync).
    #[inline]
    pub const fn style(&self) -> &VisualSnapshot {
        &self.style
    }

    /// Read-only view of the active layout field bitmask.
    #[inline]
    pub const fn layout_mask(&self) -> LayoutMask {
        self.layout_mask
    }

    /// Read-only view of the active visual/typography field bitmask.
    #[inline]
    pub const fn style_mask(&self) -> StyleMask {
        self.style_mask
    }

    /// Read-only view of the store-native semantic color bindings (`bg`, `text_color`,
    /// `border_color`, `outline_color`).
    #[inline]
    pub const fn semantic_colors(&self) -> SemanticColorBindings {
        self.semantic_colors
    }

    /// Read-only view of the active extended-layout field bitmask.
    #[inline]
    pub const fn layout_ext_mask(&self) -> LayoutExtMask {
        self.layout_ext_mask
    }

    /// Read-only view of the `(overflow_x, overflow_y)` pair when either axis was set.
    #[inline]
    pub const fn overflow_value(&self) -> Option<(Overflow, Overflow)> {
        self.overflow
    }

    /// Read-only view of the boxed cold-path style properties, if allocated.
    #[inline]
    pub fn extra(&self) -> Option<&TypedStyleExtra> {
        self.extra.as_deref()
    }

    #[inline(never)]
    pub(crate) fn extra_mut(&mut self) -> &mut TypedStyleExtra {
        Arc::make_mut(self.extra.get_or_insert_with(|| Arc::new(TypedStyleExtra::default())))
    }

    /// Read-only view of extended layout properties (mutate via builder methods so field masks
    /// stay in sync).
    #[inline]
    pub fn layout_ext(&self) -> Option<&LayoutExt> {
        self.extra.as_deref().and_then(|e| e.layout_ext.as_deref())
    }

    /// Read-only slice of attached unified conditional style rules (empty when unset).
    #[inline]
    pub fn style_rules(&self) -> &[PendingRule] {
        self.extra
            .as_deref()
            .and_then(|e| e.style_rules.as_deref())
            .map_or(&[], Vec::as_slice)
    }

    /// Borrows the underlying `Arc` holding unified conditional style rules when allocated.
    #[inline]
    pub fn style_rules_arc(&self) -> Option<&Arc<Vec<PendingRule>>> {
        self.extra.as_deref().and_then(|e| e.style_rules.as_ref())
    }

    /// Read-only view of sparse [`nativeview_tables::rules::NodeSelectors`] metadata when set.
    #[inline]
    pub fn selector_meta(&self) -> Option<&nativeview_tables::rules::NodeSelectors> {
        self.extra
            .as_deref()
            .and_then(|e| e.selector_meta.as_deref())
    }

    /// Read-only view of `font_family` when set.
    #[inline]
    pub fn font_family_value(&self) -> Option<&str> {
        self.extra.as_deref().and_then(|e| e.font_family.as_deref())
    }

    /// Read-only view of `box_shadows` when set.
    #[inline]
    pub fn box_shadows_value(&self) -> Option<&[BoxShadow]> {
        self.extra.as_deref().and_then(|e| e.box_shadows.as_deref())
    }

    /// Read-only view of `filter` when set.
    #[inline]
    pub fn filter_value(&self) -> Option<&FilterList> {
        self.extra.as_deref().and_then(|e| e.filter.as_deref())
    }

    /// Read-only view of `backdrop_filter` when set.
    #[inline]
    pub fn backdrop_filter_value(&self) -> Option<&FilterList> {
        self.extra
            .as_deref()
            .and_then(|e| e.backdrop_filter.as_deref())
    }

    /// Read-only view of `transform` when set.
    #[inline]
    pub fn transform_value(&self) -> Option<Transform2D> {
        self.extra.as_deref().and_then(|e| e.transform)
    }

    /// Read-only view of `border_shape` when set.
    #[inline]
    pub fn border_shape_value(&self) -> Option<&BoxShape> {
        self.extra.as_deref().and_then(|e| e.border_shape.as_ref())
    }

    /// Read-only view of `box_borders` when set.
    #[inline]
    pub fn box_borders_value(&self) -> Option<BoxBorders> {
        self.extra.as_deref().and_then(|e| e.box_borders)
    }

    /// Read-only view of `clip_path` when set.
    #[inline]
    pub fn clip_path_value(&self) -> Option<&BoxShape> {
        self.extra.as_deref().and_then(|e| e.clip_path.as_ref())
    }

    /// Read-only view of `container_name` when set.
    #[inline]
    pub fn container_name_value(&self) -> Option<&str> {
        self.extra
            .as_deref()
            .and_then(|e| e.container_name.as_deref())
    }

    /// Read-only view of `text_ext` when set.
    #[inline]
    pub fn text_ext_value(&self) -> Option<&TextExt> {
        self.extra.as_deref().and_then(|e| e.text_ext.as_deref())
    }

    /// Read-only view of `anchor` when set.
    #[inline]
    pub fn anchor_value(&self) -> Option<&AnchorStyle> {
        self.extra.as_deref().and_then(|e| e.anchor.as_deref())
    }

    /// Read-only view of `is_group` when set.
    #[inline]
    pub fn is_group_value(&self) -> Option<bool> {
        self.extra.as_deref().and_then(|e| e.is_group)
    }

    /// Read-only view of `hit_outset` when set.
    #[inline]
    pub fn hit_outset_value(&self) -> Option<HitOutset> {
        self.extra.as_deref().and_then(|e| e.hit_outset)
    }

    /// Read-only view of `touch_action` when set.
    #[inline]
    pub fn touch_action_value(&self) -> Option<TouchAction> {
        self.extra.as_deref().and_then(|e| e.touch_action)
    }

    /// Read-only view of `isolation` when set.
    #[inline]
    pub fn isolation_value(&self) -> Option<Isolation> {
        self.extra.as_deref().and_then(|e| e.isolation)
    }

    /// Read-only view of `mix_blend_mode` when set.
    #[inline]
    pub fn mix_blend_mode_value(&self) -> Option<nativeview_tables::tables::BlendMode> {
        self.extra.as_deref().and_then(|e| e.mix_blend_mode)
    }

    /// Read-only view of `mask_image` when set (`Some(None)` = explicit `mask-none`).
    #[inline]
    pub fn mask_image_value(&self) -> Option<Option<&nativeview_tables::tables::MaskImage>> {
        self.extra
            .as_deref()
            .and_then(|e| e.mask_image.as_ref().map(|o| o.as_ref()))
    }

    #[inline]
    pub(crate) fn sanitize(v: f32) -> f32 {
        let max = nativeview_abi::num::MAX_STYLE_SCALAR;
        if v.is_finite() { v.clamp(-max, max) } else { 0.0 }
    }

    #[inline]
    pub(crate) fn sanitize_dim(dim: Dimension) -> Dimension {
        match dim {
            Dimension::Auto => Dimension::Auto,
            Dimension::Points(v) => Dimension::Points(Self::sanitize(v)),
            Dimension::Percent(v) => Dimension::Percent(Self::sanitize(v)),
            Dimension::Cqw(v) => Dimension::Cqw(Self::sanitize(v)),
            Dimension::Cqh(v) => Dimension::Cqh(Self::sanitize(v)),
            Dimension::Cqi(v) => Dimension::Cqi(Self::sanitize(v)),
            Dimension::Cqb(v) => Dimension::Cqb(Self::sanitize(v)),
            Dimension::Vw(v) => Dimension::Vw(Self::sanitize(v)),
            Dimension::Vh(v) => Dimension::Vh(Self::sanitize(v)),
            Dimension::Dvh(v) => Dimension::Dvh(Self::sanitize(v)),
            Dimension::Svh(v) => Dimension::Svh(Self::sanitize(v)),
            Dimension::Lvh(v) => Dimension::Lvh(Self::sanitize(v)),
            Dimension::Vmin(v) => Dimension::Vmin(Self::sanitize(v)),
            Dimension::Vmax(v) => Dimension::Vmax(Self::sanitize(v)),
            Dimension::MinContent => Dimension::MinContent,
            Dimension::MaxContent => Dimension::MaxContent,
            Dimension::FitContent(v) => Dimension::FitContent(Self::sanitize(v).max(0.0)),
            Dimension::Calc(slot) => Dimension::Calc(slot),
        }
    }

    #[inline(never)]
    pub(crate) fn ext_mut(&mut self) -> &mut LayoutExt {
        let extra = self.extra_mut();
        extra.layout_ext_hook = ApplyHook(Some(apply::apply_layout_ext_hook));
        Arc::make_mut(
            extra
                .layout_ext
                .get_or_insert_with(|| Arc::new(LayoutExt::default())),
        )
    }

    #[inline]
    pub(crate) fn enable_rules_hook(&mut self) {
        self.extra_mut().rules_hook = ApplyHook(Some(apply::apply_staged_rules));
    }
}

/// Packs a [`MediaQuery`] into `(show_on_widths, show_on_env)` `u32` words for `Responsive`.
#[inline]
pub const fn pack_media_query(q: MediaQuery) -> (u32, u32) {
    nativeview_tables::tables::Responsive::pack_media_query(q)
}

/// Internal re-exports used by `nativeview-style-macros` expansions so downstream crates only need
/// to depend on `nativeview-style`.
#[doc(hidden)]
pub mod __macro_support {
    pub use std::borrow::Cow;
    pub use std::collections::BTreeMap;
    pub use std::sync::Arc;

    pub use nativeview_abi::{
        ColorRgba, Dimension, EdgeInsets, FlexAlign, FlexDirection, FlexJustify,
    };
    pub use nativeview_store::{GridLine, Length, Rgba, SemanticColorSlot};
    pub use nativeview_tables::tables::{AlignItems, Direction, JustifyContent, Position};
    pub use crate::payload::{ConstPackedStyle, ConstStyleBuilder};
    pub use nativeview_tables::filter::FilterList;
    pub use nativeview_tables::font_settings::{FontNumeric, FontTag};
    pub use nativeview_tables::container::{AnchoredFallbackQuery, ContainerQuery};
    pub use nativeview_tables::interaction::{CursorKind, InteractionState};
    pub use nativeview_tables::layout_ext::{
        GridSingleTrack, GridTrack, GridTrackPlacement, GridTrackUnit, LayoutDirection,
        PositionMode, RepeatCount,
    };
    pub use nativeview_tables::media::{MediaContrast, MediaOrientation, MediaPointer, MediaQuery};
    pub use nativeview_tables::rules::{
        AttrMatch, ContainerAtom, HasChildPredicate, NodeSelectors, RulePredicate, StatePredicate,
        StructuralFlags, TargetStateMatch,
    };
    pub use nativeview_engine::shape::{BoxShapeExt, Callout, Cutout, EdgeNotch};
    pub use nativeview_tables::shape::{
        BoxShape, Corner, CornerKind, CornerSpec, DimCoord, PolyVertex, ShapeCmd, pct, px,
    };
    pub use nativeview_tables::paint::{BackgroundFill, ConicGradient, GradientStop};
    pub use nativeview_tables::tables::{
        calc_field, AlignSelf, BlendMode, BorderStyle, BoxBorders, BoxShadow, CalcExpr, CalcOp,
        CalcTable, ContainerType, CornerCurve, CornerShapeKind, Display, FlexWrap, FontStyle,
        GridAutoFlow, Isolation, ListStylePosition, ListStyleType, MaskImage, MaskImageKind,
        MaskMode, Overflow, OverflowWrap, OverscrollBehavior,
        PointerEvents, ScrollSnapAlign, ScrollSnapAxis, ScrollSnapStop, ScrollSnapStrictness, Side,
        TextAlign, TextDecoration, TextDecorationStyle, TextOverflow, TextTransform, TouchAction,
        UserSelect, VerticalAlign, Visibility, WhiteSpace,
    };
    pub use nativeview_tables::tables::{
        BackfaceVisibility, TransformStyle,
    };
    pub use nativeview_tables::transform::{Mat4, Transform2D, Transform3D};
    pub use nativeview_tables::StylePatchExt;

    pub use crate::tokens::IntoTokenValue;
}
