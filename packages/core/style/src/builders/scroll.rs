//! Overflow, overscroll, scroll-snap, and scroll-padding builders on [`TypedStyle`].

use crate::origins;
use nativeview_tables::tables::{
    Overflow, OverflowAnchor, OverscrollBehavior, ScrollSnapAlign, ScrollSnapAxis, ScrollSnapStop,
    ScrollSnapStrictness,
};

use crate::mask::{OV_BOTH, OV_X, OV_Y};
use crate::TypedStyle;

#[origins(writes)]
impl TypedStyle {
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
}
