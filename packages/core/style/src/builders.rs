//! Visual, typography, responsive, container, and interaction-state builders on [`TypedStyle`].
//!
//! `state_rules`, `responsive`, and `container_rules` are stored as `Option<Arc<Vec<...>>>` and
//! updated via `Arc::make_mut`, giving zero allocations when empty, zero extra `Arc` allocations
//! during builder chaining (`.on_hover_with(...).on_active_with(...)`), and zero-alloc `Arc::clone`
//! on reactive toggles.

use std::borrow::Cow;
use std::sync::Arc;

use nativeview_abi::{ColorRgba, FlexAlign, FlexDirection, FlexJustify};
use nativeview_store::Length;
use nativeview_tables::container::ContainerQuery;
use nativeview_tables::interaction::{CursorKind, InteractionState};
use nativeview_tables::media::MediaQuery;
use nativeview_tables::tables::{
    BoxShadow, FontStyle, Overflow, OverflowAnchor, OverflowWrap, OverscrollBehavior,
    PointerCaptureMode, PointerEvents, TextAlign, TextDecoration, TouchAction, UserSelect, WhiteSpace,
};

use crate::ext::{STYLE_COLOR_BG, STYLE_COLOR_BORDER, STYLE_COLOR_TEXT};
use crate::mask::{
    OV_BOTH, OV_X, OV_Y, S_BG, S_BORDER_COLOR, S_BORDER_RADIUS, S_BORDER_WIDTH, S_FONT_SIZE,
    S_OPACITY, S_OUTLINE_COLOR, S_OUTLINE_OFFSET, S_OUTLINE_WIDTH, S_TEXT_COLOR, S_Z_INDEX,
};
use crate::pending_patch::{
    PendingContainerRule, PendingResponsiveRule, PendingStateRule, PendingStylePatch,
};
use crate::TypedStyle;

impl TypedStyle {
    // --- Visual style ---

    /// Sets background fill color (`Visual::background`).
    #[inline]
    pub fn bg(mut self, color: ColorRgba) -> Self {
        self.style.background = color;
        self.style_mask |= S_BG;
        self.clear_extension_color_channels(STYLE_COLOR_BG);
        self
    }

    /// Alias for [`Self::bg`].
    #[inline]
    pub fn background(self, color: ColorRgba) -> Self {
        self.bg(color)
    }

    /// Sets foreground text color (`Typography::color`).
    #[inline]
    pub fn color(mut self, color: ColorRgba) -> Self {
        self.style.text_color = color;
        self.style_mask |= S_TEXT_COLOR;
        self.clear_extension_color_channels(STYLE_COLOR_TEXT);
        self
    }

    /// Alias for [`Self::color`].
    #[inline]
    pub fn text_color(self, color: ColorRgba) -> Self {
        self.color(color)
    }

    /// Sets both `border-width` (points) and `border-color`.
    #[inline]
    pub fn border(mut self, width: f32, color: ColorRgba) -> Self {
        self.style.border_width = Self::sanitize(width).max(0.0);
        self.style.border_color = color;
        self.style_mask |= S_BORDER_WIDTH | S_BORDER_COLOR;
        self.clear_extension_color_channels(STYLE_COLOR_BORDER);
        self
    }

    /// Sets `border-width` in logical points.
    #[inline]
    pub fn border_width(mut self, width: f32) -> Self {
        self.style.border_width = Self::sanitize(width).max(0.0);
        self.style_mask |= S_BORDER_WIDTH;
        self
    }

    /// Sets `border-color`.
    #[inline]
    pub fn border_color(mut self, color: ColorRgba) -> Self {
        self.style.border_color = color;
        self.style_mask |= S_BORDER_COLOR;
        self.clear_extension_color_channels(STYLE_COLOR_BORDER);
        self
    }

    /// Sets both `outline-width` (points) and `outline-color`.
    #[inline]
    pub fn outline(mut self, width: f32, color: ColorRgba) -> Self {
        self.style.outline_width = Self::sanitize(width).max(0.0);
        self.style.outline_color = color;
        self.style_mask |= S_OUTLINE_WIDTH | S_OUTLINE_COLOR;
        self
    }

    /// Sets `outline-width` in logical points.
    #[inline]
    pub fn outline_width(mut self, width: f32) -> Self {
        self.style.outline_width = Self::sanitize(width).max(0.0);
        self.style_mask |= S_OUTLINE_WIDTH;
        self
    }

    /// Sets `outline-color`.
    #[inline]
    pub fn outline_color(mut self, color: ColorRgba) -> Self {
        self.style.outline_color = color;
        self.style_mask |= S_OUTLINE_COLOR;
        self
    }

    /// Sets `outline-offset` in logical points.
    #[inline]
    pub fn outline_offset(mut self, offset: f32) -> Self {
        self.style.outline_offset = Self::sanitize(offset);
        self.style_mask |= S_OUTLINE_OFFSET;
        self
    }

    /// Sets uniform `border-radius` in logical points.
    #[inline]
    pub fn radius(mut self, radius: f32) -> Self {
        self.style.border_radius = Self::sanitize(radius).max(0.0);
        self.style_mask |= S_BORDER_RADIUS;
        self
    }

    /// Alias for [`Self::radius`].
    #[inline]
    pub fn border_radius(self, radius: f32) -> Self {
        self.radius(radius)
    }

    /// Sets `opacity` clamped to `0.0..=1.0`.
    #[inline]
    pub fn opacity(mut self, opacity: f32) -> Self {
        self.style.opacity = Self::sanitize(opacity).clamp(0.0, 1.0);
        self.style_mask |= S_OPACITY;
        self
    }

    /// Sets `font-size` in logical points (clamped `>= 1.0`).
    #[inline]
    pub fn font_size(mut self, px: f32) -> Self {
        self.style.font_size = Self::sanitize(px).max(1.0);
        self.style_mask |= S_FONT_SIZE;
        self
    }

    /// Sets explicit stacking `z-index`.
    #[inline]
    pub fn z_index(mut self, z: i32) -> Self {
        self.style.z_index = Some(nativeview_abi::ZIndex(z));
        self.style_mask |= S_Z_INDEX;
        self
    }

    /// Resets `z-index` to `auto`.
    #[inline]
    pub fn z_index_auto(mut self) -> Self {
        self.style.z_index = None;
        self.style_mask |= S_Z_INDEX;
        self
    }

    // --- Typography / Shadow / Overflow ---

    /// Sets `font-family`.
    #[inline]
    pub fn font_family(mut self, family: impl Into<Cow<'static, str>>) -> Self {
        self.font_family = Some(family.into());
        self
    }

    /// Sets `line-height`.
    #[inline]
    pub fn line_height(mut self, lh: Length) -> Self {
        self.line_height = Some(lh);
        self
    }

    /// Sets `line-height` in logical points.
    #[inline]
    pub fn line_height_px(self, px: f32) -> Self {
        self.line_height(Length::points(Self::sanitize(px).max(0.0)))
    }

    /// Sets unitless `line-height` multiplier (e.g. `1.5`).
    #[inline]
    pub fn line_height_ratio(self, ratio: f32) -> Self {
        self.line_height(Length::percent(Self::sanitize(ratio * 100.0).max(0.0)))
    }

    /// Sets CSS `letter-spacing` in logical pixels (px).
    #[inline]
    pub fn letter_spacing(mut self, px: f32) -> Self { self.letter_spacing = Some(Self::sanitize(px)); self }

    /// Sets numeric `font-weight` clamped to `1..=1000`.
    #[inline]
    pub fn font_weight(mut self, weight: u16) -> Self { self.font_weight = Some(weight.clamp(1, 1000)); self }

    /// Sets `font-style` (`Normal`, `Italic`, `Oblique`).
    #[inline]
    pub fn font_style(mut self, style: FontStyle) -> Self { self.font_style = Some(style); self }

    /// Shorthand for [`Self::font_style`] with [`FontStyle::Italic`].
    #[inline]
    pub fn italic(self) -> Self { self.font_style(FontStyle::Italic) }

    /// Sets horizontal `text-align`.
    #[inline]
    pub fn text_align(mut self, align: TextAlign) -> Self {
        self.text_align = Some(align);
        self
    }

    /// Sets `white-space` collapsing and wrapping mode.
    #[inline]
    pub fn white_space(mut self, mode: WhiteSpace) -> Self {
        self.white_space = Some(mode);
        self
    }

    /// Sets `overflow-wrap` word-breaking behavior.
    #[inline]
    pub fn overflow_wrap(mut self, wrap: OverflowWrap) -> Self {
        self.overflow_wrap = Some(wrap);
        self
    }

    /// Sets `text-decoration`.
    #[inline]
    pub fn text_decoration(mut self, decoration: TextDecoration) -> Self {
        self.text_decoration = Some(decoration);
        self
    }

    /// Sets `user-select` text selection mode.
    #[inline]
    pub fn user_select(mut self, mode: UserSelect) -> Self {
        self.user_select = Some(mode);
        self
    }

    /// Sets the node's shadows (`[]` / `None` explicitly clears any previous shadows).
    #[inline]
    pub fn box_shadows(mut self, shadows: impl IntoIterator<Item = BoxShadow>) -> Self {
        let mut iter = shadows.into_iter();
        let Some(first) = iter.next() else {
            static EMPTY: std::sync::LazyLock<Arc<[BoxShadow]>> =
                std::sync::LazyLock::new(|| Arc::from([]));
            self.box_shadows = Some(Arc::clone(&EMPTY));
            return self;
        };
        self.box_shadows = Some(core::iter::once(first).chain(iter).collect::<Arc<[BoxShadow]>>());
        self
    }

    /// Sets both `overflow-x` and `overflow-y`.
    #[inline]
    pub fn overflow(mut self, mode: Overflow) -> Self {
        self.overflow = Some((mode, mode));
        self.overflow_axes = OV_BOTH;
        self
    }

    /// Alias for [`Self::overflow`].
    #[inline]
    pub fn overflow_mode(self, mode: Overflow) -> Self {
        self.overflow(mode)
    }

    /// Sets horizontal `overflow-x`.
    #[inline]
    pub fn overflow_x(mut self, mode: Overflow) -> Self {
        let (_, y) = self.overflow.unwrap_or((Overflow::Visible, Overflow::Visible));
        self.overflow = Some((mode, y));
        self.overflow_axes |= OV_X;
        self
    }

    /// Sets vertical `overflow-y`.
    #[inline]
    pub fn overflow_y(mut self, mode: Overflow) -> Self {
        let (x, _) = self.overflow.unwrap_or((Overflow::Visible, Overflow::Visible));
        self.overflow = Some((x, mode));
        self.overflow_axes |= OV_Y;
        self
    }

    /// Sets both `overscroll-behavior-x` and `overscroll-behavior-y`.
    #[inline]
    pub fn overscroll_behavior(mut self, mode: OverscrollBehavior) -> Self {
        self.overscroll_behavior_x = Some(mode);
        self.overscroll_behavior_y = Some(mode);
        self
    }

    /// Sets `overscroll-behavior-x`.
    #[inline]
    pub fn overscroll_behavior_x(mut self, mode: OverscrollBehavior) -> Self {
        self.overscroll_behavior_x = Some(mode);
        self
    }

    /// Sets `overscroll-behavior-y`.
    #[inline]
    pub fn overscroll_behavior_y(mut self, mode: OverscrollBehavior) -> Self {
        self.overscroll_behavior_y = Some(mode);
        self
    }

    /// Sets `overflow-anchor`.
    #[inline]
    pub fn overflow_anchor(mut self, mode: OverflowAnchor) -> Self {
        self.overflow_anchor = Some(mode);
        self
    }

    // --- Responsive visibility & `@media` style rules ---

    /// Shows this node only while `query` matches.
    #[inline]
    pub fn show_on(mut self, query: MediaQuery) -> Self {
        self.show_on = Some(query);
        self
    }

    /// Attaches a `@media` style rule applied while `query` matches.
    #[inline]
    pub fn at(mut self, query: MediaQuery, patch: impl Into<PendingStylePatch>) -> Self {
        let rules = self.responsive.get_or_insert_with(|| Arc::new(Vec::new()));
        Arc::make_mut(rules).push(PendingResponsiveRule {
            query,
            patch: patch.into(),
        });
        self
    }

    /// Fluent builder variant of [`Self::at`].
    #[inline]
    pub fn at_with(
        self,
        query: MediaQuery,
        build: impl FnOnce(PendingStylePatch) -> PendingStylePatch,
    ) -> Self {
        self.at(query, build(PendingStylePatch::new()))
    }

    // --- `@container` style rules ---

    /// Applies `patch` while the nearest ancestor query container (see
    /// [`TypedStyle::container_type`]) matches `query`. Never matches without one.
    #[inline]
    pub fn at_container(
        mut self,
        query: ContainerQuery,
        patch: impl Into<PendingStylePatch>,
    ) -> Self {
        let rules = self
            .container_rules
            .get_or_insert_with(|| Arc::new(Vec::new()));
        Arc::make_mut(rules).push(PendingContainerRule {
            name: None,
            query,
            patch: patch.into(),
        });
        self
    }

    /// Fluent builder variant of [`Self::at_container`].
    #[inline]
    pub fn at_container_with(
        self,
        query: ContainerQuery,
        build: impl FnOnce(PendingStylePatch) -> PendingStylePatch,
    ) -> Self {
        self.at_container(query, build(PendingStylePatch::new()))
    }

    /// Applies `patch` while the nearest ancestor query container whose `container-name` equals
    /// `name` matches `query` (`@container <name> (...)`).
    #[inline]
    pub fn at_named_container(
        mut self,
        name: impl Into<Arc<str>>,
        query: ContainerQuery,
        patch: impl Into<PendingStylePatch>,
    ) -> Self {
        let rules = self
            .container_rules
            .get_or_insert_with(|| Arc::new(Vec::new()));
        Arc::make_mut(rules).push(PendingContainerRule {
            name: Some(name.into()),
            query,
            patch: patch.into(),
        });
        self
    }

    /// Fluent builder variant of [`Self::at_named_container`].
    #[inline]
    pub fn at_named_container_with(
        self,
        name: impl Into<Arc<str>>,
        query: ContainerQuery,
        build: impl FnOnce(PendingStylePatch) -> PendingStylePatch,
    ) -> Self {
        self.at_named_container(name, query, build(PendingStylePatch::new()))
    }

    /// Attaches a `@media` rule matching compact viewports.
    #[inline]
    pub fn on_compact(self, patch: impl Into<PendingStylePatch>) -> Self {
        self.at(MediaQuery::compact(), patch)
    }

    /// Attaches a `@media` rule matching medium viewports.
    #[inline]
    pub fn on_medium(self, patch: impl Into<PendingStylePatch>) -> Self {
        self.at(MediaQuery::medium(), patch)
    }

    /// Attaches a `@media` rule matching expanded viewports.
    #[inline]
    pub fn on_expanded(self, patch: impl Into<PendingStylePatch>) -> Self {
        self.at(MediaQuery::expanded(), patch)
    }

    // --- Interactive pseudo-state rules & typed pointer cursor ---

    /// Sets the pointer `cursor` shape.
    #[inline]
    pub fn cursor(mut self, cursor: CursorKind) -> Self {
        self.cursor = Some(cursor);
        self
    }

    /// Sets the automatic pointer-capture mode.
    #[inline]
    pub fn capture_mode(mut self, mode: PointerCaptureMode) -> Self {
        self.capture_mode = Some(mode);
        self
    }

    /// Shorthand for `capture_mode(PointerCaptureMode::OnPrimaryDown)`.
    #[inline]
    pub fn capture_on_primary_down(self) -> Self {
        self.capture_mode(PointerCaptureMode::OnPrimaryDown)
    }

    /// CSS `touch-action`: the touch / pen gestures the core may take over from a contact that
    /// starts here (`TouchAction::NONE`: the app handles them all).
    #[inline]
    pub fn touch_action(mut self, action: TouchAction) -> Self {
        self.touch_action = Some(action);
        self
    }

    /// Sets `pointer-events` hit-testing mode.
    #[inline]
    pub fn pointer_events(mut self, mode: PointerEvents) -> Self {
        self.pointer_events = Some(mode);
        self
    }

    /// Shorthand for `pointer_events(PointerEvents::None)`.
    #[inline]
    pub fn pointer_events_none(self) -> Self {
        self.pointer_events(PointerEvents::None)
    }

    /// Attaches a style patch activated while interaction `state` holds.
    #[inline]
    pub fn on_state(
        mut self,
        state: InteractionState,
        patch: impl Into<PendingStylePatch>,
    ) -> Self {
        let rules = self.state_rules.get_or_insert_with(|| Arc::new(Vec::new()));
        Arc::make_mut(rules).push(PendingStateRule {
            state,
            patch: patch.into(),
        });
        self
    }

    /// Fluent builder variant of [`Self::on_state`].
    #[inline]
    pub fn on_state_with(
        self,
        state: InteractionState,
        build: impl FnOnce(PendingStylePatch) -> PendingStylePatch,
    ) -> Self {
        self.on_state(state, build(PendingStylePatch::new()))
    }

    /// Attaches a `:hover` state patch.
    #[inline]
    pub fn on_hover(self, patch: impl Into<PendingStylePatch>) -> Self {
        self.on_state(InteractionState::HOVER, patch)
    }

    /// Fluent builder variant of [`Self::on_hover`].
    #[inline]
    pub fn on_hover_with(
        self,
        build: impl FnOnce(PendingStylePatch) -> PendingStylePatch,
    ) -> Self {
        self.on_state_with(InteractionState::HOVER, build)
    }

    /// Attaches an `:active` state patch.
    #[inline]
    pub fn on_active(self, patch: impl Into<PendingStylePatch>) -> Self {
        self.on_state(InteractionState::ACTIVE, patch)
    }

    /// Fluent builder variant of [`Self::on_active`].
    #[inline]
    pub fn on_active_with(
        self,
        build: impl FnOnce(PendingStylePatch) -> PendingStylePatch,
    ) -> Self {
        self.on_state_with(InteractionState::ACTIVE, build)
    }

    /// Attaches a `:focus` state patch.
    #[inline]
    pub fn on_focus(self, patch: impl Into<PendingStylePatch>) -> Self {
        self.on_state(InteractionState::FOCUS, patch)
    }

    /// Fluent builder variant of [`Self::on_focus`].
    #[inline]
    pub fn on_focus_with(
        self,
        build: impl FnOnce(PendingStylePatch) -> PendingStylePatch,
    ) -> Self {
        self.on_state_with(InteractionState::FOCUS, build)
    }

    /// Attaches a `:focus-visible` state patch.
    #[inline]
    pub fn on_focus_visible(self, patch: impl Into<PendingStylePatch>) -> Self {
        self.on_state(InteractionState::FOCUS_VISIBLE, patch)
    }

    /// Fluent builder variant of [`Self::on_focus_visible`].
    #[inline]
    pub fn on_focus_visible_with(
        self,
        build: impl FnOnce(PendingStylePatch) -> PendingStylePatch,
    ) -> Self {
        self.on_state_with(InteractionState::FOCUS_VISIBLE, build)
    }

    /// Attaches a `:disabled` state patch.
    #[inline]
    pub fn on_disabled(self, patch: impl Into<PendingStylePatch>) -> Self {
        self.on_state(InteractionState::DISABLED, patch)
    }

    /// Fluent builder variant of [`Self::on_disabled`].
    #[inline]
    pub fn on_disabled_with(
        self,
        build: impl FnOnce(PendingStylePatch) -> PendingStylePatch,
    ) -> Self {
        self.on_state_with(InteractionState::DISABLED, build)
    }

    /// Attaches a `:drag-over` drop-target state patch.
    #[inline]
    pub fn on_drag_over(self, patch: impl Into<PendingStylePatch>) -> Self {
        self.on_state(InteractionState::DRAG_OVER, patch)
    }

    /// Fluent builder variant of [`Self::on_drag_over`].
    #[inline]
    pub fn on_drag_over_with(
        self,
        build: impl FnOnce(PendingStylePatch) -> PendingStylePatch,
    ) -> Self {
        self.on_state_with(InteractionState::DRAG_OVER, build)
    }

    /// Alias for [`Self::on_drag_over`].
    #[inline]
    pub fn drag_over(self, patch: impl Into<PendingStylePatch>) -> Self {
        self.on_drag_over(patch)
    }

    /// Alias for [`Self::on_drag_over_with`].
    #[inline]
    pub fn drag_over_with(
        self,
        build: impl FnOnce(PendingStylePatch) -> PendingStylePatch,
    ) -> Self {
        self.on_drag_over_with(build)
    }
}

/// Parses a CSS `flex-direction` keyword into [`FlexDirection`] (defaults to `Column`).
#[inline]
pub fn parse_flex_direction(value: &str) -> FlexDirection {
    match value.trim() {
        "row" => FlexDirection::Row,
        "column-reverse" | "columnReverse" => FlexDirection::ColumnReverse,
        "row-reverse" | "rowReverse" => FlexDirection::RowReverse,
        _ => FlexDirection::Column,
    }
}

/// Parses a CSS `justify-content` keyword into [`FlexJustify`] (defaults to `FlexStart`).
#[inline]
pub fn parse_flex_justify(value: &str) -> FlexJustify {
    match value.trim() {
        "center" => FlexJustify::Center,
        "flex-end" | "end" => FlexJustify::FlexEnd,
        "space-between" | "spaceBetween" => FlexJustify::SpaceBetween,
        "space-around" | "spaceAround" => FlexJustify::SpaceAround,
        "space-evenly" | "spaceEvenly" => FlexJustify::SpaceEvenly,
        _ => FlexJustify::FlexStart,
    }
}

/// Parses a CSS `align-items` keyword into [`FlexAlign`] (defaults to `Stretch`).
#[inline]
pub fn parse_flex_align(value: &str) -> FlexAlign {
    match value.trim() {
        "flex-start" | "start" => FlexAlign::FlexStart,
        "center" => FlexAlign::Center,
        "flex-end" | "end" => FlexAlign::FlexEnd,
        "baseline" => FlexAlign::Baseline,
        _ => FlexAlign::Stretch,
    }
}
