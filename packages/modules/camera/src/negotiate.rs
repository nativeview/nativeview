//! Pure-Rust, zero-panic, priority-ordered soft-constraint format & device negotiation policy.
//!
//! Single source of truth across Apple, Android, Web, Windows, and Linux camera cores:
//! - Never panics on empty, narrow, or adversarial format/device lists.
//! - Zero heap allocations on the satisfied hot path (and unconditionally 0-alloc via
//!   [`negotiate_format_with_sink`]).
//! - Produces structured [`UnsatisfiedConstraint`] warnings when hardware cannot meet a soft
//!   constraint, and clamps requested `fps`, `zoom`, and `exposure_bias` into hardware limits.

use std::cmp::Ordering;

use crate::spec::{
    CameraConstraint, CameraConstraintKind, CameraDeviceInfo, CameraDimensions, CameraFormatInfo,
    CameraLensKind, CameraPosition, CameraStabilizationMode,
};

/// Structured warning emitted when the best available format cannot satisfy a requested constraint.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnsatisfiedConstraint {
    pub index: usize,
    pub kind: CameraConstraintKind,
    pub reason: &'static str,
}

#[repr(transparent)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CameraFormatIndex(pub usize);

#[repr(transparent)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CameraFormatId(pub u32);

impl PartialEq<u32> for CameraFormatId {
    fn eq(&self, other: &u32) -> bool { self.0 == *other }
}

/// Output of [`negotiate_format`] describing the selected format and resolved effective settings.
#[derive(Debug, Clone, PartialEq)]
pub struct NegotiatedFormat {
    pub format_index: Option<CameraFormatIndex>,
    pub format_id: Option<CameraFormatId>,
    pub effective_fps: f32,
    pub effective_zoom: f32,
    pub effective_exposure_bias: f32,
    pub effective_stabilization: CameraStabilizationMode,
    pub video_hdr: bool,
    pub photo_hdr: bool,
    pub low_light_boost: bool,
    pub warnings: Vec<UnsatisfiedConstraint>,
}

/// Zero-allocation summary returned by [`negotiate_format_with_sink`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NegotiatedSummary {
    pub format_index: Option<CameraFormatIndex>,
    pub format_id: Option<CameraFormatId>,
    pub effective_fps: f32,
    pub effective_stabilization: CameraStabilizationMode,
    pub video_hdr: bool,
    pub photo_hdr: bool,
    pub low_light_boost: bool,
}

/// Validates and returns `(min_fps, max_fps)` iff both bounds are finite, strictly positive, and
/// non-inverted (`min_fps <= max_fps`).
#[inline]
fn sanitize_fps_range(format: &CameraFormatInfo) -> Option<(f32, f32)> {
    if !format.min_fps.is_finite()
        || !format.max_fps.is_finite()
        || format.min_fps <= 0.0
        || format.max_fps <= 0.0
        || format.min_fps > format.max_fps
    {
        return None;
    }
    Some((format.min_fps, format.max_fps))
}

#[inline]
fn sanitized_max_fps(format: &CameraFormatInfo) -> f32 {
    sanitize_fps_range(format).map_or(0.0, |(_, max_fps)| max_fps)
}

/// Clamps `requested_fps` into `[format.min_fps, format.max_fps]` safely (handles NaN/inf/zero).
#[must_use]
#[inline]
pub fn clamp_fps(requested_fps: f32, format: &CameraFormatInfo) -> f32 {
    let Some((min_fps, max_fps)) = sanitize_fps_range(format) else {
        return 30.0;
    };
    if !requested_fps.is_finite() || requested_fps <= 0.0 {
        return 30.0f32.clamp(min_fps, max_fps);
    }
    requested_fps.clamp(min_fps, max_fps)
}

/// Clamps `requested_zoom` into `[device.min_zoom, device.max_zoom]` safely.
#[must_use]
#[inline]
pub fn clamp_zoom(requested_zoom: f32, device: &CameraDeviceInfo) -> f32 {
    let min_z = if device.min_zoom.is_finite() && device.min_zoom > 0.0 {
        device.min_zoom
    } else {
        1.0
    };
    let max_z = if device.max_zoom.is_finite() && device.max_zoom >= min_z {
        device.max_zoom
    } else {
        min_z
    };
    let neutral = if device.neutral_zoom.is_finite() && device.neutral_zoom > 0.0 {
        device.neutral_zoom.clamp(min_z, max_z)
    } else {
        1.0f32.clamp(min_z, max_z)
    };
    if !requested_zoom.is_finite() || requested_zoom <= 0.0 {
        return neutral;
    }
    requested_zoom.clamp(min_z, max_z)
}

/// Clamps `requested_ev` into `[device.min_exposure_bias, device.max_exposure_bias]` safely.
#[must_use]
#[inline]
pub fn clamp_exposure_bias(requested_ev: f32, device: &CameraDeviceInfo) -> f32 {
    let min_ev = if device.min_exposure_bias.is_finite() {
        device.min_exposure_bias
    } else {
        0.0
    };
    let max_ev = if device.max_exposure_bias.is_finite() && device.max_exposure_bias >= min_ev {
        device.max_exposure_bias
    } else {
        min_ev
    };
    if !requested_ev.is_finite() {
        return 0.0f32.clamp(min_ev, max_ev);
    }
    requested_ev.clamp(min_ev, max_ev)
}

/// Selects the best matching device index with zero heap allocations:
/// 1. Exact non-empty `desired_device_id` match.
/// 2. Exact `(desired_position, desired_lens)` match.
/// 3. Exact `desired_position` match (preferring `Wide` or multi-cam).
/// 4. First available device (`None` only when `devices` is empty).
#[must_use]
pub fn select_device(
    devices: &[CameraDeviceInfo],
    desired_device_id: &str,
    desired_position: CameraPosition,
    desired_lens: CameraLensKind,
) -> Option<usize> {
    if devices.is_empty() {
        return None;
    }
    if !desired_device_id.is_empty()
        && let Some(idx) = devices.iter().position(|d| d.id == desired_device_id)
    {
        return Some(idx);
    }
    if let Some(idx) = devices
        .iter()
        .position(|d| d.position == desired_position && d.lens_kind == desired_lens)
    {
        return Some(idx);
    }
    let mut best_pos: Option<(usize, u8)> = None;
    for (idx, dev) in devices.iter().enumerate() {
        if dev.position != desired_position {
            continue;
        }
        let rank = if dev.is_multi_cam {
            2
        } else if dev.lens_kind == CameraLensKind::Wide {
            1
        } else {
            0
        };
        if best_pos.is_none_or(|(_, r)| rank > r) {
            best_pos = Some((idx, rank));
        }
    }
    if let Some((idx, _)) = best_pos {
        return Some(idx);
    }
    Some(0)
}

#[inline]
fn resolution_key(w: u32, h: u32, tw: u32, th: u32) -> (bool, bool, u64, u64, u64) {
    if w == 0 || h == 0 {
        return (false, false, u64::MAX, 1, 1);
    }
    let exact = w == tw && h == th;
    let lhs = u64::from(w) * u64::from(th);
    let rhs = u64::from(h) * u64::from(tw);
    // Symmetric scale-invariant aspect ratio distortion factor `hi / lo >= 1.0`.
    let aspect_hi = lhs.max(rhs);
    let aspect_lo = lhs.min(rhs);
    let target_area = u64::from(tw) * u64::from(th);
    let actual_area = u64::from(w) * u64::from(h);
    let area_diff = actual_area.abs_diff(target_area);
    let dim_diff = u64::from(w.abs_diff(tw)) + u64::from(h.abs_diff(th));
    (true, exact, area_diff.saturating_add(dim_diff), aspect_hi, aspect_lo)
}

#[inline]
fn compare_res(aw: u32, ah: u32, bw: u32, bh: u32, tw: u32, th: u32) -> Ordering {
    if tw == 0 || th == 0 {
        return Ordering::Equal;
    }
    let (a_valid, a_exact, a_dist, a_hi, a_lo) = resolution_key(aw, ah, tw, th);
    let (b_valid, b_exact, b_dist, b_hi, b_lo) = resolution_key(bw, bh, tw, th);
    a_valid
        .cmp(&b_valid)
        .then_with(|| a_exact.cmp(&b_exact))
        .then_with(|| b_dist.cmp(&a_dist))
        .then_with(|| {
            // Exact `u128` cross-multiplication: `a_hi / a_lo < b_hi / b_lo` <=> `a` has closer aspect.
            let b_scaled = u128::from(b_hi) * u128::from(a_lo);
            let a_scaled = u128::from(a_hi) * u128::from(b_lo);
            b_scaled.cmp(&a_scaled)
        })
}

#[inline]
fn supports_stabilization(fmt: &CameraFormatInfo, mode: CameraStabilizationMode) -> bool {
    match mode {
        CameraStabilizationMode::Off => true,
        CameraStabilizationMode::Auto => true,
        specific => fmt.supported_stabilization.contains(&specific),
    }
}

#[inline]
fn resolve_stabilization(
    fmt: &CameraFormatInfo,
    requested: CameraStabilizationMode,
) -> CameraStabilizationMode {
    match requested {
        CameraStabilizationMode::Off => CameraStabilizationMode::Off,
        CameraStabilizationMode::Auto => {
            if fmt
                .supported_stabilization
                .contains(&CameraStabilizationMode::Standard)
            {
                CameraStabilizationMode::Standard
            } else if fmt
                .supported_stabilization
                .contains(&CameraStabilizationMode::Cinematic)
            {
                CameraStabilizationMode::Cinematic
            } else {
                CameraStabilizationMode::Off
            }
        }
        specific => {
            if fmt.supported_stabilization.contains(&specific) {
                specific
            } else {
                CameraStabilizationMode::Off
            }
        }
    }
}

#[inline]
fn fps_distance(fmt: &CameraFormatInfo, target: f32) -> (bool, f32) {
    if !target.is_finite() || target <= 0.0 {
        return (false, f32::INFINITY);
    }
    let Some((min_f, max_f)) = sanitize_fps_range(fmt) else {
        return (false, f32::INFINITY);
    };
    if target >= min_f && target <= max_f {
        (true, 0.0)
    } else if target > max_f {
        (false, target - max_f)
    } else {
        (false, min_f - target)
    }
}

#[inline]
fn best_photo_dim_for_target(fmt: &CameraFormatInfo, tw: u32, th: u32) -> (u32, u32) {
    let mut best = (fmt.photo_width, fmt.photo_height);
    for dim in &fmt.supported_photo_dimensions {
        if dim.width == 0 || dim.height == 0 {
            continue;
        }
        if compare_res(dim.width, dim.height, best.0, best.1, tw, th) == Ordering::Greater {
            best = (dim.width, dim.height);
        }
    }
    best
}

#[inline]
fn has_exact_photo_dim(fmt: &CameraFormatInfo, tw: u32, th: u32) -> bool {
    (fmt.photo_width == tw && fmt.photo_height == th)
        || fmt
            .supported_photo_dimensions
            .iter()
            .any(|d| d.width == tw && d.height == th)
}

#[inline]
fn dim_key(d: CameraDimensions) -> (u64, u32, u32) {
    (u64::from(d.width) * u64::from(d.height), d.width, d.height)
}

#[inline]
fn fallback_photo_dim(format: &CameraFormatInfo) -> Option<CameraDimensions> {
    if format.photo_width > 0 && format.photo_height > 0 {
        Some(CameraDimensions { width: format.photo_width, height: format.photo_height })
    } else if format.video_width > 0 && format.video_height > 0 {
        Some(CameraDimensions { width: format.video_width, height: format.video_height })
    } else {
        None
    }
}

/// Resolves effective still-photo dimensions for `format` given an optional `max_photo_dimensions`
/// ceiling and optional `PhotoResolution` constraints. Zero heap allocations.
#[must_use]
pub fn resolve_max_photo_dimensions(
    format: &CameraFormatInfo,
    requested: Option<CameraDimensions>,
    constraints: &[CameraConstraint],
) -> Option<CameraDimensions> {
    let valid_dims = || {
        format
            .supported_photo_dimensions
            .iter()
            .copied()
            .filter(|d| d.width > 0 && d.height > 0)
    };
    if let Some(req) = requested {
        if req.width == 0 || req.height == 0 {
            return None;
        }
        let best_fit = valid_dims()
            .filter(|d| d.width <= req.width && d.height <= req.height)
            .max_by_key(|&d| dim_key(d));
        return best_fit
            .or_else(|| valid_dims().min_by_key(|&d| dim_key(d)))
            .or_else(|| fallback_photo_dim(format));
    }
    if let Some(c) = constraints.iter().find(|c| {
        c.kind == CameraConstraintKind::PhotoResolution && c.target_width > 0 && c.target_height > 0
    }) && let Some(best) = valid_dims().max_by(|a, b| {
        compare_res(a.width, a.height, b.width, b.height, c.target_width, c.target_height)
    }) {
        return Some(best);
    }
    valid_dims()
        .max_by_key(|&d| dim_key(d))
        .or_else(|| fallback_photo_dim(format))
}

#[inline]
fn compare_for_constraint(
    cand: &CameraFormatInfo,
    best: &CameraFormatInfo,
    c: &CameraConstraint,
) -> Ordering {
    match c.kind {
        CameraConstraintKind::PhotoResolution => {
            let (cw, ch) = best_photo_dim_for_target(cand, c.target_width, c.target_height);
            let (bw, bh) = best_photo_dim_for_target(best, c.target_width, c.target_height);
            compare_res(cw, ch, bw, bh, c.target_width, c.target_height)
        }
        CameraConstraintKind::VideoResolution => compare_res(
            cand.video_width,
            cand.video_height,
            best.video_width,
            best.video_height,
            c.target_width,
            c.target_height,
        ),
        CameraConstraintKind::Fps => {
            let (c_ok, c_dist) = fps_distance(cand, c.target_fps);
            let (b_ok, b_dist) = fps_distance(best, c.target_fps);
            c_ok.cmp(&b_ok)
                .then_with(|| b_dist.total_cmp(&c_dist))
                .then_with(|| sanitized_max_fps(cand).total_cmp(&sanitized_max_fps(best)))
        }
        CameraConstraintKind::VideoHdr => {
            let c_ok = !c.target_bool || cand.supports_video_hdr;
            let b_ok = !c.target_bool || best.supports_video_hdr;
            c_ok.cmp(&b_ok)
        }
        CameraConstraintKind::PhotoHdr => {
            let c_ok = !c.target_bool || cand.supports_photo_hdr;
            let b_ok = !c.target_bool || best.supports_photo_hdr;
            c_ok.cmp(&b_ok)
        }
        CameraConstraintKind::LowLightBoost => {
            let c_ok = !c.target_bool || cand.supports_low_light_boost;
            let b_ok = !c.target_bool || best.supports_low_light_boost;
            c_ok.cmp(&b_ok)
        }
        CameraConstraintKind::Stabilization => {
            let c_ok = supports_stabilization(cand, c.stabilization);
            let b_ok = supports_stabilization(best, c.stabilization);
            c_ok.cmp(&b_ok).then_with(|| {
                if c.stabilization == CameraStabilizationMode::Auto {
                    let c_has = resolve_stabilization(cand, c.stabilization)
                        != CameraStabilizationMode::Off;
                    let b_has = resolve_stabilization(best, c.stabilization)
                        != CameraStabilizationMode::Off;
                    c_has.cmp(&b_has)
                } else {
                    Ordering::Equal
                }
            })
        }
    }
}

#[inline]
fn compare_formats(
    cand: &CameraFormatInfo,
    best: &CameraFormatInfo,
    constraints: &[CameraConstraint],
) -> Ordering {
    for c in constraints {
        let ord = compare_for_constraint(cand, best, c);
        if ord != Ordering::Equal {
            return ord;
        }
    }
    let cand_area = u64::from(cand.video_width) * u64::from(cand.video_height);
    let best_area = u64::from(best.video_width) * u64::from(best.video_height);
    cand_area
        .cmp(&best_area)
        .then_with(|| sanitized_max_fps(cand).total_cmp(&sanitized_max_fps(best)))
}

fn check_constraint_warning(
    fmt: &CameraFormatInfo,
    index: usize,
    c: &CameraConstraint,
) -> Option<UnsatisfiedConstraint> {
    let reason = match c.kind {
        CameraConstraintKind::PhotoResolution => {
            if c.target_width == 0 || c.target_height == 0 {
                Some("invalid zero target photo resolution")
            } else if !has_exact_photo_dim(fmt, c.target_width, c.target_height) {
                Some("exact photo resolution unavailable; selected closest format")
            } else {
                None
            }
        }
        CameraConstraintKind::VideoResolution => {
            if c.target_width == 0 || c.target_height == 0 {
                Some("invalid zero target video resolution")
            } else if fmt.video_width != c.target_width || fmt.video_height != c.target_height {
                Some("exact video resolution unavailable; selected closest format")
            } else {
                None
            }
        }
        CameraConstraintKind::Fps => {
            let (ok, _) = fps_distance(fmt, c.target_fps);
            if !c.target_fps.is_finite() || c.target_fps <= 0.0 {
                Some("invalid non-positive or non-finite target fps")
            } else if !ok {
                Some("target fps outside format range; clamped to nearest supported rate")
            } else {
                None
            }
        }
        CameraConstraintKind::VideoHdr => {
            (c.target_bool && !fmt.supports_video_hdr).then_some("video HDR unsupported by format")
        }
        CameraConstraintKind::PhotoHdr => {
            (c.target_bool && !fmt.supports_photo_hdr).then_some("photo HDR unsupported by format")
        }
        CameraConstraintKind::LowLightBoost => (c.target_bool && !fmt.supports_low_light_boost)
            .then_some("low-light boost unsupported by format"),
        CameraConstraintKind::Stabilization => (!supports_stabilization(fmt, c.stabilization))
            .then_some("requested stabilization mode unsupported by format"),
    };
    reason.map(|reason| UnsatisfiedConstraint {
        index,
        kind: c.kind,
        reason,
    })
}

/// Zero-allocation priority-ordered soft-constraint format solver invoking `on_warning` for each
/// unsatisfied constraint.
pub fn negotiate_format_with_sink(
    formats: &[CameraFormatInfo],
    constraints: &[CameraConstraint],
    mut on_warning: impl FnMut(UnsatisfiedConstraint),
) -> NegotiatedSummary {
    if formats.is_empty() {
        for (idx, c) in constraints.iter().enumerate() {
            on_warning(UnsatisfiedConstraint {
                index: idx,
                kind: c.kind,
                reason: "no camera formats available",
            });
        }
        return NegotiatedSummary {
            format_index: None,
            format_id: None,
            effective_fps: 0.0,
            effective_stabilization: CameraStabilizationMode::Off,
            video_hdr: false,
            photo_hdr: false,
            low_light_boost: false,
        };
    }

    let mut best_idx = 0usize;
    for idx in 1..formats.len() {
        if compare_formats(&formats[idx], &formats[best_idx], constraints) == Ordering::Greater {
            best_idx = idx;
        }
    }

    let chosen = &formats[best_idx];
    let mut requested_fps: Option<f32> = None;
    let mut requested_stab: Option<CameraStabilizationMode> = None;
    let mut want_video_hdr: Option<bool> = None;
    let mut want_photo_hdr: Option<bool> = None;
    let mut want_low_light: Option<bool> = None;

    for (idx, c) in constraints.iter().enumerate() {
        if let Some(w) = check_constraint_warning(chosen, idx, c) {
            on_warning(w);
        }
        match c.kind {
            CameraConstraintKind::Fps
                if requested_fps.is_none() && c.target_fps.is_finite() && c.target_fps > 0.0 =>
            {
                requested_fps = Some(c.target_fps);
            }
            CameraConstraintKind::Stabilization if requested_stab.is_none() => {
                requested_stab = Some(c.stabilization);
            }
            CameraConstraintKind::VideoHdr if want_video_hdr.is_none() => {
                want_video_hdr = Some(c.target_bool);
            }
            CameraConstraintKind::PhotoHdr if want_photo_hdr.is_none() => {
                want_photo_hdr = Some(c.target_bool);
            }
            CameraConstraintKind::LowLightBoost if want_low_light.is_none() => {
                want_low_light = Some(c.target_bool);
            }
            _ => {}
        }
    }

    let effective_fps = clamp_fps(requested_fps.unwrap_or(30.0), chosen);
    NegotiatedSummary {
        format_index: Some(CameraFormatIndex(best_idx)),
        format_id: Some(CameraFormatId(chosen.format_id)),
        effective_fps,
        effective_stabilization: resolve_stabilization(
            chosen,
            requested_stab.unwrap_or(CameraStabilizationMode::Off),
        ),
        video_hdr: want_video_hdr.unwrap_or(false) && chosen.supports_video_hdr,
        photo_hdr: want_photo_hdr.unwrap_or(false) && chosen.supports_photo_hdr,
        low_light_boost: want_low_light.unwrap_or(false) && chosen.supports_low_light_boost,
    }
}

/// Priority-ordered soft-constraint format solver.
///
/// Allocates **0 bytes** whenever all constraints are satisfied (or `constraints` is empty).
#[must_use]
pub fn negotiate_format(
    formats: &[CameraFormatInfo],
    constraints: &[CameraConstraint],
) -> NegotiatedFormat {
    let mut warnings = Vec::new();
    let summary = negotiate_format_with_sink(formats, constraints, |w| warnings.push(w));
    NegotiatedFormat {
        format_index: summary.format_index,
        format_id: summary.format_id,
        effective_fps: summary.effective_fps,
        effective_zoom: 1.0,
        effective_exposure_bias: 0.0,
        effective_stabilization: summary.effective_stabilization,
        video_hdr: summary.video_hdr,
        photo_hdr: summary.photo_hdr,
        low_light_boost: summary.low_light_boost,
        warnings,
    }
}

/// Clamps `zoom` and `exposure_bias` on a [`NegotiatedFormat`] against `device` limits.
#[inline]
pub fn clamp_controls_for_device(
    negotiated: &mut NegotiatedFormat,
    device: &CameraDeviceInfo,
    requested_zoom: f32,
    requested_ev: f32,
) {
    negotiated.effective_zoom = clamp_zoom(requested_zoom, device);
    negotiated.effective_exposure_bias = clamp_exposure_bias(requested_ev, device);
}
