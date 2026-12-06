//! Visual, typography, responsive, container, and interaction-state builders on [`TypedStyle`].
//!
//! `state_rules`, `responsive`, and `container_rules` are stored as `Option<Arc<Vec<...>>>` and
//! updated via `Arc::make_mut`, giving zero allocations when empty, zero extra `Arc` allocations
//! during builder chaining (`.on_hover_with(...).on_active_with(...)`), and zero-alloc `Arc::clone`
//! on reactive toggles.

use std::borrow::Cow;
use std::sync::Arc;

use nativeview_abi::{ColorRgba, FlexAlign, FlexDirection, FlexJustify};
use nativeview_store::{Length, RowPatch};
use nativeview_tables::container::ContainerQuery;
use nativeview_tables::interaction::{CursorKind, InteractionState};
use nativeview_tables::layout_ext::GridTrack;
use nativeview_tables::media::MediaQuery;
use nativeview_tables::paint::{BackgroundFill, GradientStop, LinearGradient, RadialGradient};
use nativeview_tables::tables::{
    BoxShadow, FontStyle, Overflow, OverflowAnchor, OverflowWrap, OverscrollBehavior,
    PointerCaptureMode, PointerEvents, TextAlign, TextDecoration, TouchAction, UserSelect, WhiteSpace,
};
use nativeview_tables::StylePatchExt;

use crate::ext::{STYLE_COLOR_BG, STYLE_COLOR_BORDER, STYLE_COLOR_TEXT};
use crate::mask::{
    OV_BOTH, OV_X, OV_Y, S_BG, S_BORDER_COLOR, S_BORDER_RADIUS, S_BORDER_WIDTH, S_FONT_SIZE,
    S_OPACITY, S_OUTLINE_COLOR, S_OUTLINE_OFFSET, S_OUTLINE_WIDTH, S_TEXT_COLOR, S_Z_INDEX,
};
use crate::TypedStyle;

/// Staged style patch for [`TypedStyle`] responsive, container, and interaction-state rules.
///
/// Wraps a table-generic [`RowPatch`] (forwarding every [`StylePatchExt`] fluent builder directly)
/// plus optional uninterned child resources (`BackgroundFill`, `GridTrack` lists) that are interned
/// via [`nativeview_store::TempResources`] during [`TypedStyle::apply_to_tx`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PendingStylePatch {
    pub patch: RowPatch,
    pub background_fill: Option<BackgroundFill>,
    pub grid_template_columns: Option<Arc<[GridTrack]>>,
    pub grid_template_rows: Option<Arc<[GridTrack]>>,
}

impl PendingStylePatch {
    #[inline]
    pub const fn new() -> Self {
        Self {
            patch: RowPatch::new(),
            background_fill: None,
            grid_template_columns: None,
            grid_template_rows: None,
        }
    }

    #[inline]
    pub fn has_pending_resources(&self) -> bool {
        self.background_fill.is_some()
            || self.grid_template_columns.is_some()
            || self.grid_template_rows.is_some()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.patch.is_empty() && !self.has_pending_resources()
    }

    #[inline]
    pub fn background_fill(mut self, fill: BackgroundFill) -> Self {
        self.background_fill = Some(fill);
        self
    }

    #[inline]
    pub fn linear_gradient(
        mut self,
        angle_deg: f32,
        stops: impl Into<Vec<GradientStop>>,
    ) -> Self {
        self.background_fill = Some(BackgroundFill::Linear(LinearGradient::new(
            angle_deg, stops,
        )));
        self
    }

    #[inline]
    pub fn radial_gradient(
        mut self,
        center_x: f32,
        center_y: f32,
        radius: f32,
        stops: impl Into<Vec<GradientStop>>,
    ) -> Self {
        self.background_fill = Some(BackgroundFill::Radial(RadialGradient::new(
            center_x, center_y, radius, stops,
        )));
        self
    }

    #[inline]
    pub fn grid_cols(mut self, tracks: impl Into<Vec<GridTrack>>) -> Self {
        self.grid_template_columns = Some(Arc::from(tracks.into()));
        self
    }

    #[inline]
    pub fn grid_rows(mut self, tracks: impl Into<Vec<GridTrack>>) -> Self {
        self.grid_template_rows = Some(Arc::from(tracks.into()));
        self
    }
}

impl From<RowPatch> for PendingStylePatch {
    #[inline]
    fn from(patch: RowPatch) -> Self {
        Self {
            patch,
            background_fill: None,
            grid_template_columns: None,
            grid_template_rows: None,
        }
    }
}

impl StylePatchExt for PendingStylePatch {
    #[inline(always)]
    fn row_patch(&self) -> &RowPatch {
        &self.patch
    }

    #[inline(always)]
    fn row_patch_mut(&mut self) -> &mut RowPatch {
        &mut self.patch
    }
}

/// Staged `(MediaQuery, PendingStylePatch)` rule attached to [`TypedStyle`].
#[derive(Debug, Clone, PartialEq)]
pub struct PendingResponsiveRule {
    pub query: MediaQuery,
    pub patch: PendingStylePatch,
}

/// Staged `(ContainerQuery, PendingStylePatch)` `@container` rule attached to [`TypedStyle`].
#[derive(Debug, Clone, PartialEq)]
pub struct PendingContainerRule {
    pub query: ContainerQuery,
    pub patch: PendingStylePatch,
}

/// Staged `(InteractionState, PendingStylePatch)` rule attached to [`TypedStyle`].
#[derive(Debug, Clone, PartialEq)]
pub struct PendingStateRule {
    pub state: InteractionState,
    pub patch: PendingStylePatch,
}

impl TypedStyle {
    // --- Visual style ---

    #[inline]
    pub fn bg(mut self, color: ColorRgba) -> Self {
        self.style.background = color;
        self.style_mask |= S_BG;
        self.clear_extension_color_channels(STYLE_COLOR_BG);
        self
    }

    #[inline]
    pub fn background(self, color: ColorRgba) -> Self {
        self.bg(color)
    }

    #[inline]
    pub fn color(mut self, color: ColorRgba) -> Self {
        self.style.text_color = color;
        self.style_mask |= S_TEXT_COLOR;
        self.clear_extension_color_channels(STYLE_COLOR_TEXT);
        self
    }

    #[inline]
    pub fn text_color(self, color: ColorRgba) -> Self {
        self.color(color)
    }

    #[inline]
    pub fn border(mut self, width: f32, color: ColorRgba) -> Self {
        self.style.border_width = Self::sanitize(width).max(0.0);
        self.style.border_color = color;
        self.style_mask |= S_BORDER_WIDTH | S_BORDER_COLOR;
        self.clear_extension_color_channels(STYLE_COLOR_BORDER);
        self
    }

    #[inline]
    pub fn border_width(mut self, width: f32) -> Self {
        self.style.border_width = Self::sanitize(width).max(0.0);
        self.style_mask |= S_BORDER_WIDTH;
        self
    }

    #[inline]
    pub fn border_color(mut self, color: ColorRgba) -> Self {
        self.style.border_color = color;
        self.style_mask |= S_BORDER_COLOR;
        self.clear_extension_color_channels(STYLE_COLOR_BORDER);
        self
    }

    #[inline]
    pub fn outline(mut self, width: f32, color: ColorRgba) -> Self {
        self.style.outline_width = Self::sanitize(width).max(0.0);
        self.style.outline_color = color;
        self.style_mask |= S_OUTLINE_WIDTH | S_OUTLINE_COLOR;
        self
    }

    #[inline]
    pub fn outline_width(mut self, width: f32) -> Self {
        self.style.outline_width = Self::sanitize(width).max(0.0);
        self.style_mask |= S_OUTLINE_WIDTH;
        self
    }

    #[inline]
    pub fn outline_color(mut self, color: ColorRgba) -> Self {
        self.style.outline_color = color;
        self.style_mask |= S_OUTLINE_COLOR;
        self
    }

    #[inline]
    pub fn outline_offset(mut self, offset: f32) -> Self {
        self.style.outline_offset = Self::sanitize(offset);
        self.style_mask |= S_OUTLINE_OFFSET;
        self
    }

    #[inline]
    pub fn radius(mut self, radius: f32) -> Self {
        self.style.border_radius = Self::sanitize(radius).max(0.0);
        self.style_mask |= S_BORDER_RADIUS;
        self
    }

    #[inline]
    pub fn border_radius(self, radius: f32) -> Self {
        self.radius(radius)
    }

    #[inline]
    pub fn opacity(mut self, opacity: f32) -> Self {
        self.style.opacity = Self::sanitize(opacity).clamp(0.0, 1.0);
        self.style_mask |= S_OPACITY;
        self
    }

    #[inline]
    pub fn font_size(mut self, px: f32) -> Self {
        self.style.font_size = Self::sanitize(px).max(1.0);
        self.style_mask |= S_FONT_SIZE;
        self
    }

    #[inline]
    pub fn z_index(mut self, z: i32) -> Self {
        self.style.z_index = Some(nativeview_abi::ZIndex(z));
        self.style_mask |= S_Z_INDEX;
        self
    }

    #[inline]
    pub fn z_index_auto(mut self) -> Self {
        self.style.z_index = None;
        self.style_mask |= S_Z_INDEX;
        self
    }

    // --- Typography / Shadow / Overflow ---

    #[inline]
    pub fn font_family(mut self, family: impl Into<Cow<'static, str>>) -> Self {
        self.font_family = Some(family.into());
        self
    }

    #[inline]
    pub fn line_height(mut self, lh: Length) -> Self {
        self.line_height = Some(lh);
        self
    }

    #[inline]
    pub fn line_height_px(self, px: f32) -> Self {
        self.line_height(Length::points(Self::sanitize(px).max(0.0)))
    }

    #[inline]
    pub fn line_height_ratio(self, ratio: f32) -> Self {
        self.line_height(Length::percent(Self::sanitize(ratio * 100.0).max(0.0)))
    }

    #[inline]
    pub fn font_weight(mut self, weight: u16) -> Self {
        self.font_weight = Some(weight.clamp(1, 1000));
        self
    }

    #[inline]
    pub fn font_style(mut self, style: FontStyle) -> Self {
        self.font_style = Some(style);
        self
    }

    #[inline]
    pub fn text_align(mut self, align: TextAlign) -> Self {
        self.text_align = Some(align);
        self
    }

    #[inline]
    pub fn white_space(mut self, mode: WhiteSpace) -> Self {
        self.white_space = Some(mode);
        self
    }

    #[inline]
    pub fn overflow_wrap(mut self, wrap: OverflowWrap) -> Self {
        self.overflow_wrap = Some(wrap);
        self
    }

    #[inline]
    pub fn text_decoration(mut self, decoration: TextDecoration) -> Self {
        self.text_decoration = Some(decoration);
        self
    }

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

    #[inline]
    pub fn overflow(mut self, mode: Overflow) -> Self {
        self.overflow = Some((mode, mode));
        self.overflow_axes = OV_BOTH;
        self
    }

    #[inline]
    pub fn overflow_mode(self, mode: Overflow) -> Self {
        self.overflow(mode)
    }

    #[inline]
    pub fn overflow_x(mut self, mode: Overflow) -> Self {
        let (_, y) = self.overflow.unwrap_or((Overflow::Visible, Overflow::Visible));
        self.overflow = Some((mode, y));
        self.overflow_axes |= OV_X;
        self
    }

    #[inline]
    pub fn overflow_y(mut self, mode: Overflow) -> Self {
        let (x, _) = self.overflow.unwrap_or((Overflow::Visible, Overflow::Visible));
        self.overflow = Some((x, mode));
        self.overflow_axes |= OV_Y;
        self
    }

    #[inline]
    pub fn overscroll_behavior(mut self, mode: OverscrollBehavior) -> Self {
        self.overscroll_behavior_x = Some(mode);
        self.overscroll_behavior_y = Some(mode);
        self
    }

    #[inline]
    pub fn overscroll_behavior_x(mut self, mode: OverscrollBehavior) -> Self {
        self.overscroll_behavior_x = Some(mode);
        self
    }

    #[inline]
    pub fn overscroll_behavior_y(mut self, mode: OverscrollBehavior) -> Self {
        self.overscroll_behavior_y = Some(mode);
        self
    }

    #[inline]
    pub fn overflow_anchor(mut self, mode: OverflowAnchor) -> Self {
        self.overflow_anchor = Some(mode);
        self
    }

    // --- Responsive visibility & `@media` style rules ---

    #[inline]
    pub fn show_on(mut self, query: MediaQuery) -> Self {
        self.show_on = Some(query);
        self
    }

    #[inline]
    pub fn at(mut self, query: MediaQuery, patch: impl Into<PendingStylePatch>) -> Self {
        let rules = self.responsive.get_or_insert_with(|| Arc::new(Vec::new()));
        Arc::make_mut(rules).push(PendingResponsiveRule {
            query,
            patch: patch.into(),
        });
        self
    }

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
            query,
            patch: patch.into(),
        });
        self
    }

    #[inline]
    pub fn at_container_with(
        self,
        query: ContainerQuery,
        build: impl FnOnce(PendingStylePatch) -> PendingStylePatch,
    ) -> Self {
        self.at_container(query, build(PendingStylePatch::new()))
    }

    #[inline]
    pub fn on_compact(self, patch: impl Into<PendingStylePatch>) -> Self {
        self.at(MediaQuery::compact(), patch)
    }

    #[inline]
    pub fn on_medium(self, patch: impl Into<PendingStylePatch>) -> Self {
        self.at(MediaQuery::medium(), patch)
    }

    #[inline]
    pub fn on_expanded(self, patch: impl Into<PendingStylePatch>) -> Self {
        self.at(MediaQuery::expanded(), patch)
    }

    // --- Interactive pseudo-state rules & typed pointer cursor ---

    #[inline]
    pub fn cursor(mut self, cursor: CursorKind) -> Self {
        self.cursor = Some(cursor);
        self
    }

    #[inline]
    pub fn capture_mode(mut self, mode: PointerCaptureMode) -> Self {
        self.capture_mode = Some(mode);
        self
    }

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

    #[inline]
    pub fn pointer_events(mut self, mode: PointerEvents) -> Self {
        self.pointer_events = Some(mode);
        self
    }

    #[inline]
    pub fn pointer_events_none(self) -> Self {
        self.pointer_events(PointerEvents::None)
    }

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

    #[inline]
    pub fn on_state_with(
        self,
        state: InteractionState,
        build: impl FnOnce(PendingStylePatch) -> PendingStylePatch,
    ) -> Self {
        self.on_state(state, build(PendingStylePatch::new()))
    }

    #[inline]
    pub fn on_hover(self, patch: impl Into<PendingStylePatch>) -> Self {
        self.on_state(InteractionState::HOVER, patch)
    }

    #[inline]
    pub fn on_hover_with(
        self,
        build: impl FnOnce(PendingStylePatch) -> PendingStylePatch,
    ) -> Self {
        self.on_state_with(InteractionState::HOVER, build)
    }

    #[inline]
    pub fn on_active(self, patch: impl Into<PendingStylePatch>) -> Self {
        self.on_state(InteractionState::ACTIVE, patch)
    }

    #[inline]
    pub fn on_active_with(
        self,
        build: impl FnOnce(PendingStylePatch) -> PendingStylePatch,
    ) -> Self {
        self.on_state_with(InteractionState::ACTIVE, build)
    }

    #[inline]
    pub fn on_focus(self, patch: impl Into<PendingStylePatch>) -> Self {
        self.on_state(InteractionState::FOCUS, patch)
    }

    #[inline]
    pub fn on_focus_with(
        self,
        build: impl FnOnce(PendingStylePatch) -> PendingStylePatch,
    ) -> Self {
        self.on_state_with(InteractionState::FOCUS, build)
    }

    #[inline]
    pub fn on_focus_visible(self, patch: impl Into<PendingStylePatch>) -> Self {
        self.on_state(InteractionState::FOCUS_VISIBLE, patch)
    }

    #[inline]
    pub fn on_focus_visible_with(
        self,
        build: impl FnOnce(PendingStylePatch) -> PendingStylePatch,
    ) -> Self {
        self.on_state_with(InteractionState::FOCUS_VISIBLE, build)
    }

    #[inline]
    pub fn on_disabled(self, patch: impl Into<PendingStylePatch>) -> Self {
        self.on_state(InteractionState::DISABLED, patch)
    }

    #[inline]
    pub fn on_disabled_with(
        self,
        build: impl FnOnce(PendingStylePatch) -> PendingStylePatch,
    ) -> Self {
        self.on_state_with(InteractionState::DISABLED, build)
    }

    #[inline]
    pub fn on_drag_over(self, patch: impl Into<PendingStylePatch>) -> Self {
        self.on_state(InteractionState::DRAG_OVER, patch)
    }

    #[inline]
    pub fn on_drag_over_with(
        self,
        build: impl FnOnce(PendingStylePatch) -> PendingStylePatch,
    ) -> Self {
        self.on_state_with(InteractionState::DRAG_OVER, build)
    }

    #[inline]
    pub fn drag_over(self, patch: impl Into<PendingStylePatch>) -> Self {
        self.on_drag_over(patch)
    }

    #[inline]
    pub fn drag_over_with(
        self,
        build: impl FnOnce(PendingStylePatch) -> PendingStylePatch,
    ) -> Self {
        self.on_drag_over_with(build)
    }
}

#[inline]
pub fn parse_flex_direction(value: &str) -> FlexDirection {
    match value.trim() {
        "row" => FlexDirection::Row,
        "column-reverse" | "columnReverse" => FlexDirection::ColumnReverse,
        "row-reverse" | "rowReverse" => FlexDirection::RowReverse,
        _ => FlexDirection::Column,
    }
}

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
