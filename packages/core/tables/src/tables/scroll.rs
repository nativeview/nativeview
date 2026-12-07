//! `Scroll` sparse table and its scroll enums.

use nativeview_store::{NvTable, WordEnum};

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum ScrollAxes {
    #[default]
    Vertical = 0,
    Horizontal = 1,
    Both = 2,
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

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum Scrollbars {
    #[default]
    Auto = 0,
    Always = 1,
    Never = 2,
}

/// CSS `overscroll-behavior` per-axis chaining and boundary bounce control.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum OverscrollBehavior {
    #[default]
    Auto = 0,
    Contain = 1,
    None = 2,
}

impl OverscrollBehavior {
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
    #[default]
    Auto = 0,
    None = 1,
}

impl OverflowAnchor {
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
    #[effect(realize, layout, composite)]
    pub axes: ScrollAxes,
    #[effect(paint)]
    pub scrollbars: Scrollbars,
    #[effect(paint)]
    pub overscroll_behavior_x: OverscrollBehavior,
    #[effect(paint)]
    pub overscroll_behavior_y: OverscrollBehavior,
    #[effect(paint)]
    pub overflow_anchor: OverflowAnchor,
    #[effect(composite)]
    pub paging: bool,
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
