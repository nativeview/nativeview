//! Pure, zero-allocation state machine and thumb geometry for [`super::ScrollArea`].

use nativeview_tables::tables::{ScrollAxes, Scrollbars};

/// Scrollbar presentation policy for [`super::ScrollArea`].
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ScrollAreaScrollbar {
    /// Platform-default automatic native scrollbars (`Scrollbars::Auto`).
    Auto = 0,
    /// Always display/reserve native scrollbars (`Scrollbars::Always`).
    Always = 1,
    /// Hide scrollbars visually while keeping scrolling functional (`Scrollbars::Never`).
    Never = 2,
    /// Crisp thin overlay pill thumbs over a transparent track painted outside any
    /// `fading_edge_length` mask: fades on idle, expands on pointer hover/drag, places the
    /// vertical bar on the inline-end edge (left in RTL, right in LTR), and preserves native
    /// touch scrolling without hijacking touch contacts.
    #[default]
    ThinOverlay = 3,
}

impl ScrollAreaScrollbar {
    /// Underlying core [`Scrollbars`] policy written onto the inner scroll viewport node.
    #[inline]
    pub const fn to_core_scrollbars(self) -> Scrollbars {
        match self {
            Self::Auto => Scrollbars::Auto,
            Self::Always => Scrollbars::Always,
            Self::Never | Self::ThinOverlay => Scrollbars::Never,
        }
    }

    /// Returns `true` when custom thin overlay thumbs are rendered as siblings outside the
    /// faded viewport.
    #[inline]
    pub const fn uses_thin_overlay(self) -> bool {
        matches!(self, Self::ThinOverlay)
    }
}

/// Default idle fade-out delay in milliseconds for [`ScrollAreaScrollbar::ThinOverlay`].
pub const DEFAULT_SCROLLBAR_IDLE_MS: u64 = 800;
/// Rest pill thickness in logical pixels for thin overlay thumbs.
pub const THIN_THUMB_REST_PX: f32 = 4.0;
/// Expanded pill thickness in logical pixels on pointer hover or active drag.
pub const THIN_THUMB_HOVER_PX: f32 = 7.0;
/// Transparent pointer hit-strip thickness in logical pixels for comfortable grabbing.
pub const THIN_TRACK_HIT_PX: f32 = 12.0;
/// Minimum pill length in logical pixels along the scroll axis.
pub const THIN_THUMB_MIN_LEN_PX: f32 = 24.0;
/// Edge inset margin in logical pixels between track ends and viewport edges.
pub const THIN_TRACK_INSET_PX: f32 = 3.0;

/// Resolved visual metrics for one thin overlay scrollbar axis (`Copy`, zero heap).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ScrollThumbMetrics {
    /// Whether this axis overflows and should render an overlay thumb.
    pub visible: bool,
    /// Leading offset of the pill along the track in logical pixels.
    pub offset_px: f32,
    /// Length of the pill along the track in logical pixels.
    pub length_px: f32,
    /// Cross-axis thickness of the pill (`4.0` rest, `7.0` hover/drag).
    pub thickness_px: f32,
    /// Resolved pill opacity (`0.0` idle, `0.55` active/container hover, `0.85` track hover, `1.0` drag).
    pub opacity: f32,
    /// Total usable track length in logical pixels (excluding corner gap & end insets).
    pub track_len_px: f32,
}

/// Pure, zero-allocation state machine backing [`super::ScrollArea`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScrollAreaState {
    /// Active scrollbar presentation mode.
    pub mode: ScrollAreaScrollbar,
    /// Permitted scroll axes.
    pub axes: ScrollAxes,
    /// Whether horizontal layout resolves to RTL.
    pub is_rtl: bool,
    /// Current horizontal scroll offset (`[-max_x, 0]` in RTL, `[0, max_x]` in LTR).
    pub scroll_x: f32,
    /// Current vertical scroll offset (`[0, max_y]`).
    pub scroll_y: f32,
    /// Measured viewport width in logical pixels.
    pub viewport_w: f32,
    /// Measured viewport height in logical pixels.
    pub viewport_h: f32,
    /// Measured content width in logical pixels.
    pub content_w: f32,
    /// Measured content height in logical pixels.
    pub content_h: f32,
    /// `true` while a pointer is hovering inside the scroll area.
    pub container_hovered: bool,
    /// `true` while a pointer is hovering over the vertical thumb/track strip.
    pub v_hovered: bool,
    /// `true` while a pointer is hovering over the horizontal thumb/track strip.
    pub h_hovered: bool,
    /// `true` while dragging the vertical thumb.
    pub v_dragging: bool,
    /// `true` while dragging the horizontal thumb.
    pub h_dragging: bool,
    /// `true` while scroll activity is within the idle fade window.
    pub scroll_active: bool,
    /// `true` when the latest interaction came from a coarse touch pointer (read-only indicator).
    pub coarse_touch: bool,
}

impl Default for ScrollAreaState {
    fn default() -> Self {
        Self::new(ScrollAxes::Vertical, ScrollAreaScrollbar::ThinOverlay)
    }
}

impl ScrollAreaState {
    /// Creates a new [`ScrollAreaState`] with the given axes and scrollbar mode.
    #[inline]
    pub const fn new(axes: ScrollAxes, mode: ScrollAreaScrollbar) -> Self {
        Self {
            mode,
            axes,
            is_rtl: false,
            scroll_x: 0.0,
            scroll_y: 0.0,
            viewport_w: 0.0,
            viewport_h: 0.0,
            content_w: 0.0,
            content_h: 0.0,
            container_hovered: false,
            v_hovered: false,
            h_hovered: false,
            v_dragging: false,
            h_dragging: false,
            scroll_active: false,
            coarse_touch: false,
        }
    }

    /// Maximum scrollable horizontal extent (`>= 0.0`).
    #[inline]
    pub fn max_x(&self) -> f32 {
        let (ax, _) = self.axes.allow();
        if ax && self.content_w.is_finite() && self.viewport_w.is_finite() {
            (self.content_w - self.viewport_w).max(0.0)
        } else {
            0.0
        }
    }

    /// Maximum scrollable vertical extent (`>= 0.0`).
    #[inline]
    pub fn max_y(&self) -> f32 {
        let (_, ay) = self.axes.allow();
        if ay && self.content_h.is_finite() && self.viewport_h.is_finite() {
            (self.content_h - self.viewport_h).max(0.0)
        } else {
            0.0
        }
    }

    /// Updates viewport dimensions from `LayoutEvent::Layout`.
    #[inline]
    pub fn set_viewport(&mut self, w: f32, h: f32) {
        if w.is_finite() && w >= 0.0 {
            self.viewport_w = w;
        }
        if h.is_finite() && h >= 0.0 {
            self.viewport_h = h;
        }
    }

    /// Updates scroll offset and content extent from `ScrollEvent::Scroll`.
    #[inline]
    pub fn on_scroll(&mut self, x: f32, y: f32, cw: f32, ch: f32) {
        if x.is_finite() {
            self.scroll_x = x;
        }
        if y.is_finite() {
            self.scroll_y = y;
        }
        if cw.is_finite() && cw > 0.0 {
            self.content_w = cw;
        }
        if ch.is_finite() && ch > 0.0 {
            self.content_h = ch;
        }
        self.scroll_active = true;
    }

    /// Marks scroll activity idle so thin overlay thumbs fade out unless hovered or dragged.
    #[inline]
    pub fn on_idle_timeout(&mut self) {
        self.scroll_active = false;
    }

    /// Returns `true` if a vertical thin overlay thumb should be placed on the left edge (RTL).
    #[inline]
    pub const fn vertical_on_left(&self) -> bool {
        self.is_rtl
    }

    /// Computes the Dynamic-Type-scaled inline-end scrollbar gutter padding (logical px) reserved
    /// when a thin overlay vertical scrollbar is active (`max_y() > 0.5`), preventing overlay
    /// thumbs from occluding trailing text or controls (`0.0` when not vertically scrolling or
    /// when native/hidden scrollbars are used).
    #[inline]
    #[must_use]
    pub fn inline_end_gutter_px(&self, text_scale: f32) -> f32 {
        if !self.mode.uses_thin_overlay() || !self.axes.allow().1 || self.max_y() <= 0.5 {
            return 0.0;
        }
        let scale = if text_scale.is_finite() {
            text_scale.clamp(1.0, 1.5)
        } else {
            1.0
        };
        (THIN_TRACK_HIT_PX * scale).round()
    }

    /// Computes vertical thin overlay thumb metrics.
    pub fn vertical_thumb(&self) -> ScrollThumbMetrics {
        self.axis_thumb(true)
    }

    /// Computes horizontal thin overlay thumb metrics (RTL-aware).
    pub fn horizontal_thumb(&self) -> ScrollThumbMetrics {
        self.axis_thumb(false)
    }

    fn axis_thumb(&self, vertical: bool) -> ScrollThumbMetrics {
        if !self.mode.uses_thin_overlay() {
            return ScrollThumbMetrics::default();
        }
        let max_v = self.max_y();
        let max_h = self.max_x();
        let (view, content, scroll, max, is_rtl_axis, hovered, dragging) = if vertical {
            (
                self.viewport_h,
                self.content_h,
                self.scroll_y,
                max_v,
                false,
                self.v_hovered,
                self.v_dragging,
            )
        } else {
            (
                self.viewport_w,
                self.content_w,
                self.scroll_x,
                max_h,
                self.is_rtl,
                self.h_hovered,
                self.h_dragging,
            )
        };
        if max <= 0.5 || view <= THIN_TRACK_INSET_PX * 2.0 + 4.0 {
            return ScrollThumbMetrics::default();
        }
        let corner_gap = if max_v > 0.5 && max_h > 0.5 {
            THIN_TRACK_HIT_PX
        } else {
            0.0
        };
        let track_len = (view - THIN_TRACK_INSET_PX * 2.0 - corner_gap).max(1.0);
        let length = ((view / content.max(view)) * track_len)
            .clamp(THIN_THUMB_MIN_LEN_PX.min(track_len), track_len);
        let ratio = if is_rtl_axis {
            ((scroll + max) / max).clamp(0.0, 1.0)
        } else {
            (scroll / max).clamp(0.0, 1.0)
        };
        let leading_gap = if is_rtl_axis { corner_gap } else { 0.0 };
        let offset_px = THIN_TRACK_INSET_PX + leading_gap + ratio * (track_len - length);
        let expanded = !self.coarse_touch && (hovered || dragging);
        let thickness_px = if expanded {
            THIN_THUMB_HOVER_PX
        } else {
            THIN_THUMB_REST_PX
        };
        let opacity = if dragging {
            1.0
        } else if hovered && !self.coarse_touch {
            0.85
        } else if self.scroll_active || (self.container_hovered && !self.coarse_touch) {
            0.55
        } else {
            0.0
        };
        ScrollThumbMetrics {
            visible: true,
            offset_px,
            length_px: length,
            thickness_px,
            opacity,
            track_len_px: track_len,
        }
    }

    /// Maps a thumb drag delta (`delta_px`) starting from `start_scroll` into a clamped scroll
    /// offset (`[-max_x, 0]` for RTL horizontal, `[0, max]` otherwise).
    pub fn drag_offset(&self, vertical: bool, start_scroll: f32, delta_px: f32) -> f32 {
        let m = self.axis_thumb(vertical);
        let max = if vertical { self.max_y() } else { self.max_x() };
        if !m.visible || max <= 0.5 || !start_scroll.is_finite() || !delta_px.is_finite() {
            return start_scroll;
        }
        let travel = (m.track_len_px - m.length_px).max(1.0);
        let (lo, hi) = if !vertical && self.is_rtl {
            (-max, 0.0)
        } else {
            (0.0, max)
        };
        (start_scroll + delta_px * (max / travel)).clamp(lo, hi)
    }

    /// Maps a click at `track_pos_px` along the transparent track to a centered scroll offset.
    pub fn track_jump_offset(&self, vertical: bool, track_pos_px: f32) -> f32 {
        let m = self.axis_thumb(vertical);
        let max = if vertical { self.max_y() } else { self.max_x() };
        if !m.visible || max <= 0.5 || !track_pos_px.is_finite() {
            return if vertical {
                self.scroll_y
            } else {
                self.scroll_x
            };
        }
        let travel = (m.track_len_px - m.length_px).max(1.0);
        let leading_gap = if !vertical && self.is_rtl && self.max_y() > 0.5 && self.max_x() > 0.5 {
            THIN_TRACK_HIT_PX
        } else {
            0.0
        };
        let desired_start = (track_pos_px - THIN_TRACK_INSET_PX - leading_gap - 0.5 * m.length_px)
            .clamp(0.0, travel);
        let ratio = (desired_start / travel).clamp(0.0, 1.0);
        if !vertical && self.is_rtl {
            (ratio - 1.0) * max
        } else {
            ratio * max
        }
    }
}
