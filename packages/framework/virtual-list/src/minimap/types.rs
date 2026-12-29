//! Domain-neutral configuration, marker, preview, and geometry types for the scroll minimap rail.

use crate::layout::{Axis, InlineDirection};

/// Default cross-axis rail thickness in logical pixels.
pub const DEFAULT_RAIL_THICKNESS_PX: f32 = 16.0;
/// Default minimum grab-able thumb extent in logical pixels.
pub const DEFAULT_MIN_THUMB_PX: f32 = 28.0;
/// Default minimum rendered marker tick extent in logical pixels.
pub const DEFAULT_MIN_MARKER_PX: f32 = 2.0;
/// Default maximum number of coalesced marker bands rendered on the rail.
pub const DEFAULT_MAX_MINIMAP_MARKERS: usize = 512;

/// Domain-neutral semantic kind of a [`MinimapMarker`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum MinimapMarkerKind {
    /// General structural landmark or density indicator.
    #[default]
    Landmark,
    /// Section boundary or sticky header marker.
    Section,
    /// Non-active find-in-page search hit.
    FindMatch,
    /// Currently active find-in-page search hit (highest visual & coalescing priority).
    ActiveFindMatch,
    /// Annotated / bookmarked / highlighted region (unread, diff, error, warning).
    Highlight,
    /// Application-defined custom category tag.
    Custom(u16),
}

impl MinimapMarkerKind {
    /// Coalescing priority (`higher` wins when two markers collapse into one rail bin).
    #[inline]
    pub const fn priority(self) -> u8 {
        match self {
            Self::ActiveFindMatch => 5,
            Self::Highlight => 4,
            Self::FindMatch => 3,
            Self::Section => 2,
            Self::Custom(_) => 1,
            Self::Landmark => 0,
        }
    }
}

/// Position of a [`MinimapMarker`] along the scroll axis.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MinimapPosition {
    /// Normalized scroll-content fraction in `0.0..=1.0`.
    Fraction(f32),
    /// Logical item index in `0..item_count`, resolved against the list's `SizeModel` geometry.
    ItemIndex(usize),
}

/// One domain-neutral tick or span marker projected onto a scroll minimap rail.
#[derive(Clone, Debug, PartialEq)]
pub struct MinimapMarker {
    /// Fractional or item-indexed location along the scroll axis.
    pub position: MinimapPosition,
    /// Optional normalized span (`0.0..=1.0`) along the rail (`0.0` renders as a compact tick).
    pub span: f32,
    /// Semantic kind governing priority and default visual styling.
    pub kind: MinimapMarkerKind,
    /// Optional human-readable label surfaced by hover/focus preview and `aria-valuetext`.
    pub label: Option<String>,
}

impl MinimapMarker {
    /// Creates a marker positioned at a normalized scroll fraction in `0.0..=1.0`.
    #[inline]
    pub fn at_fraction(fraction: f32, kind: MinimapMarkerKind) -> Self {
        Self {
            position: MinimapPosition::Fraction(fraction),
            span: 0.0,
            kind,
            label: None,
        }
    }

    /// Creates a marker positioned at a logical list `item_index`.
    #[inline]
    pub fn at_index(item_index: usize, kind: MinimapMarkerKind) -> Self {
        Self {
            position: MinimapPosition::ItemIndex(item_index),
            span: 0.0,
            kind,
            label: None,
        }
    }

    /// Sets the marker's normalized span (`0.0..=1.0`).
    #[inline]
    pub const fn with_span(mut self, span: f32) -> Self {
        self.span = span;
        self
    }

    /// Attaches a human-readable section or landmark label.
    #[inline]
    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }
}

/// Placement policy for a scroll minimap rail relative to its scroll container.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum MinimapPlacement {
    /// Attached to logical `inline-end` (right in LTR, left in RTL; bottom for horizontal rails).
    #[default]
    InlineEnd,
    /// Attached to logical `inline-start` (left in LTR, right in RTL; top for horizontal rails).
    InlineStart,
    /// Participates in normal container flow (no absolute edge insets).
    Standalone,
}

/// Geometry, hit-target, keyboard stepping, and ARIA configuration for [`crate::ScrollMinimap`].
#[derive(Clone, Debug, PartialEq)]
pub struct MinimapConfig {
    /// Primary scroll axis mapped onto the rail (`Axis::Vertical` default or `Axis::Horizontal`).
    pub axis: Axis,
    /// Inline reading direction (`InlineDirection::Ltr` default or `InlineDirection::Rtl`).
    pub direction: InlineDirection,
    /// Logical attachment edge (`MinimapPlacement::InlineEnd` default respects RTL).
    pub placement: MinimapPlacement,
    /// Cross-axis thickness of the rail in logical pixels (default `16.0`).
    pub rail_thickness_px: f32,
    /// Minimum grab-able thumb size along the main axis in logical pixels (default `28.0`),
    /// clamped automatically to `<= rail_length` so the thumb never overflows short rails.
    pub min_thumb_px: f32,
    /// Minimum rendered marker thickness along the main axis in logical pixels (default `2.0`).
    pub min_marker_px: f32,
    /// Maximum number of coalesced marker bands rendered simultaneously (default `512`).
    pub max_rendered_markers: usize,
    /// Fraction of viewport main extent stepped by `ArrowUp`/`ArrowDown` (default `0.15`).
    pub arrow_step_viewport_fraction: f32,
    /// Fraction of viewport main extent stepped by `PageUp`/`PageDown` (default `0.90`).
    pub page_step_viewport_fraction: f32,
    /// Accessible label (`aria-label`, default `"Scroll minimap"`).
    pub aria_label: String,
    /// Optional `aria-controls` IDREF matching the scroll container's `debug_id`.
    pub controls_id: Option<String>,
    /// When `true`, track click-to-jump eases smoothly unless reduced motion is active
    /// (default `false` — immediate click-to-jump).
    pub smooth_jump: bool,
}

impl Default for MinimapConfig {
    fn default() -> Self {
        Self {
            axis: Axis::Vertical,
            direction: InlineDirection::Ltr,
            placement: MinimapPlacement::InlineEnd,
            rail_thickness_px: DEFAULT_RAIL_THICKNESS_PX,
            min_thumb_px: DEFAULT_MIN_THUMB_PX,
            min_marker_px: DEFAULT_MIN_MARKER_PX,
            max_rendered_markers: DEFAULT_MAX_MINIMAP_MARKERS,
            arrow_step_viewport_fraction: 0.15,
            page_step_viewport_fraction: 0.90,
            aria_label: String::from("Scroll minimap"),
            controls_id: None,
            smooth_jump: false,
        }
    }
}

/// Computed thumb geometry along the rail's main axis (guaranteed finite and within rail bounds).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MinimapThumbGeometry {
    /// Distance in logical pixels from the logical start edge of the rail.
    pub offset_px: f32,
    /// Rendered thumb length along the main axis in logical pixels (`<= rail_length`).
    pub size_px: f32,
    /// Available thumb travel range (`rail_length - size_px >= 0.0`).
    pub travel_px: f32,
    /// Normalized scroll progress in `0.0..=1.0`.
    pub progress: f32,
    /// `true` when content overflows the viewport (`max_scroll > 0`).
    pub scrollable: bool,
}

impl MinimapThumbGeometry {
    /// Empty geometry returned for zero-length or non-finite rails.
    pub const EMPTY: Self = Self {
        offset_px: 0.0,
        size_px: 0.0,
        travel_px: 0.0,
        progress: 0.0,
        scrollable: false,
    };
}

/// One coalesced, pixel-projected marker ready for rendering on the minimap rail.
#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedMinimapMarker {
    /// Stable bucket identity key for keyed list reconciliation.
    pub bucket_key: u64,
    /// Logical offset from the rail's start edge in pixels (`0.0..=rail_length`).
    pub offset_px: f32,
    /// Rendered extent along the rail's main axis in pixels (`offset_px + size_px <= rail_length`).
    pub size_px: f32,
    /// Representative normalized fraction in `0.0..=1.0`.
    pub fraction: f32,
    /// Highest-priority [`MinimapMarkerKind`] represented in this bucket.
    pub kind: MinimapMarkerKind,
    /// Number of raw markers coalesced into this rendered band (`>= 1`).
    pub density: u32,
    /// Optional human-readable label carried by the winning marker.
    pub label: Option<String>,
}

/// Snapshot emitted to hover/focus/scrub preview callbacks.
#[derive(Clone, Debug, PartialEq)]
pub struct MinimapPreview {
    /// Normalized rail position (`0.0..=1.0`).
    pub fraction: f32,
    /// Corresponding estimated logical scroll offset in pixels.
    pub offset_px: f64,
    /// Nearest section/landmark/find marker at or before `fraction`, if any.
    pub marker: Option<MinimapMarker>,
}

/// Snapshot passed to custom `aria-valuetext` formatters.
#[derive(Clone, Debug, PartialEq)]
pub struct MinimapAriaState {
    /// Scroll progress percentage (`0.0..=100.0`).
    pub progress_pct: f32,
    /// Current logical scroll offset in pixels.
    pub scroll_offset: f64,
    /// Maximum scrollable offset in pixels.
    pub max_scroll: f64,
    /// Total logical item count in the bound virtual list.
    pub item_count: usize,
    /// Label of the nearest section/landmark marker at or before the current position, if any.
    pub nearest_label: Option<String>,
}
