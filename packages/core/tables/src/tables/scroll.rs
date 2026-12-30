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

    /// The axes along which a box with this `(overflow_x, overflow_y)` scrolls, or `None` if it does not scroll.
    #[inline]
    pub const fn from_overflow(x: super::Overflow, y: super::Overflow) -> Option<Self> {
        use super::Overflow::{Auto, Scroll};
        match (matches!(x, Scroll | Auto), matches!(y, Scroll | Auto)) {
            (true, true) => Some(Self::Both),
            (true, false) => Some(Self::Horizontal),
            (false, true) => Some(Self::Vertical),
            (false, false) => None,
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

/// Soft-keyboard dismissal policy when a user drags a [`Scroll`] container.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum KeyboardDismissMode {
    /// Keep the software keyboard open when scrolling.
    #[default]
    None = 0,
    /// Dismiss the software keyboard as soon as a user scroll drag begins.
    OnDrag = 1,
    /// Dismiss the software keyboard interactively with the user's scroll drag gesture
    /// (falls back to `OnDrag` on platforms without interactive IME tracking).
    Interactive = 2,
}

/// Active scroll-snap axes for a [`Scroll`] container (CSS `scroll-snap-type` axis component).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum ScrollSnapAxis {
    /// Scroll snapping disabled (`scroll-snap-type: none`).
    #[default]
    None = 0,
    /// Snap along the horizontal axis (`scroll-snap-type: x ...`).
    X = 1,
    /// Snap along the vertical axis (`scroll-snap-type: y ...`).
    Y = 2,
    /// Snap independently along both axes (`scroll-snap-type: both ...`).
    Both = 3,
}

impl ScrollSnapAxis {
    /// Returns `(snap_x, snap_y)` flags.
    #[inline(always)]
    pub const fn axes(self) -> (bool, bool) {
        match self {
            Self::None => (false, false),
            Self::X => (true, false),
            Self::Y => (false, true),
            Self::Both => (true, true),
        }
    }

    /// Returns `true` when snapping is active on at least one axis.
    #[inline(always)]
    pub const fn is_active(self) -> bool {
        !matches!(self, Self::None)
    }
}

/// Strictness policy for a [`Scroll`] container's scroll snapping (CSS `scroll-snap-type`
/// strictness component). Defaults to [`Self::Proximity`] per W3C CSS Scroll Snap and Tailwind v4.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum ScrollSnapStrictness {
    /// Snap only when the resting offset falls within the proximity threshold of a snap position.
    #[default]
    Proximity = 0,
    /// Always settle onto a valid snap position after any scroll gesture.
    Mandatory = 1,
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

nativeview_store::word_newtype! {
    /// Zero-cost `#[repr(transparent)]` child index for [`Scroll::maintain_min_index`].
    pub struct ScrollChildIndex(pub u16);
}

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
    #[witness(crate::usage::MAINTAIN_SCROLL)]
    pub maintain_visible_content_position: bool,
    /// Minimum child index eligible for `maintainVisibleContentPosition` anchoring.
    #[effect(composite)]
    pub maintain_min_index: ScrollChildIndex,
    /// Soft-keyboard dismissal policy when a user drags this scroll container.
    #[effect(composite)]
    pub keyboard_dismiss_mode: KeyboardDismissMode,
    /// Active item-level scroll-snap axes (`None | X | Y | Both`).
    #[effect(composite)]
    pub scroll_snap_axis: ScrollSnapAxis,
    /// Scroll-snap strictness (`Proximity | Mandatory`).
    #[effect(composite)]
    pub scroll_snap_strictness: ScrollSnapStrictness,
    /// Top scroll-snap snapport inset in logical pixels (`scroll-padding-top`).
    #[effect(composite)]
    pub scroll_padding_top: u16,
    /// Right scroll-snap snapport inset in logical pixels (`scroll-padding-right`).
    #[effect(composite)]
    pub scroll_padding_right: u16,
    /// Bottom scroll-snap snapport inset in logical pixels (`scroll-padding-bottom`).
    #[effect(composite)]
    pub scroll_padding_bottom: u16,
    /// Left scroll-snap snapport inset in logical pixels (`scroll-padding-left`).
    #[effect(composite)]
    pub scroll_padding_left: u16,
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
    /// The request with this sequence number is kept while the content is too small for it: the
    /// container follows the content as it grows until the offset is reached, the user scrolls, or
    /// another request is made (`0` = none).
    #[effect(composite)]
    pub requested_scroll_held_seq: u32,
    /// Scroll container fading-edge length in logical pixels (`0.0` = disabled, RN `fadingEdgeLength`).
    #[effect(paint)]
    pub fading_edge_length: f32,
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

/// Resolved per-edge scroll fade lengths in logical pixels for a scroll container viewport.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct FadingEdgeExtents {
    /// Left horizontal fade extent in logical pixels (`0.0` when scrolled to left edge or disabled).
    pub left: f32,
    /// Right horizontal fade extent in logical pixels (`0.0` when scrolled to right edge or disabled).
    pub right: f32,
    /// Top vertical fade extent in logical pixels (`0.0` when scrolled to top edge or disabled).
    pub top: f32,
    /// Bottom vertical fade extent in logical pixels (`0.0` when scrolled to bottom edge or disabled).
    pub bottom: f32,
}

impl FadingEdgeExtents {
    /// Returns `true` when at least one edge has a positive fade length.
    #[inline]
    pub const fn is_active(self) -> bool {
        self.left > 0.0 || self.right > 0.0 || self.top > 0.0 || self.bottom > 0.0
    }
}

/// Computes single-axis `(start_fade_px, end_fade_px)` for scroll `fadingEdgeLength`.
///
/// - Returns `(0.0, 0.0)` when `fading_edge_length <= 0`, non-finite, or content does not overflow.
/// - Leading fade (`start_fade_px`) ramps smoothly from `0.0` at `scroll_offset == 0` up to
///   `min(fading_edge_length, viewport_extent * 0.5)`.
/// - Trailing fade (`end_fade_px`) ramps smoothly down to `0.0` at `scroll_offset == max_scroll`.
#[inline]
pub fn compute_fading_edge_extents(
    scroll_offset: f32,
    content_extent: f32,
    viewport_extent: f32,
    fading_edge_length: f32,
) -> (f32, f32) {
    compute_fading_edge_extents_rtl(
        scroll_offset,
        content_extent,
        viewport_extent,
        fading_edge_length,
        false,
    )
}

/// Direction-aware [`compute_fading_edge_extents`] returning physical `(left_or_top_fade,
/// right_or_bottom_fade)` in logical pixels.
///
/// When `is_rtl == true` (horizontal RTL scrollports where `scroll_offset ∈ [-max_scroll, 0.0]`):
/// - `scroll_offset == 0.0` sits at the right (start) edge -> `right_fade = 0.0`, `left_fade > 0`.
/// - `scroll_offset == -max_scroll` sits at the left (end) edge -> `left_fade = 0.0`, `right_fade > 0`.
#[inline]
pub fn compute_fading_edge_extents_rtl(
    scroll_offset: f32,
    content_extent: f32,
    viewport_extent: f32,
    fading_edge_length: f32,
    is_rtl: bool,
) -> (f32, f32) {
    if !scroll_offset.is_finite()
        || !content_extent.is_finite()
        || !viewport_extent.is_finite()
        || !fading_edge_length.is_finite()
        || viewport_extent <= 0.0
        || fading_edge_length <= 0.0
    {
        return (0.0, 0.0);
    }
    let max_scroll = content_extent - viewport_extent;
    if max_scroll <= 0.5 {
        return (0.0, 0.0);
    }
    let cap = fading_edge_length.min(viewport_extent * 0.5);
    if is_rtl {
        let clamped = scroll_offset.clamp(-max_scroll, 0.0);
        ((max_scroll + clamped).min(cap), (-clamped).min(cap))
    } else {
        let clamped = scroll_offset.clamp(0.0, max_scroll);
        (clamped.min(cap), (max_scroll - clamped).min(cap))
    }
}

/// Converts single-axis `(start_px, end_px)` over `viewport_extent` into normalized 4-stop alpha
/// mask arrays `(positions, alphas)` suitable for Skia `DstIn`, CoreAnimation `CAGradientLayer`,
/// Compose `Brush`, Flutter `ShaderMask`, and CSS `mask-image`.
/// Returns `None` when neither edge is active or `viewport_extent <= 0`.
#[inline]
pub fn fading_edge_mask_stops(
    start_px: f32,
    end_px: f32,
    viewport_extent: f32,
) -> Option<([f32; 4], [f32; 4])> {
    if !viewport_extent.is_finite() || viewport_extent <= 0.0 {
        return None;
    }
    let s = if start_px.is_finite() && start_px > 0.0 {
        (start_px / viewport_extent).clamp(0.0, 0.5)
    } else {
        0.0
    };
    let e = if end_px.is_finite() && end_px > 0.0 {
        (end_px / viewport_extent).clamp(0.0, 0.5)
    } else {
        0.0
    };
    if s <= 0.0 && e <= 0.0 {
        return None;
    }
    let start_alpha = if s > 0.0 { 0.0 } else { 1.0 };
    let end_alpha = if e > 0.0 { 0.0 } else { 1.0 };
    Some(([0.0, s, 1.0 - e, 1.0], [start_alpha, 1.0, 1.0, end_alpha]))
}

const _: () = assert!(Scroll::DESC.defaults.len() == 16);
