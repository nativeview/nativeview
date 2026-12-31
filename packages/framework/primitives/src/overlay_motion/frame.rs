//! Lifecycle phases, motion configuration presets, evaluated transform/opacity frames, and
//! RTL-aware placement/origin math for [`super::OverlayMotionState`].

use nativeview_tables::tables::Side;

use super::AdaptiveDurationSpec;
use crate::positioning::{Alignment, Placement};

/// Lifecycle phase of an animated floating overlay.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum OverlayMotionPhase {
    /// Fully closed and unmounted.
    #[default]
    Closed,
    /// Animating from `0.0` toward `1.0`.
    Entering,
    /// Fully open and settled at `1.0`.
    Open,
    /// Animating from current progress toward `0.0` while remaining mounted.
    Exiting,
}

/// Tuning parameters for [`super::OverlayMotionState`] enter/exit transitions.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OverlayMotionConfig {
    /// Nominal enter duration in milliseconds (default `150.0`).
    pub enter_ms: f32,
    /// Nominal exit duration in milliseconds (default `110.0`).
    pub exit_ms: f32,
    /// Starting scale at `progress == 0.0` (default `0.96`).
    pub initial_scale: f32,
    /// Starting directional offset toward the trigger in logical px (default `4.0`).
    pub offset_px: f32,
    /// Burst window in ms: repeated transitions inside this window shorten or skip motion.
    pub rapid_window_ms: f64,
    /// Optional size- and distance-aware adaptive duration specification (`None` = fixed `enter_ms`
    /// / `exit_ms`, or inherits [`super::provide_overlay_motion_adaptive`] in reactive hooks).
    pub adaptive: Option<AdaptiveDurationSpec>,
}

impl Default for OverlayMotionConfig {
    #[inline]
    fn default() -> Self {
        Self::STANDARD
    }
}

impl OverlayMotionConfig {
    /// Standard popover / menu / hover-card motion (`150ms` enter, `110ms` exit, `0.96` scale).
    pub const STANDARD: Self = Self {
        enter_ms: 150.0,
        exit_ms: 110.0,
        initial_scale: 0.96,
        offset_px: 4.0,
        rapid_window_ms: 260.0,
        adaptive: None,
    };

    /// Snappier tooltip motion (`120ms` enter, `90ms` exit, `0.97` scale, `3px` offset).
    pub const TOOLTIP: Self = Self {
        enter_ms: 120.0,
        exit_ms: 90.0,
        initial_scale: 0.97,
        offset_px: 3.0,
        rapid_window_ms: 260.0,
        adaptive: None,
    };

    /// Standard overlay motion with size- and distance-aware adaptive durations
    /// ([`AdaptiveDurationSpec::OVERLAY`]).
    pub const ADAPTIVE_STANDARD: Self = Self::STANDARD.with_adaptive(AdaptiveDurationSpec::OVERLAY);

    /// Tooltip motion with size- and distance-aware adaptive durations
    /// ([`AdaptiveDurationSpec::OVERLAY`]).
    pub const ADAPTIVE_TOOLTIP: Self = Self::TOOLTIP.with_adaptive(AdaptiveDurationSpec::OVERLAY);

    /// Opts into size- and distance-aware adaptive durations with `spec`.
    #[inline]
    pub const fn with_adaptive(mut self, spec: AdaptiveDurationSpec) -> Self {
        self.adaptive = Some(spec);
        self
    }

    /// Clears any per-config adaptive duration specification.
    #[inline]
    pub const fn without_adaptive(mut self) -> Self {
        self.adaptive = None;
        self
    }
}

/// Resolved transform & opacity frame for one overlay animation sample.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OverlayMotionFrame {
    /// Linear normalized progress in `0.0..=1.0`.
    pub progress: f32,
    /// Effective opacity in `0.0..=1.0`.
    pub opacity: f32,
    /// Uniform scale factor (`1.0` when settled or under reduced motion).
    pub scale: f32,
    /// Horizontal translation in logical px (`0.0` when settled or under reduced motion).
    pub translate_x: f32,
    /// Vertical translation in logical px (`0.0` when settled or under reduced motion).
    pub translate_y: f32,
    /// Normalized `transform-origin` X (`0.0..=1.0`) anchored toward the trigger.
    pub origin_x: f32,
    /// Normalized `transform-origin` Y (`0.0..=1.0`) anchored toward the trigger.
    pub origin_y: f32,
    /// Whether the overlay surface should remain mounted in the scene.
    pub mounted: bool,
    /// Current lifecycle phase.
    pub phase: OverlayMotionPhase,
}

/// Resolves logical `Placement` into physical `(Side, Alignment)` accounting for RTL mirroring.
#[inline]
pub const fn resolve_physical_placement(placement: Placement, rtl: bool) -> (Side, Alignment) {
    let side = placement.side();
    let align = placement.alignment();
    if !rtl {
        return (side, align);
    }
    match side {
        Side::Top | Side::Bottom => (side, align.opposite()),
        Side::Left => (Side::Right, align),
        Side::Right => (Side::Left, align),
    }
}

/// Computes normalized `transform-origin` `(ox, oy)` in `0.0..=1.0` anchored directly toward the
/// overlay's trigger for `placement` and layout direction `rtl`.
#[inline]
pub const fn overlay_transform_origin(placement: Placement, rtl: bool) -> (f32, f32) {
    let (side, align) = resolve_physical_placement(placement, rtl);
    let align_coord = match align {
        Alignment::Start => 0.0,
        Alignment::Center => 0.5,
        Alignment::End => 1.0,
    };
    match side {
        Side::Top => (align_coord, 1.0),
        Side::Bottom => (align_coord, 0.0),
        Side::Left => (1.0, align_coord),
        Side::Right => (0.0, align_coord),
    }
}

/// Computes subtle initial `(tx, ty)` offset pulling an entering/exiting overlay toward its
/// trigger along `placement`'s primary axis (honoring RTL).
#[inline]
pub const fn overlay_entry_offset(placement: Placement, rtl: bool, distance_px: f32) -> (f32, f32) {
    let (side, _) = resolve_physical_placement(placement, rtl);
    crate::overlay::side_inward_offset(side, distance_px)
}
