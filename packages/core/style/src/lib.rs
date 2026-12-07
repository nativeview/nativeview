//! Framework-agnostic typed style payload ([`TypedStyle`], aliased [`Style`]) writing directly
//! into `NodeStore` word tables (`Layout`, `Visual`, `Typography`, `GridLayout`, `GridItem`,
//! `Scroll`, `Transform`, `Interaction`, `Responsive`) with zero CSS string parsing.
//!
//! - `state_rules`, `responsive`, and `container_rules` are stored behind `Option<Arc<Vec<...>>>`
//!   and mutated via `Arc::make_mut` (0 heap allocations when empty, 0 extra allocations when
//!   chaining rules, 0-alloc `Arc::clone` on reactive toggles).
//! - [`StyleOverrideMask`] masks out overridden `LayoutMask`, `StyleMask`, `LayoutExtMask`,
//!   `Transform`, `ShowOn`, and [`StyleExtension`] color channels in O(1) during both
//!   [`TypedStyle::apply_to_tx_with_prev`] and [`TypedStyle::clear_diff_from`].

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

mod apply;
mod builders;
mod clear;
mod ext;
mod layout;
mod layout_ext;
mod mask;
mod merge;
mod override_mask;
mod paint;
mod pending_patch;

pub use builders::{parse_flex_align, parse_flex_direction, parse_flex_justify};
pub use pending_patch::{
    PendingContainerRule, PendingResponsiveRule, PendingStateRule, PendingStylePatch,
};
pub use ext::{StyleExtension, STYLE_COLOR_BG, STYLE_COLOR_BORDER, STYLE_COLOR_TEXT};
pub use mask::{
    LayoutExtMask, LayoutMask, StyleMask, E_ASPECT_RATIO, E_COL_GAP, E_CONTAINER_TYPE, E_DIRECTION,
    E_DISPLAY, E_FLEX_BASIS, E_GRID_COLS, E_GRID_COL_ITEM, E_GRID_ITEM_ANY, E_GRID_LAYOUT_ANY,
    E_GRID_ROWS, E_GRID_ROW_ITEM, E_INSET_BOTTOM, E_INSET_LEFT, E_INSET_RIGHT, E_INSET_TOP,
    E_LAYOUT_TABLE_BITS, E_MAR_INLINE_ANY, E_MAR_INLINE_END, E_MAR_INLINE_START, E_PAD_INLINE_ANY,
    E_PAD_INLINE_END, E_PAD_INLINE_START, E_POSITION, E_ROW_GAP, L_ALIGN_ITEMS, L_ALIGN_SELF,
    L_FLEX_DIR, L_FLEX_GROW, L_FLEX_SHRINK, L_GAP, L_HEIGHT, L_JUSTIFY, L_MAR_ALL, L_MAR_BOTTOM,
    L_MAR_LEFT, L_MAR_RIGHT, L_MAR_TOP, L_MAR_X, L_MAR_Y, L_MAX_HEIGHT, L_MAX_WIDTH, L_MIN_HEIGHT,
    L_MIN_WIDTH, L_PAD_ALL, L_PAD_BOTTOM, L_PAD_LEFT, L_PAD_RIGHT, L_PAD_TOP, L_PAD_X, L_PAD_Y,
    L_WIDTH, S_BG, S_BORDER_COLOR, S_BORDER_RADIUS, S_BORDER_WIDTH, S_FONT_SIZE, S_OPACITY,
    S_OUTLINE_COLOR, S_OUTLINE_OFFSET, S_OUTLINE_WIDTH, S_TEXT_COLOR, S_TYPO_BITS, S_VISUAL_BITS,
    S_Z_INDEX,
};
pub use override_mask::{
    color_channels_from_style_mask, style_mask_from_color_channels, StyleOverrideMask,
    OVERRIDE_BACKGROUND_FILL, OVERRIDE_BOX_SHADOWS, OVERRIDE_CAPTURE_MODE, OVERRIDE_TOUCH_ACTION,
    OVERRIDE_CONTAINER_RULES, OVERRIDE_CURSOR, OVERRIDE_FLEX_WRAP, OVERRIDE_FONT_FAMILY,
    OVERRIDE_FONT_STYLE, OVERRIDE_FONT_WEIGHT, OVERRIDE_INTERACTION_EXTRA_BITS,
    OVERRIDE_LAYOUT_EXTRA_BITS, OVERRIDE_LINE_HEIGHT, OVERRIDE_OVERFLOW_ANCHOR,
    OVERRIDE_OVERFLOW_BOTH, OVERRIDE_OVERFLOW_WRAP, OVERRIDE_OVERFLOW_X, OVERRIDE_OVERFLOW_Y,
    OVERRIDE_OVERSCROLL_X, OVERRIDE_OVERSCROLL_Y, OVERRIDE_POINTER_EVENTS, OVERRIDE_RESPONSIVE,
    OVERRIDE_RESPONSIVE_EXTRA_BITS, OVERRIDE_SCROLL_EXTRA_BITS, OVERRIDE_SHOW_ON,
    OVERRIDE_STATE_RULES, OVERRIDE_TEXT_ALIGN, OVERRIDE_TEXT_DECORATION, OVERRIDE_TRANSFORM,
    OVERRIDE_TYPO_EXTRA_BITS, OVERRIDE_USER_SELECT, OVERRIDE_VISUAL_EXTRA_BITS,
    OVERRIDE_WHITE_SPACE,
};

use std::borrow::Cow;
use std::sync::Arc;

use nativeview_abi::{ColorRgba, Dimension};
use nativeview_store::Length;
use nativeview_tables::interaction::CursorKind;
use nativeview_tables::layout_ext::LayoutExt;
use nativeview_tables::media::MediaQuery;
use nativeview_tables::paint::BackgroundFill;
use nativeview_tables::tables::{
    BoxShadow, FlexWrap, FontStyle, Overflow, OverflowAnchor, OverflowWrap, OverscrollBehavior,
    PointerCaptureMode, PointerEvents, TextAlign, TextDecoration, TouchAction, UserSelect, WhiteSpace,
};
use nativeview_tables::transform::Transform2D;
use nativeview_tables::{LayoutSnapshot, VisualSnapshot};

/// Concise alias for [`TypedStyle`].
pub type Style = TypedStyle;

/// Standalone wrapper carrying a [`MediaQuery`] for conditional visibility (`show_on`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ShowOn(pub MediaQuery);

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
#[derive(Debug, Clone, PartialEq)]
pub struct TypedStyle {
    pub(crate) layout: LayoutSnapshot,
    pub(crate) style: VisualSnapshot,
    pub(crate) layout_mask: LayoutMask,
    pub(crate) style_mask: StyleMask,
    pub(crate) layout_ext_mask: LayoutExtMask,
    pub(crate) overflow_axes: u8,
    pub flex_wrap: Option<FlexWrap>,
    pub font_family: Option<Cow<'static, str>>,
    pub line_height: Option<Length>,
    pub font_weight: Option<u16>,
    pub font_style: Option<FontStyle>,
    pub text_align: Option<TextAlign>,
    pub white_space: Option<WhiteSpace>,
    pub overflow_wrap: Option<OverflowWrap>,
    pub text_decoration: Option<TextDecoration>,
    pub user_select: Option<UserSelect>,
    /// `Some(empty)` explicitly clears shadows; `None` leaves them untouched.
    pub box_shadows: Option<Arc<[BoxShadow]>>,
    pub(crate) overflow: Option<(Overflow, Overflow)>,
    pub overscroll_behavior_x: Option<OverscrollBehavior>,
    pub overscroll_behavior_y: Option<OverscrollBehavior>,
    pub overflow_anchor: Option<OverflowAnchor>,
    pub(crate) layout_ext: Option<Arc<LayoutExt>>,
    pub(crate) extension: ext::StyleExtensions,
    pub transform: Option<Transform2D>,
    pub background_fill: Option<BackgroundFill>,
    pub show_on: Option<MediaQuery>,
    pub container_name: Option<Cow<'static, str>>,
    pub(crate) responsive: Option<Arc<Vec<PendingResponsiveRule>>>,
    pub(crate) container_rules: Option<Arc<Vec<PendingContainerRule>>>,
    pub cursor: Option<CursorKind>,
    pub capture_mode: Option<PointerCaptureMode>,
    pub touch_action: Option<TouchAction>,
    pub pointer_events: Option<PointerEvents>,
    pub(crate) state_rules: Option<Arc<Vec<PendingStateRule>>>,
}

impl Default for TypedStyle {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

impl TypedStyle {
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
            font_weight: None,
            font_style: None,
            text_align: None,
            white_space: None,
            overflow_wrap: None,
            text_decoration: None,
            user_select: None,
            box_shadows: None,
            overflow: None,
            overscroll_behavior_x: None,
            overscroll_behavior_y: None,
            overflow_anchor: None,
            layout_ext: None,
            extension: ext::StyleExtensions::Empty,
            transform: None,
            background_fill: None,
            show_on: None,
            container_name: None,
            responsive: None,
            container_rules: None,
            cursor: None,
            capture_mode: None,
            touch_action: None,
            pointer_events: None,
            state_rules: None,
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
        Arc::make_mut(
            self.layout_ext
                .get_or_insert_with(|| Arc::new(LayoutExt::default())),
        )
    }
}

/// Packs a [`MediaQuery`] into `(show_on_widths, show_on_env)` `u32` words for `Responsive`.
#[inline]
pub const fn pack_media_query(q: MediaQuery) -> (u32, u32) {
    nativeview_tables::tables::Responsive::pack_media_query(q)
}
