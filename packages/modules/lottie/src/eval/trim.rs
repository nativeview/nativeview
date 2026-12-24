//! Zero-allocation arc-length cubic-bezier trim paths (`tm`) with de Casteljau subdivision,
//! supporting both `Simultaneous` and `Individual` modes and wrap-around offset.

use crate::builder::LottieTrimMode;
use crate::eval::geometry::PathCmd;

/// One flattened cubic segment (lines are promoted to degenerate cubics) for exact trimming.
#[derive(Debug, Clone, Copy)]
pub(crate) struct TrimSeg {
    pub(crate) p0: [f32; 2],
    pub(crate) p1: [f32; 2],
    pub(crate) p2: [f32; 2],
    pub(crate) p3: [f32; 2],
    pub(crate) len: f32,
    pub(crate) subpath: u32,
}

/// Evaluates point on cubic bezier at parameter `t`.
#[inline]
fn cubic_eval(p0: [f32; 2], p1: [f32; 2], p2: [f32; 2], p3: [f32; 2], t: f32) -> [f32; 2] {
    let mt = 1.0 - t;
    let mt2 = mt * mt;
    let t2 = t * t;
    let a = mt2 * mt;
    let b = 3.0 * mt2 * t;
    let c = 3.0 * mt * t2;
    let d = t2 * t;
    [
        a * p0[0] + b * p1[0] + c * p2[0] + d * p3[0],
        a * p0[1] + b * p1[1] + c * p2[1] + d * p3[1],
    ]
}

/// Estimates cubic arc length via 8-step chord sum (fast, branchless, zero-alloc).
#[inline]
fn cubic_length(p0: [f32; 2], p1: [f32; 2], p2: [f32; 2], p3: [f32; 2]) -> f32 {
    let mut prev = p0;
    let mut sum = 0.0f32;
    const STEPS: usize = 8;
    for i in 1..=STEPS {
        let t = (i as f32) / (STEPS as f32);
        let cur = cubic_eval(p0, p1, p2, p3, t);
        let dx = cur[0] - prev[0];
        let dy = cur[1] - prev[1];
        sum += (dx * dx + dy * dy).sqrt();
        prev = cur;
    }
    sum
}

/// Splits a cubic bezier at `t` into `(left, right)` using de Casteljau's algorithm.
/// The four control points of a cubic Bézier.
type Cubic = ([f32; 2], [f32; 2], [f32; 2], [f32; 2]);

#[inline]
fn split_cubic(
    p0: [f32; 2],
    p1: [f32; 2],
    p2: [f32; 2],
    p3: [f32; 2],
    t: f32,
) -> (Cubic, Cubic) {
    let lerp = |a: [f32; 2], b: [f32; 2]| [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
    let q0 = lerp(p0, p1);
    let q1 = lerp(p1, p2);
    let q2 = lerp(p2, p3);
    let r0 = lerp(q0, q1);
    let r1 = lerp(q1, q2);
    let s = lerp(r0, r1);
    ((p0, q0, r0, s), (s, r1, q2, p3))
}

/// Extracts sub-cubic over `[t0, t1]` (`0 <= t0 <= t1 <= 1`).
#[inline]
fn sub_cubic(
    p0: [f32; 2],
    p1: [f32; 2],
    p2: [f32; 2],
    p3: [f32; 2],
    t0: f32,
    t1: f32,
) -> ([f32; 2], [f32; 2], [f32; 2], [f32; 2]) {
    let (_, right) = split_cubic(p0, p1, p2, p3, t0);
    let local_t1 = if (1.0 - t0).abs() > 1e-6 {
        ((t1 - t0) / (1.0 - t0)).clamp(0.0, 1.0)
    } else {
        1.0
    };
    let (mid, _) = split_cubic(right.0, right.1, right.2, right.3, local_t1);
    mid
}

fn emit_trimmed_range(segs: &[TrimSeg], range_start: f32, range_end: f32, out: &mut Vec<PathCmd>) {
    if range_end - range_start <= 1e-5 {
        return;
    }
    let mut acc = 0.0f32;
    let mut pen_open = false;
    let mut last_subpath = u32::MAX;

    for seg in segs {
        let seg_start = acc;
        let seg_end = acc + seg.len;
        acc = seg_end;
        if seg.len <= 1e-6 || seg_end <= range_start || seg_start >= range_end {
            if seg_start >= range_end {
                break;
            }
            pen_open = false;
            continue;
        }
        let t0 = ((range_start - seg_start) / seg.len).clamp(0.0, 1.0);
        let t1 = ((range_end - seg_start) / seg.len).clamp(0.0, 1.0);
        let (a, b, c, d) = sub_cubic(seg.p0, seg.p1, seg.p2, seg.p3, t0, t1);
        if !pen_open || last_subpath != seg.subpath {
            out.push(PathCmd::MoveTo(a[0], a[1]));
            pen_open = true;
            last_subpath = seg.subpath;
        }
        out.push(PathCmd::CubicTo(b[0], b[1], c[0], c[1], d[0], d[1]));
    }
}

/// Applies Lottie trim path (`start_pct`, `end_pct` in `0..100`, `offset_deg`) to `input` into
/// `out` using reusable `seg_buf` and `subpath_ranges` scratch vectors (0 heap allocations once warm).
pub(crate) fn apply_trim_path(
    input: &[PathCmd],
    start_pct: f32,
    end_pct: f32,
    offset_deg: f32,
    mode: LottieTrimMode,
    seg_buf: &mut Vec<TrimSeg>,
    subpath_ranges: &mut Vec<(usize, usize, f32)>,
    out: &mut Vec<PathCmd>,
) {
    out.clear();
    let s_raw = start_pct.clamp(0.0, 100.0) * 0.01;
    let e_raw = end_pct.clamp(0.0, 100.0) * 0.01;
    let lo = s_raw.min(e_raw);
    let hi = s_raw.max(e_raw);
    if (hi - lo) <= 1e-5 {
        return;
    }
    if (hi - lo) >= 1.0 - 1e-5 {
        out.extend_from_slice(input);
        return;
    }

    let off = (offset_deg / 360.0).rem_euclid(1.0);
    let a = (lo + off).rem_euclid(1.0);
    let b = (hi + off).rem_euclid(1.0);

    // Flatten input path commands into TrimSeg list grouped by subpath.
    seg_buf.clear();
    subpath_ranges.clear();
    let mut cur = [0.0f32; 2];
    let mut start_pt = [0.0f32; 2];
    let mut has_pen = false;
    let mut sub_idx = 0u32;
    let mut sub_start = 0usize;
    let mut sub_len = 0.0f32;

    let flush_subpath = |seg_buf: &Vec<TrimSeg>,
                         subpath_ranges: &mut Vec<(usize, usize, f32)>,
                         sub_start: &mut usize,
                         sub_len: &mut f32,
                         sub_idx: &mut u32| {
        if seg_buf.len() > *sub_start {
            subpath_ranges.push((*sub_start, seg_buf.len(), *sub_len));
            *sub_start = seg_buf.len();
            *sub_len = 0.0;
            *sub_idx += 1;
        }
    };

    for &cmd in input {
        match cmd {
            PathCmd::MoveTo(x, y) => {
                flush_subpath(
                    seg_buf,
                    subpath_ranges,
                    &mut sub_start,
                    &mut sub_len,
                    &mut sub_idx,
                );
                cur = [x, y];
                start_pt = cur;
                has_pen = true;
            }
            PathCmd::LineTo(x, y) => {
                if !has_pen {
                    cur = [x, y];
                    start_pt = cur;
                    has_pen = true;
                    continue;
                }
                let p0 = cur;
                let p3 = [x, y];
                let dx = p3[0] - p0[0];
                let dy = p3[1] - p0[1];
                let len = (dx * dx + dy * dy).sqrt();
                if len > 1e-6 {
                    let p1 = [p0[0] + dx / 3.0, p0[1] + dy / 3.0];
                    let p2 = [p0[0] + dx * (2.0 / 3.0), p0[1] + dy * (2.0 / 3.0)];
                    seg_buf.push(TrimSeg {
                        p0,
                        p1,
                        p2,
                        p3,
                        len,
                        subpath: sub_idx,
                    });
                    sub_len += len;
                }
                cur = p3;
            }
            PathCmd::CubicTo(x1, y1, x2, y2, x3, y3) => {
                if !has_pen {
                    cur = [x3, y3];
                    start_pt = cur;
                    has_pen = true;
                    continue;
                }
                let p0 = cur;
                let p1 = [x1, y1];
                let p2 = [x2, y2];
                let p3 = [x3, y3];
                let len = cubic_length(p0, p1, p2, p3);
                if len > 1e-6 {
                    seg_buf.push(TrimSeg {
                        p0,
                        p1,
                        p2,
                        p3,
                        len,
                        subpath: sub_idx,
                    });
                    sub_len += len;
                }
                cur = p3;
            }
            PathCmd::Close => {
                if has_pen {
                    let dx = start_pt[0] - cur[0];
                    let dy = start_pt[1] - cur[1];
                    let len = (dx * dx + dy * dy).sqrt();
                    if len > 1e-6 {
                        let p0 = cur;
                        let p3 = start_pt;
                        let p1 = [p0[0] + dx / 3.0, p0[1] + dy / 3.0];
                        let p2 = [p0[0] + dx * (2.0 / 3.0), p0[1] + dy * (2.0 / 3.0)];
                        seg_buf.push(TrimSeg {
                            p0,
                            p1,
                            p2,
                            p3,
                            len,
                            subpath: sub_idx,
                        });
                        sub_len += len;
                    }
                    cur = start_pt;
                }
                flush_subpath(
                    seg_buf,
                    subpath_ranges,
                    &mut sub_start,
                    &mut sub_len,
                    &mut sub_idx,
                );
                has_pen = false;
            }
        }
    }
    flush_subpath(
        seg_buf,
        subpath_ranges,
        &mut sub_start,
        &mut sub_len,
        &mut sub_idx,
    );

    if seg_buf.is_empty() {
        return;
    }

    match mode {
        LottieTrimMode::Simultaneous => {
            for &(s_idx, e_idx, total_len) in subpath_ranges.iter() {
                if total_len <= 1e-6 {
                    continue;
                }
                let slice = &seg_buf[s_idx..e_idx];
                if a < b {
                    emit_trimmed_range(slice, a * total_len, b * total_len, out);
                } else {
                    emit_trimmed_range(slice, a * total_len, total_len, out);
                    emit_trimmed_range(slice, 0.0, b * total_len, out);
                }
            }
        }
        LottieTrimMode::Individual => {
            let total_len: f32 = subpath_ranges.iter().map(|r| r.2).sum();
            if total_len <= 1e-6 {
                return;
            }
            if a < b {
                emit_trimmed_range(seg_buf, a * total_len, b * total_len, out);
            } else {
                emit_trimmed_range(seg_buf, a * total_len, total_len, out);
                emit_trimmed_range(seg_buf, 0.0, b * total_len, out);
            }
        }
    }
}
