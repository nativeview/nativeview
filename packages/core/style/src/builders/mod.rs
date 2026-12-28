//! Visual, typography, responsive, container, and interaction-state builders on [`TypedStyle`].
//!
//! `state_rules`, `responsive`, and `container_rules` are stored as `Option<Arc<Vec<...>>>` and
//! updated via `Arc::make_mut`, giving zero allocations when empty, zero extra `Arc` allocations
//! during builder chaining (`.on_hover_with(...).on_active_with(...)`), and zero-alloc `Arc::clone`
//! on reactive toggles.

pub(crate) mod borders;
mod state;

use crate::origins;
use std::borrow::Cow;
use std::sync::Arc;

use nativeview_abi::ColorRgba;
use nativeview_store::{Length, SemanticColorSlot};
use nativeview_tables::container::ContainerQuery;
use nativeview_tables::media::MediaQuery;
use nativeview_tables::tables::{
    BoxShadow, FontStyle, Isolation, Overflow, OverflowAnchor, OverflowWrap, OverscrollBehavior,
    ScrollSnapAlign, ScrollSnapAxis, ScrollSnapStop,
    ScrollSnapStrictness, TextAlign, TextDecoration, TextTransform,
    UserSelect, Visibility, WhiteSpace,
};

use crate::ext::{STYLE_COLOR_BG, STYLE_COLOR_BORDER, STYLE_COLOR_TEXT};
use crate::mask::{
    OV_BOTH, OV_X, OV_Y, S_BG, S_BORDER_COLOR, S_BORDER_RADIUS, S_BORDER_WIDTH,
    S_CORNER_RADIUS_MODE, S_FONT_SIZE, S_OPACITY, S_OUTLINE_COLOR, S_OUTLINE_OFFSET,
    S_OUTLINE_WIDTH, S_TEXT_COLOR, S_Z_INDEX,
};
use crate::pending_patch::PendingStylePatch;
use nativeview_tables::rules::RulePredicate;
use crate::TypedStyle;

#[origins(writes)]
impl TypedStyle {
    // --- Visual style ---

    /// Sets background fill color (`Visual::background`).
    #[inline]
    pub fn bg(mut self, color: ColorRgba) -> Self {
        self.style.background = color;
        self.style_mask |= S_BG;
        self.semantic_colors.background = SemanticColorSlot::NONE;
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
        self.semantic_colors.text_color = SemanticColorSlot::NONE;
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
        self.semantic_colors.border_color = SemanticColorSlot::NONE;
        self.clear_extension_color_channels(STYLE_COLOR_BORDER);
        if self.extra.as_deref().is_some_and(|e| e.box_borders.is_some())
            && let Some(ref mut bb) = self.extra_mut().box_borders
        {
            bb.clear_side_widths();
            bb.clear_side_colors();
        }
        self
    }

    /// Sets `border-width` in logical points.
    #[inline]
    pub fn border_width(mut self, width: f32) -> Self {
        self.style.border_width = Self::sanitize(width).max(0.0);
        self.style_mask |= S_BORDER_WIDTH;
        if self.extra.as_deref().is_some_and(|e| e.box_borders.is_some())
            && let Some(ref mut bb) = self.extra_mut().box_borders
        {
            bb.clear_side_widths();
        }
        self
    }

    /// Sets `border-color`.
    #[inline]
    pub fn border_color(mut self, color: ColorRgba) -> Self {
        self.style.border_color = color;
        self.style_mask |= S_BORDER_COLOR;
        self.semantic_colors.border_color = SemanticColorSlot::NONE;
        self.clear_extension_color_channels(STYLE_COLOR_BORDER);
        if self.extra.as_deref().is_some_and(|e| e.box_borders.is_some())
            && let Some(ref mut bb) = self.extra_mut().box_borders
        {
            bb.clear_side_colors();
        }
        self
    }

    /// Sets both `outline-width` (points) and `outline-color`.
    #[inline]
    pub fn outline(mut self, width: f32, color: ColorRgba) -> Self {
        self.style.outline_width = Self::sanitize(width).max(0.0);
        self.style.outline_color = color;
        self.style_mask |= S_OUTLINE_WIDTH | S_OUTLINE_COLOR;
        self.semantic_colors.outline_color = SemanticColorSlot::NONE;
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
        self.semantic_colors.outline_color = SemanticColorSlot::NONE;
        self
    }

    /// Sets `outline-offset` in logical points.
    #[inline]
    pub fn outline_offset(mut self, offset: f32) -> Self {
        self.style.outline_offset = Self::sanitize(offset);
        self.style_mask |= S_OUTLINE_OFFSET;
        self
    }

    /// Sets uniform `border-radius` in logical points (also updating any rect `border_shape`
    /// corners while preserving their [`crate::CornerKind`] and resetting concentric mode).
    pub fn radius(mut self, radius: f32) -> Self {
        let r = Self::sanitize(radius).max(0.0);
        self.style.border_radius = r;
        self.style.corner_radius_mode = nativeview_tables::tables::CornerRadiusMode::Explicit;
        self.style_mask |= S_BORDER_RADIUS | S_CORNER_RADIUS_MODE;
        if self
            .extra
            .as_deref()
            .is_some_and(|e| matches!(e.border_shape, Some(crate::BoxShape::Rect { .. })))
            && let Some(crate::BoxShape::Rect { ref mut corners }) = self.extra_mut().border_shape
        {
            for c in corners.iter_mut() {
                c.radius = crate::DimCoord::px(r);
            }
        }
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
    pub fn font_family(mut self, family: impl Into<Cow<'static, str>>) -> Self {
        self.extra_mut().font_family = Some(family.into());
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

    /// Sets `text-transform` (`None`, `Uppercase`, `Lowercase`, or `Capitalize`).
    #[inline]
    pub fn text_transform(mut self, transform: TextTransform) -> Self {
        self.text_transform = Some(transform);
        self
    }

    /// Sets `user-select` text selection mode.
    #[inline]
    pub fn user_select(mut self, mode: UserSelect) -> Self {
        self.user_select = Some(mode);
        self
    }

    /// Sets the node's shadows (`[]` / `None` explicitly clears any previous shadows).
    pub fn box_shadows(mut self, shadows: impl IntoIterator<Item = BoxShadow>) -> Self {
        let mut iter = shadows.into_iter();
        let Some(first) = iter.next() else {
            // Clearing shadows is part of every full-surface style (`SurfaceStyleExt::surface`),
            // so it must stay allocation-free: a style without other cold properties shares one
            // process-wide extra holding only the cleared list (copy-on-write via `extra_mut`).
            static EMPTY: std::sync::LazyLock<Arc<[BoxShadow]>> =
                std::sync::LazyLock::new(|| Arc::from([]));
            static CLEARED: std::sync::LazyLock<Arc<crate::TypedStyleExtra>> =
                std::sync::LazyLock::new(|| {
                    Arc::new(crate::TypedStyleExtra {
                        box_shadows: Some(Arc::clone(&EMPTY)),
                        ..crate::TypedStyleExtra::default()
                    })
                });
            match self.extra.as_deref() {
                None => self.extra = Some(Arc::clone(&CLEARED)),
                Some(e) if e.box_shadows.as_deref().is_some_and(<[BoxShadow]>::is_empty) => {}
                Some(_) => self.extra_mut().box_shadows = Some(Arc::clone(&EMPTY)),
            }
            return self;
        };
        nativeview_tables::usage::BOX_SHADOWS.mark();
        self.extra_mut().box_shadows =
            Some(core::iter::once(first).chain(iter).collect::<Arc<[BoxShadow]>>());
        self
    }

    /// Sets the node's shadows from a pre-shared `Arc<[BoxShadow]>` with zero heap allocations.
    pub fn box_shadows_arc(mut self, shadows: Arc<[BoxShadow]>) -> Self {
        nativeview_tables::usage::BOX_SHADOWS.mark();
        self.extra_mut().box_shadows = Some(shadows);
        self
    }

    /// Sets inherited CSS `visibility` (`Visible`, `Hidden`, `Inherit`).
    #[inline]
    pub fn visibility(mut self, visibility: Visibility) -> Self {
        self.visibility = Some(visibility);
        self
    }

    /// Sets CSS `isolation` stacking context policy (`Auto`, `Isolate`).
    pub fn isolation(mut self, isolation: Isolation) -> Self {
        self.extra_mut().isolation = Some(isolation);
        self
    }

    /// Sets CSS `mix-blend-mode` compositing mode (`BlendMode`).
    pub fn mix_blend_mode(mut self, mode: nativeview_tables::tables::BlendMode) -> Self {
        self.extra_mut().mix_blend_mode = Some(mode);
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
    pub fn overscroll_behavior(mut self, mode: OverscrollBehavior) -> Self {
        <nativeview_tables::tables::Scroll as nativeview_store::NvTable>::mark_written();
        let ex = self.extra_mut();
        ex.overscroll_behavior_x = Some(mode);
        ex.overscroll_behavior_y = Some(mode);
        self
    }

    /// Sets `overscroll-behavior-x`.
    pub fn overscroll_behavior_x(mut self, mode: OverscrollBehavior) -> Self {
        <nativeview_tables::tables::Scroll as nativeview_store::NvTable>::mark_written();
        self.extra_mut().overscroll_behavior_x = Some(mode);
        self
    }

    /// Sets `overscroll-behavior-y`.
    pub fn overscroll_behavior_y(mut self, mode: OverscrollBehavior) -> Self {
        <nativeview_tables::tables::Scroll as nativeview_store::NvTable>::mark_written();
        self.extra_mut().overscroll_behavior_y = Some(mode);
        self
    }

    /// Sets `overflow-anchor`.
    pub fn overflow_anchor(mut self, mode: OverflowAnchor) -> Self {
        <nativeview_tables::tables::Scroll as nativeview_store::NvTable>::mark_written();
        self.extra_mut().overflow_anchor = Some(mode);
        self
    }

    /// Sets `Scroll::scroll_snap_axis` (`None`, `X`, `Y`, `Both`).
    pub fn scroll_snap_axis(mut self, axis: ScrollSnapAxis) -> Self {
        <nativeview_tables::tables::Scroll as nativeview_store::NvTable>::mark_written();
        self.extra_mut().scroll_snap_axis = Some(axis);
        self
    }

    /// Disables item-level scroll snapping (`scroll-snap-type: none`).
    pub fn scroll_snap_none(self) -> Self {
        self.scroll_snap_axis(ScrollSnapAxis::None)
    }

    /// Enables horizontal item-level scroll snapping (`scroll-snap-type: x ...`).
    pub fn scroll_snap_x(self) -> Self {
        self.scroll_snap_axis(ScrollSnapAxis::X)
    }

    /// Enables vertical item-level scroll snapping (`scroll-snap-type: y ...`).
    pub fn scroll_snap_y(self) -> Self {
        self.scroll_snap_axis(ScrollSnapAxis::Y)
    }

    /// Enables dual-axis item-level scroll snapping (`scroll-snap-type: both ...`).
    pub fn scroll_snap_both(self) -> Self {
        self.scroll_snap_axis(ScrollSnapAxis::Both)
    }

    /// Sets `Scroll::scroll_snap_strictness` (`Proximity` or `Mandatory`).
    pub fn scroll_snap_strictness(mut self, strictness: ScrollSnapStrictness) -> Self {
        <nativeview_tables::tables::Scroll as nativeview_store::NvTable>::mark_written();
        self.extra_mut().scroll_snap_strictness = Some(strictness);
        self
    }

    /// Sets scroll-snap strictness to `Mandatory`.
    pub fn scroll_snap_mandatory(self) -> Self {
        self.scroll_snap_strictness(ScrollSnapStrictness::Mandatory)
    }

    /// Sets scroll-snap strictness to `Proximity`.
    pub fn scroll_snap_proximity(self) -> Self {
        self.scroll_snap_strictness(ScrollSnapStrictness::Proximity)
    }

    #[inline]
    fn sanitize_scroll_pad(px: f32) -> u16 {
        Self::sanitize(px).clamp(0.0, u16::MAX as f32).round() as u16
    }

    /// Sets uniform scroll padding on all four edges (`scroll-padding`).
    pub fn scroll_padding(mut self, px: f32) -> Self {
        <nativeview_tables::tables::Scroll as nativeview_store::NvTable>::mark_written();
        let v = Self::sanitize_scroll_pad(px);
        let ex = self.extra_mut();
        ex.scroll_padding_top = Some(v);
        ex.scroll_padding_right = Some(v);
        ex.scroll_padding_bottom = Some(v);
        ex.scroll_padding_left = Some(v);
        self
    }

    /// Sets horizontal scroll padding (`scroll-padding-left` and `scroll-padding-right`).
    pub fn scroll_padding_x(mut self, px: f32) -> Self {
        <nativeview_tables::tables::Scroll as nativeview_store::NvTable>::mark_written();
        let v = Self::sanitize_scroll_pad(px);
        let ex = self.extra_mut();
        ex.scroll_padding_left = Some(v);
        ex.scroll_padding_right = Some(v);
        self
    }

    /// Sets vertical scroll padding (`scroll-padding-top` and `scroll-padding-bottom`).
    pub fn scroll_padding_y(mut self, px: f32) -> Self {
        <nativeview_tables::tables::Scroll as nativeview_store::NvTable>::mark_written();
        let v = Self::sanitize_scroll_pad(px);
        let ex = self.extra_mut();
        ex.scroll_padding_top = Some(v);
        ex.scroll_padding_bottom = Some(v);
        self
    }

    /// Sets `scroll-padding-top` in logical pixels.
    pub fn scroll_padding_top(mut self, px: f32) -> Self {
        <nativeview_tables::tables::Scroll as nativeview_store::NvTable>::mark_written();
        self.extra_mut().scroll_padding_top = Some(Self::sanitize_scroll_pad(px));
        self
    }

    /// Sets `scroll-padding-right` in logical pixels.
    pub fn scroll_padding_right(mut self, px: f32) -> Self {
        <nativeview_tables::tables::Scroll as nativeview_store::NvTable>::mark_written();
        self.extra_mut().scroll_padding_right = Some(Self::sanitize_scroll_pad(px));
        self
    }

    /// Sets `scroll-padding-bottom` in logical pixels.
    pub fn scroll_padding_bottom(mut self, px: f32) -> Self {
        <nativeview_tables::tables::Scroll as nativeview_store::NvTable>::mark_written();
        self.extra_mut().scroll_padding_bottom = Some(Self::sanitize_scroll_pad(px));
        self
    }

    /// Sets `scroll-padding-left` in logical pixels.
    pub fn scroll_padding_left(mut self, px: f32) -> Self {
        <nativeview_tables::tables::Scroll as nativeview_store::NvTable>::mark_written();
        self.extra_mut().scroll_padding_left = Some(Self::sanitize_scroll_pad(px));
        self
    }

    /// Sets child `Layout::scroll_snap_align`.
    pub fn scroll_snap_align(mut self, align: ScrollSnapAlign) -> Self {
        self.extra_mut().scroll_snap_align = Some(align);
        self
    }

    /// Sets child `scroll-snap-align: start`.
    pub fn snap_start(self) -> Self {
        self.scroll_snap_align(ScrollSnapAlign::Start)
    }

    /// Sets child `scroll-snap-align: center`.
    pub fn snap_center(self) -> Self {
        self.scroll_snap_align(ScrollSnapAlign::Center)
    }

    /// Sets child `scroll-snap-align: end`.
    pub fn snap_end(self) -> Self {
        self.scroll_snap_align(ScrollSnapAlign::End)
    }

    /// Sets child `scroll-snap-align: none`.
    pub fn snap_align_none(self) -> Self {
        self.scroll_snap_align(ScrollSnapAlign::None)
    }

    /// Sets child `Layout::scroll_snap_stop`.
    pub fn scroll_snap_stop(mut self, stop: ScrollSnapStop) -> Self {
        self.extra_mut().scroll_snap_stop = Some(stop);
        self
    }

    /// Sets child `scroll-snap-stop: always`.
    pub fn snap_always(self) -> Self {
        self.scroll_snap_stop(ScrollSnapStop::Always)
    }

    /// Sets child `scroll-snap-stop: normal`.
    pub fn snap_normal(self) -> Self {
        self.scroll_snap_stop(ScrollSnapStop::Normal)
    }

    // --- Responsive visibility & `@media` style rules ---

    /// Shows this node only while `query` matches.
    pub fn show_on(mut self, query: MediaQuery) -> Self {
        nativeview_tables::usage::SHOW_ON.mark();
        self.extra_mut().show_on = Some(query);
        self
    }

    /// Attaches a `@media` style rule applied while `query` matches.
    pub fn at(self, query: MediaQuery, patch: impl Into<PendingStylePatch>) -> Self {
        self.when(RulePredicate::media(query), patch)
    }

    /// Fluent builder variant of [`Self::at`].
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
    pub fn at_container(
        self,
        query: ContainerQuery,
        patch: impl Into<PendingStylePatch>,
    ) -> Self {
        self.when(RulePredicate::container(query), patch)
    }

    /// Fluent builder variant of [`Self::at_container`].
    pub fn at_container_with(
        self,
        query: ContainerQuery,
        build: impl FnOnce(PendingStylePatch) -> PendingStylePatch,
    ) -> Self {
        self.at_container(query, build(PendingStylePatch::new()))
    }

    /// Applies `patch` while the nearest ancestor query container whose `container-name` equals
    /// `name` matches `query` (`@container <name> (...)`).
    pub fn at_named_container(
        self,
        name: impl Into<Arc<str>>,
        query: ContainerQuery,
        patch: impl Into<PendingStylePatch>,
    ) -> Self {
        self.when(RulePredicate::named_container(name, query), patch)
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
}

pub use state::{parse_flex_align, parse_flex_direction, parse_flex_justify};
