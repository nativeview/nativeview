//! Zero-allocation keyframe track, property slot override, gradient stop, dash pattern,
//! layer transform chain, and morphed bezier path evaluation.

use nativeview_abi::{ColorRgba, Key64};

use crate::eval::geometry::{solve_cubic_bezier_easing, Affine2D, PathCmd};
use crate::eval::{GradientStop, LottieEvalOptions};
use crate::format::LottieSectionOffsets;
use crate::policy::{
    LOTTIE_DASH_WORDS, LOTTIE_GRADIENT_WORDS, LOTTIE_KEYFRAME_WORDS, LOTTIE_LAYER_WORDS,
    LOTTIE_MAX_PARENT_DEPTH, LOTTIE_NONE_INDEX, LOTTIE_PATH_KF_WORDS, LOTTIE_SLOT_COLOR,
    LOTTIE_SLOT_SCALAR, LOTTIE_SLOT_VEC2, LOTTIE_SLOT_VEC4, LOTTIE_SLOT_WORDS, LOTTIE_TRACK_WORDS,
};

const KEY_COLOR_PRIMARY: Key64 = Key64::of("color.primary");

pub(crate) fn resolve_layer_transform(
    words: &[u32],
    off: &LottieSectionOffsets,
    layer_idx: usize,
    frame: f32,
    parent_xf: Affine2D,
    parent_op: f32,
    opts: LottieEvalOptions<'_>,
) -> (Affine2D, f32) {
    let mut chain = [0usize; LOTTIE_MAX_PARENT_DEPTH + 1];
    let mut len = 0usize;
    let mut cur = layer_idx;
    loop {
        chain[len] = cur;
        len += 1;
        let lb = off.layers + cur * LOTTIE_LAYER_WORDS;
        let p = words[lb + 1];
        if p == LOTTIE_NONE_INDEX || len > LOTTIE_MAX_PARENT_DEPTH {
            break;
        }
        cur = p as usize;
    }

    let mut xf = parent_xf;
    for i in (0..len).rev() {
        let li = chain[i];
        let lb = off.layers + li * LOTTIE_LAYER_WORDS;
        let anchor = eval_track_2d(words, off, words[lb + 5], frame, [0.0, 0.0], opts);
        let pos = eval_track_2d(words, off, words[lb + 6], frame, [0.0, 0.0], opts);
        let scale = eval_track_2d(words, off, words[lb + 7], frame, [100.0, 100.0], opts);
        let rot = eval_track_1d(words, off, words[lb + 8], frame, 0.0, opts);
        xf = xf.mul(Affine2D::from_lottie_transform(anchor, pos, scale, rot));
    }

    let lb = off.layers + layer_idx * LOTTIE_LAYER_WORDS;
    let own_op =
        (eval_track_1d(words, off, words[lb + 9], frame, 100.0, opts) * 0.01).clamp(0.0, 1.0);
    (xf, parent_op * own_op)
}

#[inline]
pub(crate) fn eval_track_1d(
    words: &[u32],
    off: &LottieSectionOffsets,
    track_id: u32,
    frame: f32,
    default: f32,
    opts: LottieEvalOptions<'_>,
) -> f32 {
    if track_id == LOTTIE_NONE_INDEX {
        return default;
    }
    eval_track(words, off, track_id as usize, frame, opts, true).0[0]
}

#[inline]
pub(crate) fn eval_track_2d(
    words: &[u32],
    off: &LottieSectionOffsets,
    track_id: u32,
    frame: f32,
    default: [f32; 2],
    opts: LottieEvalOptions<'_>,
) -> [f32; 2] {
    if track_id == LOTTIE_NONE_INDEX {
        return default;
    }
    let v = eval_track(words, off, track_id as usize, frame, opts, true).0;
    [v[0], v[1]]
}

/// Evaluates a normalized RGBA color track (`[r, g, b, a]` in `0.0..=1.0`).
///
/// Non-overridden 3-component RGB tracks default `a = 1.0`. Color slot overrides and
/// `opts.primary_color` preserve their alpha channel so callers can multiply it with opacity.
#[inline]
pub(crate) fn eval_track_color(
    words: &[u32],
    off: &LottieSectionOffsets,
    track_id: u32,
    frame: f32,
    default: [f32; 4],
    opts: LottieEvalOptions<'_>,
) -> [f32; 4] {
    if track_id == LOTTIE_NONE_INDEX {
        return default;
    }
    let (v, has_alpha) = eval_track(words, off, track_id as usize, frame, opts, true);
    [v[0], v[1], v[2], if has_alpha { v[3] } else { 1.0 }]
}

#[inline]
fn slot_override_compatible(ov_kind: u32, slot_kind: u32, dims: usize) -> bool {
    match dims {
        1 => ov_kind == LOTTIE_SLOT_SCALAR,
        2 => ov_kind == LOTTIE_SLOT_VEC2,
        3 | 4 => {
            matches!(ov_kind, LOTTIE_SLOT_COLOR | LOTTIE_SLOT_VEC4)
                && matches!(slot_kind, LOTTIE_SLOT_COLOR | LOTTIE_SLOT_VEC4)
        }
        _ => false,
    }
}

fn eval_track(
    words: &[u32],
    off: &LottieSectionOffsets,
    track_idx: usize,
    frame: f32,
    opts: LottieEvalOptions<'_>,
    allow_slot: bool,
) -> ([f32; 4], bool) {
    let tb = off.tracks + track_idx * LOTTIE_TRACK_WORDS;
    let dims = words[tb] as usize;
    let slot_idx = words[tb + 3];
    if allow_slot && slot_idx != LOTTIE_NONE_INDEX {
        let sb = off.slots + (slot_idx as usize) * LOTTIE_SLOT_WORDS;
        let key = Key64(u64::from(words[sb]) | (u64::from(words[sb + 1]) << 32));
        let slot_kind = words[sb + 2];
        let default_track = words[sb + 3];

        // 1. Explicit NVLS slot override (only when kind matches track dimensionality).
        if let Some(slots) = opts.slots
            && let Some((ov_kind, vals)) = slots.get(key)
            && slot_override_compatible(ov_kind, slot_kind, dims)
        {
            let has_alpha = matches!(ov_kind, LOTTIE_SLOT_COLOR | LOTTIE_SLOT_VEC4);
            return (vals, has_alpha);
        }

        // 2. Convenience `primary_color` override for `"color.primary"`.
        if key == KEY_COLOR_PRIMARY
            && dims >= 3
            && let Some(c) = opts.primary_color
        {
            return (
                [
                    f32::from(c.r) / 255.0,
                    f32::from(c.g) / 255.0,
                    f32::from(c.b) / 255.0,
                    f32::from(c.a) / 255.0,
                ],
                true,
            );
        }

        // 3. Slot's `default_track` evaluated with `allow_slot = false`.
        if default_track != LOTTIE_NONE_INDEX && (default_track as usize) != track_idx {
            let dt_idx = default_track as usize;
            let dt_dims = words[off.tracks + dt_idx * LOTTIE_TRACK_WORDS] as usize;
            if dt_dims >= dims.min(3) {
                return eval_track(words, off, dt_idx, frame, opts, false);
            }
        }
    }

    let first = words[tb + 1] as usize;
    let kf_count = words[tb + 2] as usize;
    let mut out = [0.0f32; 4];

    if kf_count == 0 {
        for (i, slot) in out.iter_mut().enumerate().take(dims) {
            *slot = f32::from_bits(words[off.floats + first + i]);
        }
        return (out, dims >= 4);
    }

    let first_kb = off.keyframes + first * LOTTIE_KEYFRAME_WORDS;
    let t0 = f32::from_bits(words[first_kb]);
    if frame <= t0 || kf_count == 1 {
        let vo = words[first_kb + 1] as usize;
        for (i, slot) in out.iter_mut().enumerate().take(dims) {
            *slot = f32::from_bits(words[off.floats + vo + i]);
        }
        return (out, dims >= 4);
    }

    let last_kb = off.keyframes + (first + kf_count - 1) * LOTTIE_KEYFRAME_WORDS;
    let t_last = f32::from_bits(words[last_kb]);
    if frame >= t_last {
        let vo = words[last_kb + 1] as usize;
        for (i, slot) in out.iter_mut().enumerate().take(dims) {
            *slot = f32::from_bits(words[off.floats + vo + i]);
        }
        return (out, dims >= 4);
    }

    let mut lo = 0usize;
    let mut hi = kf_count - 1;
    while lo + 1 < hi {
        let mid = (lo + hi) >> 1;
        let tm = f32::from_bits(words[off.keyframes + (first + mid) * LOTTIE_KEYFRAME_WORDS]);
        if tm <= frame {
            lo = mid;
        } else {
            hi = mid;
        }
    }

    let k0 = off.keyframes + (first + lo) * LOTTIE_KEYFRAME_WORDS;
    let k1 = off.keyframes + (first + lo + 1) * LOTTIE_KEYFRAME_WORDS;
    let ta = f32::from_bits(words[k0]);
    let tb_t = f32::from_bits(words[k1]);
    let vo0 = words[k0 + 1] as usize;
    let vo1 = words[k1 + 1] as usize;
    let hold = (words[k0 + 6] & 1) != 0;

    if hold || (tb_t - ta).abs() <= 1e-6 {
        for (i, slot) in out.iter_mut().enumerate().take(dims) {
            *slot = f32::from_bits(words[off.floats + vo0 + i]);
        }
        return (out, dims >= 4);
    }

    let u = ((frame - ta) / (tb_t - ta)).clamp(0.0, 1.0);
    let eased = solve_cubic_bezier_easing(
        u,
        f32::from_bits(words[k0 + 2]),
        f32::from_bits(words[k0 + 3]),
        f32::from_bits(words[k0 + 4]),
        f32::from_bits(words[k0 + 5]),
    );

    for (i, slot) in out.iter_mut().enumerate().take(dims) {
        let a = f32::from_bits(words[off.floats + vo0 + i]);
        let b = f32::from_bits(words[off.floats + vo1 + i]);
        *slot = a + (b - a) * eased;
    }
    (out, dims >= 4)
}

#[inline]
fn push_stop(out: &mut Vec<GradientStop>, offset: f32, r: f32, g: f32, b: f32, a: f32, op_mul: f32) {
    let alpha = ((a.clamp(0.0, 1.0) * op_mul * 255.0).round()).clamp(0.0, 255.0) as u8;
    out.push(GradientStop {
        offset: offset.clamp(0.0, 1.0),
        color: ColorRgba::rgba(
            (r.clamp(0.0, 1.0) * 255.0).round() as u8,
            (g.clamp(0.0, 1.0) * 255.0).round() as u8,
            (b.clamp(0.0, 1.0) * 255.0).round() as u8,
            alpha,
        ),
    });
}

/// Evaluates static or keyframed gradient stops into `out` with zero allocations once warm.
pub(crate) fn eval_gradient_stops(
    words: &[u32],
    off: &LottieSectionOffsets,
    grad_idx: usize,
    frame: f32,
    opacity_mul: f32,
    out: &mut Vec<GradientStop>,
) -> (usize, usize) {
    let stop_start = out.len();
    let gb = off.gradients + grad_idx * LOTTIE_GRADIENT_WORDS;
    let stop_count = words[gb] as usize;
    let first = words[gb + 1] as usize;
    let kf_count = words[gb + 2] as usize;

    let emit_from_float_off = |foff: usize, out: &mut Vec<GradientStop>| {
        for i in 0..stop_count {
            let b = off.floats + foff + i * 5;
            push_stop(
                out,
                f32::from_bits(words[b]),
                f32::from_bits(words[b + 1]),
                f32::from_bits(words[b + 2]),
                f32::from_bits(words[b + 3]),
                f32::from_bits(words[b + 4]),
                opacity_mul,
            );
        }
    };

    if kf_count == 0 {
        emit_from_float_off(first, out);
        return (stop_start, out.len());
    }

    let first_kb = off.keyframes + first * LOTTIE_KEYFRAME_WORDS;
    let t0 = f32::from_bits(words[first_kb]);
    if frame <= t0 || kf_count == 1 {
        emit_from_float_off(words[first_kb + 1] as usize, out);
        return (stop_start, out.len());
    }

    let last_kb = off.keyframes + (first + kf_count - 1) * LOTTIE_KEYFRAME_WORDS;
    let t_last = f32::from_bits(words[last_kb]);
    if frame >= t_last {
        emit_from_float_off(words[last_kb + 1] as usize, out);
        return (stop_start, out.len());
    }

    let mut lo = 0usize;
    let mut hi = kf_count - 1;
    while lo + 1 < hi {
        let mid = (lo + hi) >> 1;
        let tm = f32::from_bits(words[off.keyframes + (first + mid) * LOTTIE_KEYFRAME_WORDS]);
        if tm <= frame {
            lo = mid;
        } else {
            hi = mid;
        }
    }

    let k0 = off.keyframes + (first + lo) * LOTTIE_KEYFRAME_WORDS;
    let k1 = off.keyframes + (first + lo + 1) * LOTTIE_KEYFRAME_WORDS;
    let ta = f32::from_bits(words[k0]);
    let tb_t = f32::from_bits(words[k1]);
    let vo0 = words[k0 + 1] as usize;
    let vo1 = words[k1 + 1] as usize;
    let hold = (words[k0 + 6] & 1) != 0;

    if hold || (tb_t - ta).abs() <= 1e-6 {
        emit_from_float_off(vo0, out);
        return (stop_start, out.len());
    }

    let u = ((frame - ta) / (tb_t - ta)).clamp(0.0, 1.0);
    let eased = solve_cubic_bezier_easing(
        u,
        f32::from_bits(words[k0 + 2]),
        f32::from_bits(words[k0 + 3]),
        f32::from_bits(words[k0 + 4]),
        f32::from_bits(words[k0 + 5]),
    );

    for i in 0..stop_count {
        let b0 = off.floats + vo0 + i * 5;
        let b1 = off.floats + vo1 + i * 5;
        let lerp_at = |c: usize| {
            let a = f32::from_bits(words[b0 + c]);
            let b = f32::from_bits(words[b1 + c]);
            a + (b - a) * eased
        };
        push_stop(
            out,
            lerp_at(0),
            lerp_at(1),
            lerp_at(2),
            lerp_at(3),
            lerp_at(4),
            opacity_mul,
        );
    }

    (stop_start, out.len())
}

/// Evaluates stroke dash intervals (scaled by `scale`, guaranteed even count and positive sum)
/// and dash offset into `out` with zero allocations once warm.
#[allow(clippy::too_many_arguments)]
pub(crate) fn eval_dashes(
    words: &[u32],
    off: &LottieSectionOffsets,
    first_dash: usize,
    dash_count: usize,
    dash_offset_track: u32,
    frame: f32,
    scale: f32,
    opts: LottieEvalOptions<'_>,
    out: &mut Vec<f32>,
) -> (usize, usize, f32) {
    if dash_count == 0 {
        return (0, 0, 0.0);
    }
    let dash_start = out.len();
    let mut sum = 0.0f32;
    for i in 0..dash_count {
        let db = off.dashes + (first_dash + i) * LOTTIE_DASH_WORDS;
        let tid = words[db + 1];
        let val = (eval_track_1d(words, off, tid, frame, 0.0, opts) * scale).max(0.0);
        sum += val;
        out.push(val);
    }
    if sum <= 1e-4 {
        out.truncate(dash_start);
        return (0, 0, 0.0);
    }
    // Guarantee even-length interval array (required by Skia PathEffect::dash and Canvas2D parity).
    let raw_len = out.len() - dash_start;
    if !raw_len.is_multiple_of(2) {
        for i in 0..raw_len {
            let v = out[dash_start + i];
            out.push(v);
        }
    }
    let dash_offset = eval_track_1d(words, off, dash_offset_track, frame, 0.0, opts) * scale;
    (dash_start, out.len(), dash_offset)
}

pub(crate) fn emit_path_kfs(
    words: &[u32],
    off: &LottieSectionOffsets,
    first_pk: usize,
    cnt_pk: usize,
    frame: f32,
    xf: Affine2D,
    out: &mut Vec<PathCmd>,
) {
    if cnt_pk == 0 {
        return;
    }

    let emit_single = |pk_idx: usize, out: &mut Vec<PathCmd>| {
        let pb = off.path_kfs + pk_idx * LOTTIE_PATH_KF_WORDS;
        let n = words[pb + 1] as usize;
        if n == 0 {
            return;
        }
        let fo = words[pb + 2] as usize;
        let closed = (words[pb + 7] & 2) != 0;
        let v = |i: usize| -> [f32; 6] {
            let b = off.floats + fo + i * 6;
            [
                f32::from_bits(words[b]),
                f32::from_bits(words[b + 1]),
                f32::from_bits(words[b + 2]),
                f32::from_bits(words[b + 3]),
                f32::from_bits(words[b + 4]),
                f32::from_bits(words[b + 5]),
            ]
        };
        let first = v(0);
        let p0 = xf.transform_point(first[0], first[1]);
        out.push(PathCmd::MoveTo(p0[0], p0[1]));
        let seg_count = if closed { n } else { n.saturating_sub(1) };
        for i in 0..seg_count {
            let a = v(i);
            let b = v((i + 1) % n);
            emit_bezier_seg(a, b, xf, out);
        }
        if closed {
            out.push(PathCmd::Close);
        }
    };

    if cnt_pk == 1 {
        emit_single(first_pk, out);
        return;
    }

    let t_first = f32::from_bits(words[off.path_kfs + first_pk * LOTTIE_PATH_KF_WORDS]);
    if frame <= t_first {
        emit_single(first_pk, out);
        return;
    }
    let last_idx = first_pk + cnt_pk - 1;
    let t_last = f32::from_bits(words[off.path_kfs + last_idx * LOTTIE_PATH_KF_WORDS]);
    if frame >= t_last {
        emit_single(last_idx, out);
        return;
    }

    let mut lo = 0usize;
    let mut hi = cnt_pk - 1;
    while lo + 1 < hi {
        let mid = (lo + hi) >> 1;
        let tm = f32::from_bits(words[off.path_kfs + (first_pk + mid) * LOTTIE_PATH_KF_WORDS]);
        if tm <= frame {
            lo = mid;
        } else {
            hi = mid;
        }
    }

    let idx0 = first_pk + lo;
    let idx1 = idx0 + 1;
    let p0b = off.path_kfs + idx0 * LOTTIE_PATH_KF_WORDS;
    let p1b = off.path_kfs + idx1 * LOTTIE_PATH_KF_WORDS;
    let n0 = words[p0b + 1] as usize;
    let n1 = words[p1b + 1] as usize;
    let hold = (words[p0b + 7] & 1) != 0;
    let ta = f32::from_bits(words[p0b]);
    let tb = f32::from_bits(words[p1b]);

    if hold || n0 == 0 || n0 != n1 || (tb - ta).abs() <= 1e-6 {
        emit_single(idx0, out);
        return;
    }

    let u = ((frame - ta) / (tb - ta)).clamp(0.0, 1.0);
    let eased = solve_cubic_bezier_easing(
        u,
        f32::from_bits(words[p0b + 3]),
        f32::from_bits(words[p0b + 4]),
        f32::from_bits(words[p0b + 5]),
        f32::from_bits(words[p0b + 6]),
    );
    let fo0 = words[p0b + 2] as usize;
    let fo1 = words[p1b + 2] as usize;
    let closed = (words[p0b + 7] & 2) != 0;

    let lerp_v = |i: usize| -> [f32; 6] {
        let b0 = off.floats + fo0 + i * 6;
        let b1 = off.floats + fo1 + i * 6;
        let mut r = [0.0f32; 6];
        for c in 0..6 {
            let a = f32::from_bits(words[b0 + c]);
            let b = f32::from_bits(words[b1 + c]);
            r[c] = a + (b - a) * eased;
        }
        r
    };

    let first = lerp_v(0);
    let sp = xf.transform_point(first[0], first[1]);
    out.push(PathCmd::MoveTo(sp[0], sp[1]));
    let seg_count = if closed { n0 } else { n0.saturating_sub(1) };
    for i in 0..seg_count {
        let a = lerp_v(i);
        let b = lerp_v((i + 1) % n0);
        emit_bezier_seg(a, b, xf, out);
    }
    if closed {
        out.push(PathCmd::Close);
    }
}

#[inline]
fn emit_bezier_seg(a: [f32; 6], b: [f32; 6], xf: Affine2D, out: &mut Vec<PathCmd>) {
    let straight = a[4].abs() < 1e-5
        && a[5].abs() < 1e-5
        && b[2].abs() < 1e-5
        && b[3].abs() < 1e-5;
    if straight {
        let p = xf.transform_point(b[0], b[1]);
        out.push(PathCmd::LineTo(p[0], p[1]));
    } else {
        let c1 = xf.transform_point(a[0] + a[4], a[1] + a[5]);
        let c2 = xf.transform_point(b[0] + b[2], b[1] + b[3]);
        let p = xf.transform_point(b[0], b[1]);
        out.push(PathCmd::CubicTo(c1[0], c1[1], c2[0], c2[1], p[0], p[1]));
    }
}
