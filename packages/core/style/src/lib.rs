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
//! - [`PendingStylePatch`], [`PendingStateRule`], [`PendingResponsiveRule`], &
//!   [`PendingContainerRule`] — staged table patches for `:hover`/`:focus`/`:active`, viewport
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
mod clear;
mod ext;
mod layout;
mod layout_ext;
mod mask;
mod merge;
#[cfg(feature = "physics")]
mod transition;
mod override_mask;
mod paint;
mod pending_patch;
mod spec;
mod state_builders;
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
pub use spec::{
    cn, with_thread_style_cache, DynamicStyleFn, IntoStyleSpec, PackedStyle, SlotRecipe,
    SlotRecipeResolved, StyleList, StyleSpec, ThemeStyleCache,
};
pub use tokens::{
    clear_runtime_platform_kind, radii_from_base, scoped_runtime_platform_kind,
    set_runtime_platform_kind, ColorExpr, ColorRef, CssThemePack, IntoColorExpr, IntoTokenValue,
    LengthExpr, PlatformKind, RuntimePlatformKindGuard, SafeAreaEdge, SemanticColor,
    SemanticRadius, SemanticShadow, SemanticTextSize, StyleEnv, ThemeOverride, ThemeValues,
    TokenId, TokenValue, DEFAULT_TEXT_SIZES,
};
pub use pending_patch::{
    PendingContainerRule, PendingResponsiveRule, PendingStateRule, PendingStylePatch,
};
pub use ext::{StyleExtension, STYLE_COLOR_BG, STYLE_COLOR_BORDER, STYLE_COLOR_TEXT};
#[cfg(feature = "physics")]
pub use transition::{
    register_motion_style_hook, AnimationPreset, MotionApplierFn, MotionClearerFn,
    MotionStyleSpec, TransitionTarget, DEFAULT_TRANSITION_DURATION_MS, MAX_STYLE_TRANSITIONS,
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
    L_WIDTH, S_BG, S_BORDER_COLOR, S_BORDER_RADIUS, S_BORDER_WIDTH, S_COLOR_SCHEME, S_CORNER_CURVE, S_FONT_SIZE,
    S_OPACITY, S_OUTLINE_COLOR, S_OUTLINE_OFFSET, S_OUTLINE_WIDTH, S_TEXT_COLOR, S_TYPO_BITS,
    S_VISUAL_BITS, S_Z_INDEX,
};
pub use override_mask::{
    color_channels_from_style_mask, style_mask_from_color_channels, StyleOverrideMask,
    OVERRIDE_ANCHOR, OVERRIDE_ANCHOR_DECL, OVERRIDE_ANCHOR_POS, OVERRIDE_BACKGROUND_FILL,
    OVERRIDE_BORDER_SHAPE, OVERRIDE_BOX_SHADOWS, OVERRIDE_CAPTURE_MODE, OVERRIDE_CLIP_PATH,
    OVERRIDE_CONTAINER_RULES, OVERRIDE_CURSOR, OVERRIDE_FADING_EDGE_LENGTH, OVERRIDE_FLEX_WRAP,
    OVERRIDE_FONT_FAMILY, OVERRIDE_FONT_STYLE, OVERRIDE_FONT_VARIATIONS, OVERRIDE_FONT_WEIGHT,
    OVERRIDE_INTERACTION_EXTRA_BITS, OVERRIDE_IS_GROUP, OVERRIDE_LAYOUT_EXTRA_BITS,
    OVERRIDE_LETTER_SPACING, OVERRIDE_LINE_HEIGHT, OVERRIDE_OVERFLOW_ANCHOR, OVERRIDE_OVERFLOW_BOTH,
    OVERRIDE_OVERFLOW_WRAP, OVERRIDE_OVERFLOW_X, OVERRIDE_OVERFLOW_Y, OVERRIDE_OVERSCROLL_X,
    OVERRIDE_OVERSCROLL_Y, OVERRIDE_POINTER_EVENTS, OVERRIDE_RESPONSIVE,
    OVERRIDE_RESPONSIVE_EXTRA_BITS, OVERRIDE_SCROLL_EXTRA_BITS, OVERRIDE_SHOW_ON,
    OVERRIDE_STATE_RULES, OVERRIDE_TEXT_ALIGN, OVERRIDE_TEXT_DECORATION, OVERRIDE_TEXT_TRANSFORM,
    OVERRIDE_TOUCH_ACTION, OVERRIDE_TRANSFORM, OVERRIDE_TYPO_EXTRA_BITS, OVERRIDE_USER_SELECT,
    OVERRIDE_VISUAL_EXTRA_BITS, OVERRIDE_WHITE_SPACE,
};
pub use nativeview_tables::shape::{
    BoxShape, Callout, Corner, CornerKind, CornerSpec, Cutout, DimCoord, EdgeNotch, PolyVertex,
    ShapeCmd, pct, px,
};
pub use nativeview_tables::tables::Side;

use std::borrow::Cow;
use std::sync::Arc;

use nativeview_abi::{ColorRgba, Dimension};
use nativeview_store::Length;
use nativeview_tables::font_variation::FontVariations;
use nativeview_tables::interaction::CursorKind;
use nativeview_tables::layout_ext::LayoutExt;
use nativeview_tables::media::MediaQuery;
use nativeview_tables::paint::BackgroundFill;
use nativeview_tables::tables::{
    AnchorPlacement, AnchorSizeMatch, BoxShadow, FlexWrap, FontStyle, Isolation, Overflow,
    OverflowAnchor, OverflowWrap, OverscrollBehavior, PatternKind, PointerCaptureMode,
    PointerEvents, TextAlign, TextDecoration, TextTransform, TouchAction, UserSelect, Visibility,
    WhiteSpace,
};
use nativeview_tables::transform::Transform2D;
use nativeview_tables::{LayoutSnapshot, VisualSnapshot};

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

/// Repeating geometric background pattern and/or linear fade mask (`mask-image`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BackgroundPatternStyle {
    /// Pattern geometry kind (`None` for mask-only).
    pub kind: PatternKind,
    /// Pattern foreground color.
    pub color: ColorRgba,
    /// Cell spacing or repeat period in logical pixels (`> 0`).
    pub spacing: f32,
    /// Dot radius or line thickness in logical pixels (`> 0`).
    pub stroke: f32,
    /// Stripe angle in CSS degrees (`0°` = bottom->top, `45°` = diagonal).
    pub angle_deg: f32,
    /// Normalized horizontal center (`0.0..=1.0`) for concentric rings.
    pub center_x: f32,
    /// Normalized vertical center (`0.0..=1.0`) for concentric rings.
    pub center_y: f32,
    /// Linear fade mask angle in CSS degrees.
    pub mask_angle_deg: f32,
    /// Normalized transparent-end stop (`0.0..=1.0`) for `mask-image`.
    pub mask_start: f32,
    /// Normalized opaque-start stop (`0.0..=1.0`) for `mask-image` (`> mask_start` enables mask).
    pub mask_end: f32,
}

impl Default for BackgroundPatternStyle {
    #[inline]
    fn default() -> Self {
        Self {
            kind: PatternKind::None,
            color: ColorRgba::TRANSPARENT,
            spacing: 0.0,
            stroke: 0.0,
            angle_deg: 0.0,
            center_x: 0.5,
            center_y: 0.5,
            mask_angle_deg: 180.0,
            mask_start: 0.0,
            mask_end: 0.0,
        }
    }
}

/// Boxed optional element-anchoring style properties (`anchor-name`, `anchor-scope`,
/// `position-anchor`, `anchor-fill` size matching, placement, and flip/shift flags).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct AnchorStyle {
    /// Local or global `anchor-name` declared by this node.
    pub anchor_name: Option<Cow<'static, str>>,
    /// Target `position-anchor` name for an in-tree positioned element.
    pub anchor_target: Option<Cow<'static, str>>,
    /// Subtree anchor scoping (`anchor-scope: all`).
    pub anchor_scope_all: Option<bool>,
    /// Anchor dimension matching (`None`, `Width`, `Height`, or `Both` for `anchor-fill`).
    pub anchor_size_match: Option<AnchorSizeMatch>,
    /// Placement area relative to the target anchor (`Inset` or adjacent side/alignment).
    pub anchor_placement: Option<AnchorPlacement>,
    /// Main-axis gap in logical points for adjacent anchor placements.
    pub anchor_offset_px: Option<f32>,
    /// Enable collision flipping and `@container anchored(fallback: ...)` reporting.
    pub anchor_flip: Option<bool>,
    /// Enable viewport clamping shift.
    pub anchor_shift: Option<bool>,
}

/// Internal function-pointer hook ignored by `PartialEq` so lazy apply paths stay invisible
/// to style equality while letting LTO dead-strip unused subsystems (`LayoutExt`/Grid, staged rules).
#[derive(Clone, Copy)]
pub(crate) struct ApplyHook<F: Copy>(pub(crate) Option<F>);

impl<F: Copy> PartialEq for ApplyHook<F> {
    #[inline]
    fn eq(&self, _other: &Self) -> bool {
        true
    }
}

impl<F: Copy> core::fmt::Debug for ApplyHook<F> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(if self.0.is_some() { "Some(..)" } else { "None" })
    }
}

/// Direct binary layout + visual + typography + interaction + responsive style payload.
///
/// Writes directly into `NodeStore` word tables (`Layout`, `Visual`, `Typography`, `Transform`,
/// `Interaction`, `Responsive`, `GridLayout`, `GridItem`, `Scroll`) without formatting or parsing
/// any CSS strings.
#[derive(Debug, Clone, PartialEq)]
pub struct TypedStyle {
    pub(crate) layout: LayoutSnapshot,
    pub(crate) style: VisualSnapshot,
    pub(crate) layout_mask: LayoutMask,
    pub(crate) style_mask: StyleMask,
    pub(crate) layout_ext_mask: LayoutExtMask,
    pub(crate) overflow_axes: u8,
    /// Flex container wrapping mode (`nowrap`, `wrap`, `wrap-reverse`).
    pub flex_wrap: Option<FlexWrap>,
    /// Explicit font family name or stack.
    pub font_family: Option<Cow<'static, str>>,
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
    /// OpenType variable-font axis settings (`font-variation-settings`).
    pub font_variations: Option<FontVariations>,
    /// `Some(empty)` explicitly clears shadows; `None` leaves them untouched.
    pub box_shadows: Option<Arc<[BoxShadow]>>,
    pub(crate) overflow: Option<(Overflow, Overflow)>,
    /// Horizontal scroll-chaining / bounce overscroll behavior.
    pub overscroll_behavior_x: Option<OverscrollBehavior>,
    /// Vertical scroll-chaining / bounce overscroll behavior.
    pub overscroll_behavior_y: Option<OverscrollBehavior>,
    /// Scroll anchoring behavior when content above the viewport resizes.
    pub overflow_anchor: Option<OverflowAnchor>,
    /// Scroll container fading-edge length in logical pixels (`0.0` = disabled).
    pub fading_edge_length: Option<f32>,
    pub(crate) layout_ext: Option<Arc<LayoutExt>>,
    pub(crate) extension: ext::StyleExtensions,
    /// Explicit 2D affine transform (translate, scale, rotate, origin).
    pub transform: Option<Transform2D>,
    /// Gradient or multi-layer background fill overriding flat color.
    pub background_fill: Option<BackgroundFill>,
    /// Alpha-channel drop shadow `(offset_x, offset_y, blur_radius, color)`.
    pub drop_shadow: Option<(f32, f32, f32, ColorRgba)>,
    /// Repeating geometric background pattern and/or linear fade mask (`mask-image`).
    pub background_pattern: Option<BackgroundPatternStyle>,
    /// Backdrop filter `(blur_radius, saturate)` (`backdrop-filter: blur(...) saturate(...)`).
    pub backdrop_filter: Option<(f32, f32)>,
    /// Typed CSS `clip-path` basic shape (`Inset`, `Circle`, `Ellipse`, `Polygon`).
    pub clip_path: Option<BoxShape>,
    /// Typed unified box shape (`border-shape` / per-corner `corner-shape` / cutouts).
    pub border_shape: Option<BoxShape>,
    /// Responsive visibility media query (`show_on`).
    pub show_on: Option<MediaQuery>,
    /// CSS `container-name` for named `@container` queries.
    pub container_name: Option<Cow<'static, str>>,
    /// Optional in-tree element anchoring (`anchor_name`, `anchor_scope`, `anchor_target`, `anchor-fill`).
    pub anchor: Option<Box<AnchorStyle>>,
    pub(crate) responsive: Option<Arc<Vec<PendingResponsiveRule>>>,
    pub(crate) container_rules: Option<Arc<Vec<PendingContainerRule>>>,
    /// Pointer cursor shape when hovering this node.
    pub cursor: Option<CursorKind>,
    /// Automatic pointer-capture policy on press.
    pub capture_mode: Option<PointerCaptureMode>,
    /// CSS `touch-action` gesture handoff mask.
    pub touch_action: Option<TouchAction>,
    /// Pointer hit-testing participation (`Auto` or `None`).
    pub pointer_events: Option<PointerEvents>,
    /// Marks this node as a `group` ancestor for descendant `group-*` state rules.
    pub is_group: Option<bool>,
    /// Inherited CSS `visibility` (`Visible`, `Hidden`, `Inherit`).
    pub visibility: Option<Visibility>,
    /// CSS `isolation` stacking context policy (`Auto`, `Isolate`).
    pub isolation: Option<Isolation>,
    pub(crate) state_rules: Option<Arc<Vec<PendingStateRule>>>,
    pub(crate) semantic_colors: SemanticColorBindings,
    pub(crate) layout_ext_hook: ApplyHook<apply::ApplyLayoutExtFn>,
    pub(crate) rules_hook: ApplyHook<apply::ApplyRulesFn>,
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
            flex_wrap: None,
            font_family: None,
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
            font_variations: None,
            box_shadows: None,
            overflow: None,
            overscroll_behavior_x: None,
            overscroll_behavior_y: None,
            overflow_anchor: None,
            fading_edge_length: None,
            layout_ext: None,
            extension: ext::StyleExtensions::Empty,
            transform: None,
            background_fill: None,
            drop_shadow: None,
            background_pattern: None,
            backdrop_filter: None,
            clip_path: None,
            border_shape: None,
            show_on: None,
            container_name: None,
            anchor: None,
            responsive: None,
            container_rules: None,
            cursor: None,
            capture_mode: None,
            touch_action: None,
            pointer_events: None,
            is_group: None,
            visibility: None,
            isolation: None,
            state_rules: None,
            semantic_colors: SemanticColorBindings::EMPTY,
            layout_ext_hook: ApplyHook(None),
            rules_hook: ApplyHook(None),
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

    /// Read-only view of extended layout properties (mutate via builder methods so field masks
    /// stay in sync).
    #[inline]
    pub fn layout_ext(&self) -> Option<&LayoutExt> {
        self.layout_ext.as_deref()
    }

    /// Read-only slice of attached interaction-state rules (empty when unset).
    #[inline]
    pub fn state_rules(&self) -> &[PendingStateRule] {
        self.state_rules.as_deref().map_or(&[], Vec::as_slice)
    }

    /// Read-only slice of attached `@media` responsive rules (empty when unset).
    #[inline]
    pub fn responsive_rules(&self) -> &[PendingResponsiveRule] {
        self.responsive.as_deref().map_or(&[], Vec::as_slice)
    }

    /// Read-only slice of attached `@container` rules (empty when unset).
    #[inline]
    pub fn container_rules(&self) -> &[PendingContainerRule] {
        self.container_rules.as_deref().map_or(&[], Vec::as_slice)
    }

    /// Borrows the underlying `Arc` holding interaction-state rules when allocated.
    #[inline]
    pub fn state_rules_arc(&self) -> Option<&Arc<Vec<PendingStateRule>>> {
        self.state_rules.as_ref()
    }

    /// Borrows the underlying `Arc` holding `@media` responsive rules when allocated.
    #[inline]
    pub fn responsive_rules_arc(&self) -> Option<&Arc<Vec<PendingResponsiveRule>>> {
        self.responsive.as_ref()
    }

    /// Borrows the underlying `Arc` holding `@container` rules when allocated.
    #[inline]
    pub fn container_rules_arc(&self) -> Option<&Arc<Vec<PendingContainerRule>>> {
        self.container_rules.as_ref()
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
        }
    }

    #[inline]
    pub(crate) fn ext_mut(&mut self) -> &mut LayoutExt {
        self.layout_ext_hook = ApplyHook(Some(apply::apply_layout_ext_hook));
        Arc::make_mut(
            self.layout_ext
                .get_or_insert_with(|| Arc::new(LayoutExt::default())),
        )
    }

    #[inline]
    pub(crate) fn enable_rules_hook(&mut self) {
        self.rules_hook = ApplyHook(Some(apply::apply_staged_rules));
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
    pub use nativeview_store::{GridLine, Length, Rgba};
    pub use nativeview_tables::container::{AnchoredFallbackQuery, ContainerQuery};
    pub use nativeview_tables::interaction::{CursorKind, InteractionState};
    pub use nativeview_tables::layout_ext::{
        GridSingleTrack, GridTrack, GridTrackPlacement, GridTrackUnit, LayoutDirection,
        PositionMode,
    };
    pub use nativeview_tables::media::{MediaPointer, MediaQuery};
    pub use nativeview_tables::shape::{
        BoxShape, Callout, Corner, CornerKind, CornerSpec, Cutout, DimCoord, EdgeNotch, PolyVertex,
        ShapeCmd, pct, px,
    };
    pub use nativeview_tables::tables::{
        AlignSelf, BoxShadow, ContainerType, CornerCurve, Display, FlexWrap, FontStyle, Isolation,
        Overflow, OverflowWrap, OverscrollBehavior, PointerEvents, Side, TextAlign, TextDecoration,
        TextTransform, TouchAction, UserSelect, Visibility, WhiteSpace,
    };
    pub use nativeview_tables::transform::Transform2D;
    pub use nativeview_tables::StylePatchExt;

    pub use crate::tokens::IntoTokenValue;
}
