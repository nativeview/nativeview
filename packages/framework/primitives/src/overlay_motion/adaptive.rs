//! Size- and distance-aware adaptive duration resolution, ambient opt-in context, and
//! [`VisitDecay`] integration for [`super::OverlayMotionState`] and [`super::use_overlay_motion_with`].

use std::borrow::Cow;

use nativeview_engine::LayoutRect;
use nativeview_reactive::{provide_context, try_use_context};

pub use nativeview_motion::{
    AdaptiveDurationSpec, MemoryVisitStore, MotionPreference, OverlayDurations, VisitCounterStore,
    VisitDecay, VisitDecayContext, VisitDecayPolicy, VisitDecaySpec, provide_visit_decay,
    use_visit_decay,
};

use super::{AdaptiveDurationMode, OverlayMotionConfig};
use crate::positioning::{Rect, Size};

/// Measured or estimated overlay surface dimensions and displacement vector in logical pixels.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct OverlayGeometry {
    /// Overlay surface width in logical pixels.
    pub width: f32,
    /// Overlay surface height in logical pixels.
    pub height: f32,
    /// Signed travel displacement `(dx, dy)` in logical pixels (edge-to-edge gap between anchor
    /// and overlay, or explicit displacement).
    pub travel: (f32, f32),
}

impl OverlayGeometry {
    /// Zero-area, zero-travel sentinel geometry.
    pub const ZERO: Self = Self {
        width: 0.0,
        height: 0.0,
        travel: (0.0, 0.0),
    };

    /// Creates an [`OverlayGeometry`] from dimensions and signed travel vector.
    #[inline]
    pub const fn new(width: f32, height: f32, travel: (f32, f32)) -> Self {
        Self {
            width,
            height,
            travel,
        }
    }

    /// Creates an [`OverlayGeometry`] from logical dimensions with zero explicit travel.
    #[inline]
    pub const fn from_size(width: f32, height: f32) -> Self {
        Self {
            width,
            height,
            travel: (0.0, 0.0),
        }
    }

    /// Creates an [`OverlayGeometry`] from a positioning [`Size`].
    #[inline]
    pub const fn from_positioning_size(size: Size) -> Self {
        Self::from_size(size.width, size.height)
    }

    /// Attaches a signed travel displacement `(dx, dy)` in logical pixels.
    #[inline]
    pub const fn with_travel(mut self, dx: f32, dy: f32) -> Self {
        self.travel = (dx, dy);
        self
    }

    /// Returns `true` when both `width` and `height` are finite and strictly positive.
    #[inline]
    pub fn has_size(self) -> bool {
        self.width.is_finite() && self.height.is_finite() && self.width > 0.0 && self.height > 0.0
    }

    /// Returns `true` when `travel` has finite components with positive magnitude.
    #[inline]
    pub fn has_travel(self) -> bool {
        let (dx, dy) = sanitize_travel(self.travel);
        dx != 0.0 || dy != 0.0
    }

    /// Computes overlay dimensions and signed **edge-to-edge separation (AABB gap)** from `anchor`
    /// to `overlay` along each axis (zero when overlapping or touching so wide triggers and large
    /// overlays never double-count their own half-extents as travel).
    #[inline]
    pub fn from_rects(anchor: Rect, overlay: Rect) -> Self {
        let aw = sanitize_extent(anchor.width);
        let ah = sanitize_extent(anchor.height);
        let ow = sanitize_extent(overlay.width);
        let oh = sanitize_extent(overlay.height);
        let dx = axis_edge_gap(anchor.x, aw, overlay.x, ow);
        let dy = axis_edge_gap(anchor.y, ah, overlay.y, oh);
        Self {
            width: ow,
            height: oh,
            travel: (dx, dy),
        }
    }

    /// Computes overlay geometry from an optional anchor [`LayoutRect`] and measured overlay
    /// [`LayoutRect`].
    #[inline]
    pub fn from_layout_rects(anchor: Option<LayoutRect>, overlay: LayoutRect) -> Self {
        let ov = Rect::new(overlay.x, overlay.y, overlay.width, overlay.height);
        match anchor {
            Some(a) => Self::from_rects(Rect::new(a.x, a.y, a.width, a.height), ov),
            None => Self::from_size(sanitize_extent(ov.width), sanitize_extent(ov.height)),
        }
    }

    /// Builds an [`OverlayGeometry`] strictly from a live measured `content_rect` (with
    /// edge-to-edge gap from `anchor` when available). Returns `None` when `content_rect` is
    /// absent or has non-positive/degenerate bounds.
    #[inline]
    pub fn from_measured_rect(anchor: Option<Rect>, content_rect: Option<LayoutRect>) -> Option<Self> {
        let cr = content_rect?;
        if !cr.width.is_finite() || !cr.height.is_finite() || cr.width <= 1.0 || cr.height <= 1.0 {
            return None;
        }
        let ov = Rect::new(cr.x, cr.y, cr.width, cr.height);
        Some(match anchor {
            Some(a) => Self::from_rects(a, ov),
            None => Self::from_size(ov.width, ov.height),
        })
    }

    /// Resolves geometry from a live measured `content_rect` (preferred, with edge-to-edge gap
    /// from `anchor` when available) or an explicit `overlay_size`. Returns `None` when neither
    /// has positive finite area.
    #[inline]
    pub fn from_measured_or_size(
        anchor: Option<Rect>,
        content_rect: Option<LayoutRect>,
        overlay_size: Option<Size>,
    ) -> Option<Self> {
        Self::from_measured_rect(anchor, content_rect).or_else(|| {
            overlay_size
                .filter(|s| {
                    s.width.is_finite() && s.height.is_finite() && s.width > 0.0 && s.height > 0.0
                })
                .map(Self::from_positioning_size)
        })
    }
}

impl From<Size> for OverlayGeometry {
    #[inline]
    fn from(size: Size) -> Self {
        Self::from_positioning_size(size)
    }
}

/// Resolves a stable non-blank `visit_surface` identifier from an explicit `visit_surface`
/// override and an optional explicit `test_id` (filtering empty/whitespace-only strings and never
/// synthesizing ephemeral instance counters that would pollute persistent [`VisitCounterStore`]
/// backends).
#[inline]
pub fn resolve_visit_surface(
    visit_surface: Option<Cow<'static, str>>,
    test_id: Option<Cow<'static, str>>,
) -> Option<Cow<'static, str>> {
    match visit_surface {
        Some(s) => (!s.trim().is_empty()).then_some(s),
        None => test_id.filter(|s| !s.trim().is_empty()),
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct AmbientOverlayAdaptive(Option<AdaptiveDurationSpec>);

/// Installs an ambient [`AdaptiveDurationSpec`] for all descendant `overlay_motion` hooks
/// (`Popover`, `DropdownMenu`, `HoverCard`, `Tooltip`, `ContextMenu`, collection menus).
///
/// Per-overlay [`AdaptiveDurationMode::Spec`] and [`AdaptiveDurationMode::Fixed`] (via
/// `OverlayMotionConfig::with_adaptive` / `without_adaptive`) take precedence over the ambient
/// spec. Descendant subtrees can explicitly revert to fixed durations via
/// [`provide_overlay_motion_fixed`].
#[inline]
pub fn provide_overlay_motion_adaptive(spec: AdaptiveDurationSpec) {
    provide_context(AmbientOverlayAdaptive(Some(spec)));
}

/// Explicitly disables ambient adaptive overlay durations for this scope and its descendants,
/// restoring fixed `enter_ms` / `exit_ms` unless an overlay passes
/// `OverlayMotionConfig::with_adaptive(...)`.
#[inline]
pub fn provide_overlay_motion_fixed() {
    provide_context(AmbientOverlayAdaptive(None));
}

/// Reads the nearest enclosing ambient adaptive overlay duration specification, if enabled.
#[inline]
pub fn use_overlay_motion_adaptive() -> Option<AdaptiveDurationSpec> {
    try_use_context::<AmbientOverlayAdaptive>().and_then(|a| a.0)
}

/// Resolves effective `(enter_ms, exit_ms)` durations in milliseconds with zero heap allocations.
///
/// - Under `reduced == true`, always returns `(0.0, 0.0)` (instant snap).
/// - When `config.adaptive` is [`AdaptiveDurationMode::Spec`], computes size- and distance-aware
///   durations via [`AdaptiveDurationSpec::overlay_durations`] (preferring finite non-zero
///   `morph_delta`, then `geometry.travel`, then `(0.0, config.offset_px)`), then applies
///   [`OverlayDurations::for_visit`] **after** geometry so `drop_after_visits` (`0 ms`) is never
///   revived by `spec.min_ms`.
/// - When `config.adaptive` is [`AdaptiveDurationMode::Fixed`] or [`AdaptiveDurationMode::Inherit`],
///   uses sanitized `config.enter_ms` / `config.exit_ms`, scaled by `visit.duration_ms(...)` when
///   `visit` is `Some`.
#[inline]
pub fn resolve_overlay_durations(
    config: &OverlayMotionConfig,
    geometry: OverlayGeometry,
    morph_delta: Option<(f32, f32)>,
    visit: Option<VisitDecay>,
    reduced: bool,
) -> (f32, f32) {
    if reduced {
        return (0.0, 0.0);
    }
    if let AdaptiveDurationMode::Spec(spec) = config.adaptive {
        let w = sanitize_extent(geometry.width);
        let h = sanitize_extent(geometry.height);
        let morph = morph_delta
            .map(sanitize_travel)
            .filter(|&(dx, dy)| dx != 0.0 || dy != 0.0);
        let geom_travel = {
            let t = sanitize_travel(geometry.travel);
            (t.0 != 0.0 || t.1 != 0.0).then_some(t)
        };
        let fallback_offset = sanitize_extent(config.offset_px);
        let effective_travel = morph.or(geom_travel).unwrap_or((0.0, fallback_offset));
        let mut durations = spec.overlay_durations(w, h, effective_travel, MotionPreference::Full);
        if let Some(v) = visit {
            durations = durations.for_visit(v);
        }
        return (durations.enter_ms as f32, durations.exit_ms as f32);
    }
    let enter = sanitize_extent(config.enter_ms);
    let exit = sanitize_extent(config.exit_ms);
    match visit {
        Some(v) => (v.duration_ms(enter) as f32, v.duration_ms(exit) as f32),
        None => (enter, exit),
    }
}

#[inline]
pub(super) fn burst_scaled_duration(base_ms: f32, burst_count: u8) -> f32 {
    match burst_count {
        0 => base_ms,
        1 => base_ms * 0.65,
        _ => base_ms * 0.4,
    }
}

#[inline]
pub(super) fn resolve_morph_duration(
    effective_config: &OverlayMotionConfig,
    effective_geometry: OverlayGeometry,
    active_delta: (f32, f32),
    visit: Option<VisitDecay>,
    reduced: bool,
    burst_count: u8,
) -> f32 {
    if matches!(effective_config.adaptive, AdaptiveDurationMode::Spec(_)) {
        let base = resolve_overlay_durations(
            effective_config,
            effective_geometry,
            Some(active_delta),
            visit,
            reduced,
        )
        .0;
        burst_scaled_duration(base, burst_count)
    } else if let Some(v) = visit {
        burst_scaled_duration(v.duration_ms(110.0) as f32, burst_count)
    } else {
        match burst_count {
            0 => 110.0,
            1 => 75.0,
            _ => 45.0,
        }
    }
}

#[inline]
pub(super) fn resolve_resume_morph_duration(
    effective_config: &OverlayMotionConfig,
    effective_geometry: OverlayGeometry,
    remaining_offset: (f32, f32),
    visit: Option<VisitDecay>,
    reduced: bool,
    burst_count: u8,
) -> f32 {
    if matches!(effective_config.adaptive, AdaptiveDurationMode::Spec(_)) {
        let base = resolve_overlay_durations(
            effective_config,
            effective_geometry,
            Some(remaining_offset),
            visit,
            reduced,
        )
        .0;
        burst_scaled_duration(base, burst_count)
    } else if let Some(v) = visit {
        burst_scaled_duration(v.duration_ms(90.0) as f32, burst_count)
    } else {
        match burst_count {
            0 => 90.0,
            1 => 60.0,
            _ => 40.0,
        }
    }
}

/// Strictly prioritizes real measured geometry (`live` -> `measured` -> `last`) over explicit
/// `hint` (`overlay_size` / dynamic item estimate) and static `fallback`.
///
/// Genuine zero-gap `live` or `measured` geometry never borrows `hint.travel`.
#[inline]
pub(super) fn resolve_cached_geometry(
    live: Option<OverlayGeometry>,
    measured: Option<OverlayGeometry>,
    last: Option<OverlayGeometry>,
    hint: Option<OverlayGeometry>,
    fallback: Option<OverlayGeometry>,
) -> OverlayGeometry {
    let live_sized = live.filter(|g| g.has_size());
    let measured_sized = measured.filter(|g| g.has_size());
    let sized = live_sized
        .or(measured_sized)
        .or_else(|| last.filter(|g| g.has_size()))
        .or_else(|| hint.filter(|g| g.has_size()))
        .or_else(|| fallback.filter(|g| g.has_size()))
        .unwrap_or(OverlayGeometry::ZERO);
    if sized.has_travel() || live_sized.is_some() || measured_sized.is_some() {
        return sized;
    }
    if let Some(m) = measured.filter(|g| g.has_travel()) {
        return OverlayGeometry {
            travel: sanitize_travel(m.travel),
            ..sized
        };
    }
    if let Some(h) = hint.filter(|g| g.has_travel()) {
        return OverlayGeometry {
            travel: sanitize_travel(h.travel),
            ..sized
        };
    }
    sized
}

#[inline]
fn axis_edge_gap(a0: f32, a_len: f32, o0: f32, o_len: f32) -> f32 {
    if !a0.is_finite() || !o0.is_finite() {
        return 0.0;
    }
    let a0 = f64::from(a0);
    let a1 = a0 + f64::from(a_len);
    let o0 = f64::from(o0);
    let o1 = o0 + f64::from(o_len);
    let gap = if o0 > a1 {
        o0 - a1
    } else if a0 > o1 {
        -(a0 - o1)
    } else {
        0.0
    };
    sanitize_f64_to_f32(gap)
}

#[inline]
fn sanitize_extent(v: f32) -> f32 {
    if v.is_finite() && v > 0.0 { v } else { 0.0 }
}

#[inline]
fn sanitize_travel((dx, dy): (f32, f32)) -> (f32, f32) {
    (
        if dx.is_finite() { dx } else { 0.0 },
        if dy.is_finite() { dy } else { 0.0 },
    )
}

#[inline]
fn sanitize_f64_to_f32(v: f64) -> f32 {
    if v.is_finite() {
        v.clamp(-f64::from(f32::MAX), f64::from(f32::MAX)) as f32
    } else {
        0.0
    }
}
