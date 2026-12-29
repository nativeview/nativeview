//! Unified compositor-friendly transform group merger for [`super::WaapiAnimationPlan`].
//!
//! Instead of animating main-thread registered `--nv-mv-*` custom properties behind `var()`,
//! bound transform channels in the same CSS property group (`translate`, `scale`, `rotate`,
//! `transform`, `perspective`, or an authored `Transform2D` merged with all bound transform
//! channels in exact matrix order) are merged onto a single unified time grid targeting the
//! native CSS property directly on the GPU compositor.
//!
//! Only incompatible dual-infinite loops (two infinite channels in the same group with
//! mismatched cycle periods) return [`MergeOutcome::FallbackCustomProps`], letting that group
//! alone fall back cleanly to `--nv-mv-*`.

use nativeview_abi::num::{write_f32, write_f32_fixed};
use nativeview_motion::value::{MotionChannel, MotionValueId};
use nativeview_tables::transform::Transform2D;

use crate::transform::write_concrete_transform;

use super::{WaapiAnimationPlan, WaapiDirection, WaapiFill, WaapiKeyframePlan, WaapiValue};

/// Maximum keyframes emitted for a merged finite or periodic group track.
const MAX_MERGED_STOPS: usize = 256;
/// Maximum finite iterations unrolled when merging multiple channels' keyframe timestamps.
const MAX_MERGE_UNROLL_ITERS: usize = 32;

/// Which native CSS transform property a merged group targets.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TransformGroupKind {
    /// CSS `translate` (`TranslateX`, `TranslateY`, `TranslateZ`).
    Translate,
    /// CSS `scale` (`ScaleX`, `ScaleY`).
    Scale,
    /// CSS `rotate` (`RotateDeg`).
    Rotate,
    /// CSS `transform` (`rotateX(...) rotateY(...)`).
    Rotate3D,
    /// CSS `perspective` (`Perspective`).
    Perspective,
    /// CSS `transform` combining an authored [`Transform2D`] with all bound transform channels
    /// in exact matrix order.
    Authored(Transform2D),
}

impl TransformGroupKind {
    /// Native CSS property / WAAPI keyframe key for this group.
    #[inline]
    pub const fn property(self) -> &'static str {
        match self {
            Self::Translate => "translate",
            Self::Scale => "scale",
            Self::Rotate => "rotate",
            Self::Rotate3D | Self::Authored(_) => "transform",
            Self::Perspective => "perspective",
        }
    }

    /// Maps a [`super::transform_group`] index (`0..=4`) to its non-authored group kind.
    #[inline]
    pub const fn from_index(group: usize) -> Option<Self> {
        match group {
            0 => Some(Self::Translate),
            1 => Some(Self::Scale),
            2 => Some(Self::Rotate),
            3 => Some(Self::Rotate3D),
            4 => Some(Self::Perspective),
            _ => None,
        }
    }
}

/// One bound transform channel participating in a group merge.
#[derive(Debug, Clone)]
pub struct ChannelInput {
    /// Bound transform channel.
    pub channel: MotionChannel,
    /// Animated root `MotionValueId` owning this channel's trajectory.
    pub root: MotionValueId,
    /// Current live scalar value at the merge instant.
    pub current: f32,
    /// Active compiled animation plus its current elapsed offset (`ms`) into `plan`.
    pub active: Option<(WaapiAnimationPlan, f64)>,
}

/// One merged native-property WAAPI track.
#[derive(Debug, Clone, PartialEq)]
pub struct MergedTrack {
    /// Start offset (WAAPI `delay`), in ms.
    pub delay_ms: f64,
    /// One iteration's duration, in ms.
    pub duration_ms: f64,
    /// Iteration count (`f64::INFINITY` allowed).
    pub iterations: f64,
    /// Playback direction.
    pub direction: WaapiDirection,
    /// Fill mode.
    pub fill: WaapiFill,
    /// `(offset, formatted CSS value)` pairs (`easing: "linear"`).
    pub keyframes: Vec<(f64, String)>,
}

/// Result of merging all bound channels in one transform group.
#[derive(Debug, Clone, PartialEq)]
pub enum MergeOutcome {
    /// Every channel in the group is resting: hold one static native CSS property value.
    StaticHold {
        /// Native CSS property (`translate`, `scale`, `rotate`, `transform`, `perspective`).
        property: &'static str,
        /// Formatted CSS property value.
        value: String,
    },
    /// All channels merged cleanly onto one or more native-property WAAPI tracks.
    Composited {
        /// Native CSS property (`translate`, `scale`, `rotate`, `transform`, `perspective`).
        property: &'static str,
        /// Merged tracks in launch order.
        tracks: Vec<MergedTrack>,
        /// Resting CSS value held underneath tracks (or current snapshot when infinite).
        hold_value: String,
        /// Total duration in ms (`f64::INFINITY` when any channel is infinite).
        total_ms: f64,
        /// Initial `currentTime` seek offset in ms (non-zero on single-channel passthrough).
        seek_ms: f64,
    },
    /// Incompatible dual-infinite loops (mismatched periods): fall back this group to `--nv-mv-*`.
    FallbackCustomProps,
}

#[inline]
fn scalar_of(v: WaapiValue) -> f32 {
    match v {
        WaapiValue::Scalar(x) if x.is_finite() => x,
        _ => 0.0,
    }
}

/// Evaluates one linear WAAPI track at active time `t_ms` (relative to plan launch).
/// When `limit_from_left` is `true`, evaluates the left-hand limit `t_ms^-`, preserving `u = 1.0`
/// immediately before a non-alternating (`Normal`) sawtooth iteration wrap boundary.
fn eval_track_at(track: &WaapiKeyframePlan, t_ms: f64, limit_from_left: bool) -> Option<f32> {
    if track.keyframes.is_empty() {
        return None;
    }
    if t_ms < track.delay_ms || (limit_from_left && (t_ms - track.delay_ms).abs() < 1e-6) {
        return None;
    }
    let local = t_ms - track.delay_ms;
    let d = track.duration_ms;
    let u = if d <= 0.0 {
        1.0
    } else if track.iterations.is_finite() && local >= d * track.iterations - 1e-6 {
        let last_iter = (track.iterations - 1.0).max(0.0).floor() as u64;
        let rem = track.iterations - track.iterations.floor();
        let frac = if rem == 0.0 { 1.0 } else { rem };
        if track.direction == WaapiDirection::Alternate && last_iter % 2 == 1 {
            1.0 - frac
        } else {
            frac
        }
    } else {
        let q = local / d;
        let k = q.round();
        if limit_from_left && k >= 1.0 && (q - k).abs() < 1e-6 {
            let prev_iter = (k as u64).saturating_sub(1);
            if track.direction == WaapiDirection::Alternate && prev_iter % 2 == 1 {
                0.0
            } else {
                1.0
            }
        } else {
            let iter = q.floor().max(0.0) as u64;
            let frac = ((local - iter as f64 * d) / d).clamp(0.0, 1.0);
            if track.direction == WaapiDirection::Alternate && iter % 2 == 1 {
                1.0 - frac
            } else {
                frac
            }
        }
    };
    let kfs = &track.keyframes;
    if u <= kfs[0].offset {
        return Some(scalar_of(kfs[0].value));
    }
    let last = kfs.len() - 1;
    if u >= kfs[last].offset {
        return Some(scalar_of(kfs[last].value));
    }
    let idx = kfs.partition_point(|k| k.offset <= u).saturating_sub(1);
    let a = kfs[idx];
    let b = kfs[(idx + 1).min(last)];
    let span = b.offset - a.offset;
    let frac = if span > 1e-12 { ((u - a.offset) / span).clamp(0.0, 1.0) as f32 } else { 1.0 };
    let va = scalar_of(a.value);
    let vb = scalar_of(b.value);
    Some(va + (vb - va) * frac)
}

/// Evaluates `plan` at `t_ms` from either the right (`limit_from_left = false`) or the left
/// (`limit_from_left = true`, preserving end-of-iteration values before sawtooth wraps).
fn eval_plan_scalar_at_side(
    plan: &WaapiAnimationPlan,
    t_ms: f64,
    fallback: f32,
    limit_from_left: bool,
) -> f32 {
    let mut out = plan
        .tracks
        .first()
        .and_then(|tr| tr.keyframes.first())
        .map_or(fallback, |kf| scalar_of(kf.value));
    for track in &plan.tracks {
        if let Some(v) = eval_track_at(track, t_ms, limit_from_left) {
            out = v;
        }
    }
    out
}

/// Evaluates `plan` at `t_ms` (matching WAAPI linear track composition: later active tracks win
/// over earlier held tracks; before the first track starts, holds the first keyframe).
pub fn eval_plan_scalar_at(plan: &WaapiAnimationPlan, t_ms: f64, fallback: f32) -> f32 {
    eval_plan_scalar_at_side(plan, t_ms, fallback, false)
}

/// Formats concrete scalar channel values into the native CSS property string for `kind`.
pub fn format_group_value(kind: TransformGroupKind, channels: &[(MotionChannel, f32)], out: &mut String) {
    let find = |ch: MotionChannel| channels.iter().find(|&&(c, _)| c == ch).map(|&(_, v)| v);
    let clean = |v: f32, default: f32| if v.is_finite() { v } else { default };
    match kind {
        TransformGroupKind::Translate => {
            let tx = clean(find(MotionChannel::TranslateX).unwrap_or(0.0), 0.0);
            let ty = clean(find(MotionChannel::TranslateY).unwrap_or(0.0), 0.0);
            write_f32(out, tx);
            out.push_str("px ");
            write_f32(out, ty);
            out.push_str("px");
            if let Some(tz) = find(MotionChannel::TranslateZ) {
                out.push(' ');
                write_f32(out, clean(tz, 0.0));
                out.push_str("px");
            }
        }
        TransformGroupKind::Scale => {
            let sx = clean(find(MotionChannel::ScaleX).unwrap_or(1.0), 1.0);
            let sy = clean(find(MotionChannel::ScaleY).unwrap_or(1.0), 1.0);
            write_f32_fixed(out, sx, 5);
            out.push(' ');
            write_f32_fixed(out, sy, 5);
        }
        TransformGroupKind::Rotate => {
            let r = clean(find(MotionChannel::RotateDeg).unwrap_or(0.0), 0.0);
            write_f32(out, r);
            out.push_str("deg");
        }
        TransformGroupKind::Rotate3D => {
            let rx = clean(find(MotionChannel::RotateX).unwrap_or(0.0), 0.0);
            let ry = clean(find(MotionChannel::RotateY).unwrap_or(0.0), 0.0);
            out.push_str("rotateX(");
            write_f32(out, rx);
            out.push_str("deg) rotateY(");
            write_f32(out, ry);
            out.push_str("deg)");
        }
        TransformGroupKind::Perspective => {
            let p = clean(find(MotionChannel::Perspective).unwrap_or(0.0), 0.0);
            write_f32(out, p);
            out.push_str("px");
        }
        TransformGroupKind::Authored(tf) => {
            write_concrete_transform(out, tf, find);
        }
    }
}

fn format_snapshot(kind: TransformGroupKind, vals: &[(MotionChannel, f32)]) -> String {
    let mut s = String::with_capacity(48);
    format_group_value(kind, vals, &mut s);
    s
}

/// Resting value of `inp` once finite animations settle (or its current live value if infinite).
fn resting_scalar(inp: &ChannelInput) -> f32 {
    inp.active
        .as_ref()
        .and_then(|(p, _)| p.end)
        .map_or(inp.current, scalar_of)
}

fn infinite_track_info(plan: &WaapiAnimationPlan) -> Option<(f64, f64)> {
    let tr = plan.tracks.iter().find(|t| !t.iterations.is_finite())?;
    let period = if tr.direction == WaapiDirection::Alternate {
        2.0 * tr.duration_ms
    } else {
        tr.duration_ms
    };
    (period.is_finite() && period > 0.0).then_some((tr.delay_ms, period))
}

fn collect_timestamps_in_window(
    plan: &WaapiAnimationPlan,
    elapsed_ms: f64,
    win_start_rel: f64,
    win_end_rel: f64,
    out: &mut Vec<f64>,
) {
    let abs_start = elapsed_ms + win_start_rel;
    let abs_end = elapsed_ms + win_end_rel;
    for tr in &plan.tracks {
        if tr.duration_ms <= 0.0 || tr.keyframes.is_empty() {
            let rel = tr.delay_ms - elapsed_ms;
            if rel > win_start_rel && rel < win_end_rel {
                out.push(rel);
            }
            continue;
        }
        let total_iters = if tr.iterations.is_finite() {
            tr.iterations.ceil().max(0.0) as usize
        } else {
            (((abs_end - tr.delay_ms).max(0.0) / tr.duration_ms).ceil() as usize).saturating_add(1)
        };
        let first_iter = if abs_start > tr.delay_ms {
            ((abs_start - tr.delay_ms) / tr.duration_ms).floor() as usize
        } else {
            0
        };
        let last_iter = total_iters.min(first_iter.saturating_add(MAX_MERGE_UNROLL_ITERS));
        for iter in first_iter..last_iter {
            let iter_start = tr.delay_ms + iter as f64 * tr.duration_ms;
            if iter_start >= abs_end {
                break;
            }
            let alt_rev = tr.direction == WaapiDirection::Alternate && iter % 2 == 1;
            for kf in &tr.keyframes {
                let off = if alt_rev { 1.0 - kf.offset } else { kf.offset };
                let t_abs = iter_start + off * tr.duration_ms;
                if t_abs > abs_start && t_abs < abs_end {
                    out.push(t_abs - elapsed_ms);
                }
            }
            let iter_end = iter_start + tr.duration_ms;
            if iter_end > abs_start && iter_end < abs_end {
                out.push(iter_end - elapsed_ms);
            }
        }
    }
}

fn build_merged_window(
    kind: TransformGroupKind,
    inputs: &[ChannelInput],
    win_start_rel: f64,
    win_end_rel: f64,
    iterations: f64,
) -> MergedTrack {
    let duration_ms = (win_end_rel - win_start_rel).max(0.0);
    let mut times = Vec::with_capacity(64);
    times.push(win_start_rel);
    times.push(win_end_rel);
    for inp in inputs {
        if let Some((plan, elapsed)) = &inp.active {
            collect_timestamps_in_window(plan, *elapsed, win_start_rel, win_end_rel, &mut times);
        }
    }
    times.sort_by(|a, b| a.total_cmp(b));
    times.dedup_by(|a, b| (*a - *b).abs() < 1e-3);
    if times.len() > MAX_MERGED_STOPS {
        let mut thin = Vec::with_capacity(MAX_MERGED_STOPS);
        let last = times.len() - 1;
        for i in 0..MAX_MERGED_STOPS {
            let idx = i * last / (MAX_MERGED_STOPS - 1);
            thin.push(times[idx]);
        }
        times = thin;
    }

    let mut left_vals: Vec<(MotionChannel, f32)> = Vec::with_capacity(inputs.len());
    let mut right_vals: Vec<(MotionChannel, f32)> = Vec::with_capacity(inputs.len());
    let mut keyframes = Vec::with_capacity(times.len() + 8);
    let mut floor = 0.0_f64;
    let last_idx = times.len().saturating_sub(1);
    for (idx, &t_rel) in times.iter().enumerate() {
        let offset = if duration_ms > 0.0 {
            ((t_rel - win_start_rel) / duration_ms).clamp(floor, 1.0)
        } else {
            1.0
        };
        floor = offset;
        if idx == 0 {
            right_vals.clear();
            for inp in inputs {
                let val = match &inp.active {
                    Some((plan, elapsed)) => eval_plan_scalar_at_side(plan, *elapsed + t_rel, inp.current, false),
                    None => inp.current,
                };
                right_vals.push((inp.channel, val));
            }
            keyframes.push((offset, format_snapshot(kind, &right_vals)));
        } else if idx == last_idx {
            left_vals.clear();
            for inp in inputs {
                let val = match &inp.active {
                    Some((plan, elapsed)) => eval_plan_scalar_at_side(plan, *elapsed + t_rel, inp.current, true),
                    None => inp.current,
                };
                left_vals.push((inp.channel, val));
            }
            keyframes.push((offset, format_snapshot(kind, &left_vals)));
        } else {
            left_vals.clear();
            right_vals.clear();
            let mut has_step = false;
            for inp in inputs {
                let (lv, rv) = match &inp.active {
                    Some((plan, elapsed)) => (
                        eval_plan_scalar_at_side(plan, *elapsed + t_rel, inp.current, true),
                        eval_plan_scalar_at_side(plan, *elapsed + t_rel, inp.current, false),
                    ),
                    None => (inp.current, inp.current),
                };
                if (lv - rv).abs() > 1e-3 {
                    has_step = true;
                }
                left_vals.push((inp.channel, lv));
                right_vals.push((inp.channel, rv));
            }
            if has_step {
                keyframes.push((offset, format_snapshot(kind, &left_vals)));
            }
            keyframes.push((offset, format_snapshot(kind, &right_vals)));
        }
    }
    MergedTrack {
        delay_ms: win_start_rel,
        duration_ms,
        iterations,
        direction: WaapiDirection::Normal,
        fill: WaapiFill::Forwards,
        keyframes,
    }
}

/// Merges all bound channels in `inputs` for `kind` onto native CSS property tracks.
pub fn merge_transform_group(kind: TransformGroupKind, inputs: &[ChannelInput]) -> MergeOutcome {
    let property = kind.property();
    if inputs.is_empty() {
        return MergeOutcome::StaticHold { property, value: String::new() };
    }
    let animated: Vec<usize> = inputs
        .iter()
        .enumerate()
        .filter_map(|(i, inp)| inp.active.as_ref().filter(|(p, _)| !p.tracks.is_empty()).map(|_| i))
        .collect();

    // Case 1: 0 animated channels -> single static native hold.
    if animated.is_empty() {
        let vals: Vec<(MotionChannel, f32)> = inputs.iter().map(|i| (i.channel, i.current)).collect();
        return MergeOutcome::StaticHold { property, value: format_snapshot(kind, &vals) };
    }

    let rest_vals: Vec<(MotionChannel, f32)> =
        inputs.iter().map(|i| (i.channel, resting_scalar(i))).collect();
    let hold_value = format_snapshot(kind, &rest_vals);

    // Case 2: Single animated channel + static siblings -> exact lossless track passthrough
    // (preserving native WAAPI `iterations`, `direction: "alternate"`, and `seek_ms`).
    if animated.len() == 1
        && let Some((plan, seek_ms)) = inputs[animated[0]].active.as_ref()
    {
        let idx = animated[0];
        let mut scratch: Vec<(MotionChannel, f32)> =
            inputs.iter().map(|i| (i.channel, i.current)).collect();
        let tracks = plan
            .tracks
            .iter()
            .map(|tr| {
                let keyframes = tr
                    .keyframes
                    .iter()
                    .map(|kf| {
                        scratch[idx].1 = scalar_of(kf.value);
                        (kf.offset, format_snapshot(kind, &scratch))
                    })
                    .collect();
                MergedTrack {
                    delay_ms: tr.delay_ms,
                    duration_ms: tr.duration_ms,
                    iterations: tr.iterations,
                    direction: tr.direction,
                    fill: tr.fill,
                    keyframes,
                }
            })
            .collect();
        return MergeOutcome::Composited {
            property,
            tracks,
            hold_value,
            total_ms: plan.total_ms,
            seek_ms: *seek_ms,
        };
    }

    // Partition animated channels into finite vs infinite.
    let mut max_finite_rem = 0.0_f64;
    let mut inf_channels: Vec<(usize, f64, f64)> = Vec::new();
    for &i in &animated {
        let Some((plan, elapsed)) = inputs[i].active.as_ref() else {
            continue;
        };
        if plan.total_ms.is_finite() {
            max_finite_rem = max_finite_rem.max((plan.total_ms - *elapsed).max(0.0));
        } else if let Some((delay_ms, period_ms)) = infinite_track_info(plan) {
            inf_channels.push((i, (delay_ms - *elapsed).max(0.0), period_ms));
        } else {
            return MergeOutcome::FallbackCustomProps;
        }
    }

    // Case 3: 2+ finite animated channels -> ONE unified merged track on `[0, max_finite_rem]`.
    if inf_channels.is_empty() {
        if max_finite_rem <= 0.0 {
            return MergeOutcome::StaticHold { property, value: hold_value };
        }
        let track = build_merged_window(kind, inputs, 0.0, max_finite_rem, 1.0);
        return MergeOutcome::Composited {
            property,
            tracks: vec![track],
            hold_value,
            total_ms: max_finite_rem,
            seek_ms: 0.0,
        };
    }

    // Case 4 & 5: 1+ infinite channels. Compatible iff every infinite channel shares the same
    // effective period (within 0.5 ms); otherwise fall back ONLY this group to `--nv-mv-*`.
    let period = inf_channels[0].2;
    if inf_channels.iter().any(|&(_, _, p)| (p - period).abs() > 0.5) {
        return MergeOutcome::FallbackCustomProps;
    }
    let intro_end = inf_channels
        .iter()
        .fold(max_finite_rem, |acc, &(_, d, _)| acc.max(d));
    let mut tracks = Vec::with_capacity(2);
    if intro_end > 1e-3 {
        tracks.push(build_merged_window(kind, inputs, 0.0, intro_end, 1.0));
    }
    let mut loop_track = build_merged_window(kind, inputs, intro_end, intro_end + period, f64::INFINITY);
    // Only close tiny float seams for continuous loops (alternating or closed limit cycles);
    // never overwrite the final keyframe of a non-reversing (`reverse: false`) sawtooth repeat.
    let loop_continuous = inf_channels.iter().all(|&(i, _, _)| {
        inputs[i].active.as_ref().is_none_or(|(plan, elapsed)| {
            let start_v = eval_plan_scalar_at_side(plan, *elapsed + intro_end, inputs[i].current, false);
            let end_v = eval_plan_scalar_at_side(plan, *elapsed + intro_end + period, inputs[i].current, true);
            (start_v - end_v).abs() <= 1e-2
        })
    });
    if loop_continuous {
        let first = loop_track.keyframes.first().cloned();
        if let (Some(first), Some(last)) = (first, loop_track.keyframes.last_mut()) {
            last.1 = first.1;
        }
    }
    tracks.push(loop_track);
    MergeOutcome::Composited {
        property,
        tracks,
        hold_value,
        total_ms: f64::INFINITY,
        seek_ms: 0.0,
    }
}
