//! `Scroll` sparse table and its scroll enums.

use nativeview_store::{NvTable, WordEnum};

/// Permitted scroll axes for a [`Scroll`] container.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum ScrollAxes {
    /// Scroll vertically only.
    #[default]
    Vertical = 0,
    /// Scroll horizontally only.
    Horizontal = 1,
    /// Scroll along both horizontal and vertical axes.
    Both = 2,
    /// Disable scrolling on both axes.
    None = 3,
}

impl ScrollAxes {
    /// Returns `(allow_x, allow_y)` permitted scroll axes.
    #[inline]
    pub const fn allow(self) -> (bool, bool) {
        match self {
            Self::Vertical => (false, true),
            Self::Horizontal => (true, false),
            Self::Both => (true, true),
            Self::None => (false, false),
        }
    }

    /// Single-source `(overflow_x, overflow_y)` equivalent of these scroll axes, shared across
    /// layout engines (Taffy, Yoga) and paint/clipping backends.
    #[inline]
    pub const fn to_overflow(self) -> (super::Overflow, super::Overflow) {
        use super::Overflow;
        match self {
            Self::Vertical => (Overflow::Hidden, Overflow::Auto),
            Self::Horizontal => (Overflow::Auto, Overflow::Hidden),
            Self::Both => (Overflow::Auto, Overflow::Auto),
            Self::None => (Overflow::Hidden, Overflow::Hidden),
        }
    }
}

/// Scrollbar visibility policy for a [`Scroll`] container.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum Scrollbars {
    /// Show scrollbars automatically when content overflows (platform default).
    #[default]
    Auto = 0,
    /// Always reserve or display scrollbars.
    Always = 1,
    /// Hide scrollbars visually while keeping scrolling functional.
    Never = 2,
}

/// CSS `overscroll-behavior` per-axis chaining and boundary bounce control.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum OverscrollBehavior {
    /// Default browser/OS scroll chaining and boundary bounce.
    #[default]
    Auto = 0,
    /// Prevent scroll chaining to ancestors while keeping local overscroll effects.
    Contain = 1,
    /// Prevent both scroll chaining and local overscroll bounce/glow effects.
    None = 2,
}

impl OverscrollBehavior {
    /// Parses a CSS `overscroll-behavior` keyword (`"auto"`, `"contain"`, `"none"`).
    pub fn parse(raw: &str) -> Option<Self> {
        let s = raw.trim();
        if s.eq_ignore_ascii_case("auto") {
            Some(Self::Auto)
        } else if s.eq_ignore_ascii_case("contain") {
            Some(Self::Contain)
        } else if s.eq_ignore_ascii_case("none") {
            Some(Self::None)
        } else {
            None
        }
    }
}

/// CSS `overflow-anchor` scroll-anchoring opt-out.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum OverflowAnchor {
    /// Allow scroll anchoring adjustments when content above the viewport changes height.
    #[default]
    Auto = 0,
    /// Disable automatic scroll anchoring on this scroll container.
    None = 1,
}

impl OverflowAnchor {
    /// Parses a CSS `overflow-anchor` keyword (`"auto"`, `"none"`).
    pub fn parse(raw: &str) -> Option<Self> {
        let s = raw.trim();
        if s.eq_ignore_ascii_case("auto") {
            Some(Self::Auto)
        } else if s.eq_ignore_ascii_case("none") {
            Some(Self::None)
        } else {
            None
        }
    }
}

/// Zero-cost `#[repr(transparent)]` child index for [`Scroll::maintain_min_index`].
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct ScrollChildIndex(pub u16);

impl ScrollChildIndex {
    /// Returns the raw child index.
    #[inline(always)]
    pub const fn get(self) -> u16 {
        self.0
    }

    /// Returns the child index as `usize`.
    #[inline(always)]
    pub const fn as_usize(self) -> usize {
        self.0 as usize
    }
}

impl From<u16> for ScrollChildIndex {
    #[inline(always)]
    fn from(v: u16) -> Self {
        Self(v)
    }
}

impl nativeview_store::WordValue for ScrollChildIndex {
    const BITS: u8 = 16;
    const KIND: nativeview_abi::table::FieldKind = nativeview_abi::table::FieldKind::U32;
    #[inline(always)]
    fn to_bits(self) -> u32 {
        u32::from(self.0)
    }
    #[inline(always)]
    fn from_bits(bits: u32) -> Self {
        Self(bits as u16)
    }
}

/// Configuration for [`Scroll`]'s `maintainVisibleContentPosition` pre-paint scroll-anchor
/// preservation.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct MaintainVisibleContentPosition {
    /// Minimum child index eligible to serve as the scroll anchor (e.g. `1` skips a leading
    /// header or pull-to-refresh slot at index `0`).
    pub min_index_for_visible: u16,
    /// Optional leading-edge threshold in logical pixels: when the pre-update scroll offset is
    /// `<= threshold` and content shifts forward (e.g. prepended items), keep or snap scroll to
    /// `0.0` instead of drifting away from the leading edge.
    pub autoscroll_to_top_threshold: Option<f32>,
}

impl MaintainVisibleContentPosition {
    /// Creates a configuration with the given `min_index_for_visible` and no autoscroll threshold.
    #[inline]
    pub const fn new(min_index_for_visible: u16) -> Self {
        Self {
            min_index_for_visible,
            autoscroll_to_top_threshold: None,
        }
    }

    /// Sets `autoscroll_to_top_threshold` in logical pixels.
    #[inline]
    pub const fn autoscroll_to_top_threshold(mut self, threshold_px: f32) -> Self {
        self.autoscroll_to_top_threshold = Some(threshold_px);
        self
    }
}

/// Scroll container configuration and virtualization hints.
/// Presence replaces `ComponentKind::ScrollView`.
#[derive(NvTable)]
#[nv_table(
    name = "nv.scroll",
    storage = "sparse",
    flags = "publish",
    events = nativeview_abi::ScrollEvent
)]
pub struct Scroll {
    /// Axes along which user scrolling is enabled.
    #[effect(realize, layout, composite)]
    pub axes: ScrollAxes,
    /// Scrollbar visibility policy.
    #[effect(paint)]
    pub scrollbars: Scrollbars,
    /// Horizontal overscroll chaining/bounce policy.
    #[effect(paint)]
    pub overscroll_behavior_x: OverscrollBehavior,
    /// Vertical overscroll chaining/bounce policy.
    #[effect(paint)]
    pub overscroll_behavior_y: OverscrollBehavior,
    /// Scroll-anchoring policy (`overflow-anchor`).
    #[effect(paint)]
    pub overflow_anchor: OverflowAnchor,
    /// Whether scrolling snaps page-by-page.
    #[effect(composite)]
    pub paging: bool,
    /// Whether elastic boundary overscroll bounce is enabled.
    #[effect(composite)]
    pub bounce: bool,
    /// Enables synchronous pre-paint `maintainVisibleContentPosition` anchor preservation.
    #[effect(composite)]
    pub maintain_visible_content_position: bool,
    /// Minimum child index eligible for `maintainVisibleContentPosition` anchoring.
    #[effect(composite)]
    pub maintain_min_index: ScrollChildIndex,
    /// Optional leading-edge threshold in px for `maintainVisibleContentPosition` auto-pin to 0.
    #[effect(composite)]
    pub autoscroll_to_top_threshold: Option<f32>,
    /// Optional virtualized top spacer offset in px (`None` = none).
    #[effect(layout, composite)]
    pub virtual_top_spacer: Option<f32>,
    /// Optional virtualized total content width in px (`None` = derived).
    #[effect(layout, composite)]
    pub virtual_total_width: Option<f32>,
    /// Optional virtualized total content height in px (`None` = derived).
    #[effect(layout, composite)]
    pub virtual_total_height: Option<f32>,
    /// Optional programmatic scroll-Y target (`None` = unchanged).
    #[effect(composite)]
    pub requested_scroll_y: Option<f32>,
    /// Optional programmatic scroll-X target (`None` = unchanged).
    #[effect(composite)]
    pub requested_scroll_x: Option<f32>,
    /// Monotonic sequence number for programmatic scroll sync (`0` = no request; incrementing
    /// applies `(requested_scroll_x, requested_scroll_y)` exactly once, including repeat jumps).
    #[effect(composite)]
    pub requested_scroll_seq: u32,
}

impl ScrollRef<'_> {
    /// Returns the active [`MaintainVisibleContentPosition`] configuration, or `None` if disabled.
    #[inline]
    pub fn maintain_visible_content_position_config(&self) -> Option<MaintainVisibleContentPosition> {
        self.maintain_visible_content_position().then(|| MaintainVisibleContentPosition {
            min_index_for_visible: self.maintain_min_index().get(),
            autoscroll_to_top_threshold: self.autoscroll_to_top_threshold(),
        })
    }
}

impl ScrollMut<'_> {
    /// Configures or disables [`MaintainVisibleContentPosition`] in one call.
    #[inline]
    pub fn set_maintain_visible_content_position(
        self,
        config: Option<MaintainVisibleContentPosition>,
    ) -> Self {
        match config {
            Some(cfg) => {
                let threshold = cfg
                    .autoscroll_to_top_threshold
                    .filter(|v| v.is_finite() && *v >= 0.0);
                self.maintain_visible_content_position(true)
                    .maintain_min_index(ScrollChildIndex(cfg.min_index_for_visible))
                    .autoscroll_to_top_threshold(threshold)
            }
            None => self
                .maintain_visible_content_position(false)
                .maintain_min_index(ScrollChildIndex(0))
                .autoscroll_to_top_threshold(None),
        }
    }
}

const _: () = assert!(Scroll::DESC.defaults.len() == 12);
