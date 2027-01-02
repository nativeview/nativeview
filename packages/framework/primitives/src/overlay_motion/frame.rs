//! Lifecycle phases, motion configuration presets, evaluated transform/opacity frames, and
//! RTL-aware placement/origin math for [`super::OverlayMotionState`].

use nativeview_style::TypedStyle;
use nativeview_tables::tables::{Interaction, PointerEvents, Side, Transform, Visual};

use super::{AdaptiveDurationSpec, OffsetBlend, OverlayMotionState};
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

/// Controls how [`OverlayMotionConfig`] resolves size- and distance-aware adaptive durations.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum AdaptiveDurationMode {
    /// Inherits the nearest enclosing [`super::provide_overlay_motion_adaptive`] ambient spec
    /// (default for [`OverlayMotionConfig::STANDARD`] and [`OverlayMotionConfig::TOOLTIP`]);
    /// uses fixed `enter_ms` / `exit_ms` when no ambient spec is provided.
    #[default]
    Inherit,
    /// Explicitly pins this overlay to its fixed `enter_ms` / `exit_ms`, ignoring any ambient
    /// [`super::provide_overlay_motion_adaptive`] provider.
    Fixed,
    /// Explicitly applies `spec`, overriding any ambient [`super::provide_overlay_motion_adaptive`]
    /// provider.
    Spec(AdaptiveDurationSpec),
}

impl AdaptiveDurationMode {
    /// Resolves the effective [`AdaptiveDurationSpec`] given an optional `ambient` spec.
    #[inline]
    pub const fn resolve(
        self,
        ambient: Option<AdaptiveDurationSpec>,
    ) -> Option<AdaptiveDurationSpec> {
        match self {
            Self::Inherit => ambient,
            Self::Fixed => None,
            Self::Spec(spec) => Some(spec),
        }
    }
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
    /// Controls whether this overlay inherits ambient adaptive durations, pins to fixed
    /// `enter_ms` / `exit_ms`, or uses an explicit [`AdaptiveDurationSpec`].
    pub adaptive: AdaptiveDurationMode,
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
        adaptive: AdaptiveDurationMode::Inherit,
    };

    /// Snappier tooltip motion (`120ms` enter, `90ms` exit, `0.97` scale, `3px` offset).
    pub const TOOLTIP: Self = Self {
        enter_ms: 120.0,
        exit_ms: 90.0,
        initial_scale: 0.97,
        offset_px: 3.0,
        rapid_window_ms: 260.0,
        adaptive: AdaptiveDurationMode::Inherit,
    };

    /// Standard overlay motion with size- and distance-aware adaptive durations
    /// ([`AdaptiveDurationSpec::OVERLAY`]).
    pub const ADAPTIVE_STANDARD: Self = Self::STANDARD.with_adaptive(AdaptiveDurationSpec::OVERLAY);

    /// Tooltip motion with size- and distance-aware adaptive durations
    /// ([`AdaptiveDurationSpec::OVERLAY`]).
    pub const ADAPTIVE_TOOLTIP: Self = Self::TOOLTIP.with_adaptive(AdaptiveDurationSpec::OVERLAY);

    /// Opts into size- and distance-aware adaptive durations with `spec`, overriding any ambient
    /// provider.
    #[inline]
    pub const fn with_adaptive(mut self, spec: AdaptiveDurationSpec) -> Self {
        self.adaptive = AdaptiveDurationMode::Spec(spec);
        self
    }

    /// Explicitly pins this overlay to fixed `enter_ms` / `exit_ms`, overriding any ambient
    /// [`super::provide_overlay_motion_adaptive`] provider.
    #[inline]
    pub const fn without_adaptive(mut self) -> Self {
        self.adaptive = AdaptiveDurationMode::Fixed;
        self
    }

    /// Restores ambient inheritance (`AdaptiveDurationMode::Inherit`).
    #[inline]
    pub const fn inherit_adaptive(mut self) -> Self {
        self.adaptive = AdaptiveDurationMode::Inherit;
        self
    }

    /// Resolves the effective [`AdaptiveDurationSpec`] against an optional `ambient` spec.
    #[inline]
    pub const fn adaptive_spec(
        self,
        ambient: Option<AdaptiveDurationSpec>,
    ) -> Option<AdaptiveDurationSpec> {
        self.adaptive.resolve(ambient)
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

impl OverlayMotionFrame {
    /// The same moment without a movement or another size.
    #[must_use]
    pub const fn only_fade(self) -> Self {
        Self { scale: 1.0, translate_x: 0.0, translate_y: 0.0, ..self }
    }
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

impl OverlayMotionState {
    /// Evaluates the visual [`OverlayMotionFrame`] for `placement` and `rtl`.
    pub fn frame(&self, placement: Placement, rtl: bool) -> OverlayMotionFrame {
        let (ox, oy) = overlay_transform_origin(placement, rtl);
        let p = self.progress.clamp(0.0, 1.0);
        let eased = match self.phase {
            OverlayMotionPhase::Exiting => p * p,
            _ => {
                let inv = 1.0 - p;
                1.0 - inv * inv * inv
            }
        };
        if self.morph_active && !self.reduced_motion {
            let rem = 1.0 - eased;
            return OverlayMotionFrame {
                progress: p,
                opacity: 1.0,
                scale: 1.0,
                translate_x: self.morph_from.0 * rem,
                translate_y: self.morph_from.1 * rem,
                origin_x: ox,
                origin_y: oy,
                mounted: self.is_mounted(),
                phase: self.phase,
            };
        }
        let (scale, tx, ty) = if self.reduced_motion {
            (1.0, 0.0, 0.0)
        } else {
            let s0 = self.config.initial_scale.clamp(0.8, 1.0);
            let scale = s0 + (1.0 - s0) * eased;
            let (dx, dy) = overlay_entry_offset(placement, rtl, self.config.offset_px.max(0.0));
            let rem = 1.0 - eased;
            match self.offset_blend {
                OffsetBlend::Exiting { x, y } => {
                    (scale, x * eased + dx * rem, y * eased + dy * rem)
                }
                OffsetBlend::Reopening { x, y, denom } => {
                    let frac = (rem / denom).clamp(0.0, 1.0);
                    (scale, x * frac + dx * rem, y * frac + dy * rem)
                }
                OffsetBlend::None => (scale, dx * rem, dy * rem),
            }
        };
        OverlayMotionFrame {
            progress: p,
            opacity: eased,
            scale,
            translate_x: tx,
            translate_y: ty,
            origin_x: ox,
            origin_y: oy,
            mounted: self.is_mounted(),
            phase: self.phase,
        }
    }

    /// Writes `frame` directly into the `Transform`, `Visual`, and `Interaction` typed word tables
    /// with **zero heap allocations** (preferred over [`Self::apply_to_style`] on hot animation
    /// frames).
    #[inline]
    pub fn write_frame_tables(
        tx: &mut nativeview_store::Transaction<'_>,
        node: nativeview_store::NodeId,
        f: &OverlayMotionFrame,
    ) {
        tx.edit::<Transform>(node)
            .origin_x(f.origin_x)
            .origin_y(f.origin_y)
            .scale_x(f.scale)
            .scale_y(f.scale)
            .translate_x(f.translate_x)
            .translate_y(f.translate_y);
        tx.set(node, Visual::OPACITY, f.opacity);
        let pe = if f.phase == OverlayMotionPhase::Exiting {
            PointerEvents::None
        } else {
            PointerEvents::Auto
        };
        tx.set(node, Interaction::POINTER_EVENTS, Some(pe));
    }

    /// Applies the evaluated transform-origin, scale, translation, opacity, and exit pointer-events
    /// guard onto `style` (convenience fallback when a `Modifier` cannot be attached).
    pub fn apply_to_style(
        &self,
        mut style: TypedStyle,
        placement: Placement,
        rtl: bool,
    ) -> TypedStyle {
        let f = self.frame(placement, rtl);
        style = style.transform_origin(f.origin_x, f.origin_y);
        if (f.scale - 1.0).abs() > 1e-4 {
            style = style.scale(f.scale);
        }
        if f.translate_x.abs() > 1e-3 {
            style = style.translate_x(f.translate_x);
        }
        if f.translate_y.abs() > 1e-3 {
            style = style.translate_y(f.translate_y);
        }
        if (f.opacity - 1.0).abs() > 1e-4 {
            style = style.opacity(f.opacity);
        }
        if f.phase == OverlayMotionPhase::Exiting {
            style = style.pointer_events(PointerEvents::None);
        }
        style
    }
}
