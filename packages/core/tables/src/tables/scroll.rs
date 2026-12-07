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

const _: () = assert!(Scroll::DESC.defaults.len() == 11);
