//! Evaluation-time C1 burst clustering, isolated display-frame beat detection,
//! and causal digitizer-period reconstruction.

use super::kernel::{MIN_US, Mark, RAW_MASK, RECENT_US, RingSlice, smooth_drop};
use super::lsq::solve_lsq1;

/// Maximum inter-bucket gap (us) eligible as an isolated 2x display-frame skip.
pub(super) const FRAME_BEAT_MAX_US: u64 = 36_000;
/// Lower bound (us) where intra-cluster gaps retain full burst confidence.
pub(super) const B_LO_US: f64 = 1_100.0;
/// Evaluation-time clustering cut (us): gaps `< B_CUT_US` cluster into a burst.
pub(super) const B_CUT_US: u64 = 1_800;
/// Upper bound (us) where inter-cluster gaps retain full burst confidence.
pub(super) const B_HI_US: f64 = 2_000.0;
/// Microsecond rounding tolerance for integer-truncated host timestamps.
const CAUSAL_EPS_US: f64 = 2.0;
/// Maximum transient burst clusters across a 116 ms eviction window (`116_000 / 1_800 + 2 = 66`, with headroom).
pub(super) const MAX_BUCKETS: usize = 68;
const MAX_LP: usize = 2 * MAX_BUCKETS;
/// Fast-path stack buffer size covering `m <= 16` buckets without zeroing `MAX_LP`.
const FAST_LP: usize = 32;

/// Fast-path transient bucket buffer size covering `<= 16` clusters (`60..144 Hz`, `1000 Hz`).
pub(super) const FAST_BUCKETS: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(super) struct Bucket {
    pub(super) first_us: u64, pub(super) last_us: u64,
    pub(super) first_idx: u64, pub(super) last_idx: u64,
    pub(super) first_pos: f32, pub(super) last_pos: f32,
    pub(super) max_intra: u32,
}
impl Bucket {
    pub(super) const ZERO: Self = Self::single(0.0, 0, 0);
    pub(super) const fn single(pos: f32, us: u64, idx: u64) -> Self {
        Self { first_us: us, last_us: us, first_idx: idx, last_idx: idx, first_pos: pos, last_pos: pos, max_intra: 0 }
    }
    pub(super) const fn count(self) -> u64 { self.last_idx.saturating_sub(self.first_idx).saturating_add(1) }
}

#[derive(Debug, Clone, Copy)]
pub(super) struct ClusterResult {
    pub(super) len: usize, pub(super) has_burst: bool, pub(super) max_intra: u64, pub(super) min_inter: u64,
}
impl ClusterResult {
    /// C1 clustering confidence that smoothly reaches `0.0` at `B_CUT_US` from both sides.
    pub(super) fn confidence(self) -> f64 {
        smooth_drop(self.max_intra as f64, B_LO_US, B_CUT_US as f64)
            * (1.0 - smooth_drop(self.min_inter as f64, B_CUT_US as f64, B_HI_US))
    }
    /// Summarizes a pre-clustered slice `&buckets[..]` in O(m) without re-scanning raw samples.
    pub(super) fn from_buckets(buckets: &[Bucket]) -> Self {
        let len = buckets.len();
        if len == 0 { return Self { len: 0, has_burst: false, max_intra: 0, min_inter: u64::MAX }; }
        let (mut has_burst, mut max_intra, mut min_inter) = (false, 0u64, u64::MAX);
        for (k, &b) in buckets.iter().enumerate() {
            if b.last_idx > b.first_idx { has_burst = true; let mi = u64::from(b.max_intra); if mi > max_intra { max_intra = mi; } }
            if k > 0 { let inter = b.first_us.saturating_sub(buckets[k - 1].last_us); if inter < min_inter { min_inter = inter; } }
        }
        Self { len, has_burst, max_intra, min_inter }
    }
}

#[derive(Debug, Clone, Copy)]
pub(super) struct FrameBeat {
    pub(super) frame_us: f64, pub(super) skip_count: usize, pub(super) first_skip: usize,
    pub(super) last_skip: usize, pub(super) full_gaps: usize,
    pub(super) lead_1x_w: f64, pub(super) lead_2x_w: f64, pub(super) confidence: f64,
}

/// Clusters consecutive raw samples separated by `< B_CUT_US` into transient
/// stack buckets without mutating or flattening the underlying ring buffer.
pub(super) fn cluster_samples(
    samples: RingSlice<'_>,
    first_idx: u64,
    out: &mut [Bucket],
) -> ClusterResult {
    let (buf, head, n, base_us) = samples.raw_parts();
    if n == 0 || out.is_empty() {
        return ClusterResult { len: 0, has_burst: false, max_intra: 0, min_inter: u64::MAX };
    }
    let mut m = 0usize;
    let s0 = buf[head & RAW_MASK];
    let mut prev_rel = u64::from(s0.rel_us);
    let mut cur = Bucket::single(s0.pos, base_us.saturating_add(prev_rel), first_idx);
    let (mut max_intra, mut min_inter, mut has_burst) = (0u64, u64::MAX, false);
    for i in 1..n {
        let s = buf[(head + i) & RAW_MASK];
        let cur_rel = u64::from(s.rel_us);
        let dt = cur_rel.saturating_sub(prev_rel);
        let idx = first_idx.saturating_add(i as u64);
        if dt < B_CUT_US {
            (cur.last_pos, cur.last_us, cur.last_idx) = (s.pos, base_us.saturating_add(cur_rel), idx);
            let dt32 = dt as u32;
            if dt32 > cur.max_intra { cur.max_intra = dt32; }
            if dt > max_intra { max_intra = dt; }
            has_burst = true;
        } else {
            if m + 1 >= out.len() { return ClusterResult { len: 0, has_burst: false, max_intra: 0, min_inter: 0 }; }
            out[m] = cur;
            m += 1;
            if dt < min_inter { min_inter = dt; }
            cur = Bucket::single(s.pos, base_us.saturating_add(cur_rel), idx);
        }
        prev_rel = cur_rel;
    }
    out[m] = cur;
    ClusterResult { len: m + 1, has_burst, max_intra, min_inter }
}

/// Detects an isolated 1x/2x display-frame quantization beat (Windows 15.625 ms /
/// integer-ms ticks + 60 Hz, sub-display-rate sensors, or an early final lift
/// flush) using immediate-neighbor degree-0 displacement consistency and C1
/// leading-gap weighting.
pub(super) fn frame_beat(buckets: &[Bucket], prev: Mark) -> Option<FrameBeat> {
    let m = buckets.len();
    if m < 4 { return None; }
    let n_gaps = m - 1;
    let (mut gaps, mut dps) = ([0u64; MAX_BUCKETS], [0.0f64; MAX_BUCKETS]);
    let (mut min_g, mut min_all, mut max_gap) = (u64::MAX, u64::MAX, 0u64);
    for k in 0..n_gaps {
        let (b0, b1) = (buckets[k], buckets[k + 1]);
        let g = b1.first_us.saturating_sub(b0.first_us);
        gaps[k] = g;
        dps[k] = (f64::from(b1.last_pos) - f64::from(b0.last_pos)).abs();
        if g < min_all { min_all = g; }
        if g > max_gap { max_gap = g; }
        if k + 1 < n_gaps && g < min_g { min_g = g; }
    }
    if min_g == 0 || min_g == u64::MAX || max_gap > FRAME_BEAT_MAX_US { return None; }
    let gap_gate = 1.0 - smooth_drop(min_all as f64, B_CUT_US as f64, 3_500.0);
    if gap_gate <= 0.0 { return None; }

    let (mut sum_1x, mut w_1x) = (0.0f64, 0.0f64);
    for &g in &gaps[..(n_gaps - 1)] {
        let w = smooth_drop(g as f64 / (min_g as f64), 1.15, 1.35);
        sum_1x += w * (g as f64);
        w_1x += w;
    }
    let w_last = smooth_drop((gaps[n_gaps - 1] as f64 / (min_g as f64) - 1.0).abs(), 0.05, 0.15);
    sum_1x += w_last * (gaps[n_gaps - 1] as f64);
    w_1x += w_last;
    let f = if w_1x > 0.0 { sum_1x / w_1x } else { min_g as f64 };

    let (mut one_x, mut skips) = ([false; MAX_BUCKETS], [0usize; MAX_BUCKETS]);
    let (mut n_one_x, mut skip_count, mut prev_skip, mut conf) = (0usize, 0usize, false, gap_gate);
    for k in 0..(n_gaps - 1) {
        let r = gaps[k] as f64 / f;
        if r <= 1.15 {
            prev_skip = false;
            one_x[k] = true;
            n_one_x += 1;
            conf = conf.min(smooth_drop((r - 1.0).abs(), 0.05, 0.15));
        } else if (1.915..=2.17).contains(&r) {
            if prev_skip { return None; }
            skips[skip_count] = k;
            skip_count += 1;
            prev_skip = true;
            conf = conf
                .min(smooth_drop((2.0 - r).max(0.0), 0.05, 0.085))
                .min(smooth_drop((r - 2.0).max(0.0), 0.10, 0.17));
        } else { return None; }
    }

    let last_k = n_gaps - 1;
    let last_r = gaps[last_k] as f64 / f;
    let mut early_last = false;
    if last_r < 0.85 {
        early_last = true;
        conf = conf.min(smooth_drop(last_r, 0.75, 0.85));
    } else if last_r <= 1.15 {
        one_x[last_k] = true;
        n_one_x += 1;
        conf = conf.min(smooth_drop((last_r - 1.0).abs(), 0.05, 0.15));
    } else if (1.915..=2.17).contains(&last_r) {
        if prev_skip { return None; }
        skips[skip_count] = last_k;
        skip_count += 1;
        conf = conf
            .min(smooth_drop((2.0 - last_r).max(0.0), 0.05, 0.085))
            .min(smooth_drop((last_r - 2.0).max(0.0), 0.10, 0.17));
    } else { return None; }

    if (skip_count == 0 && !early_last) || n_one_x == 0 || conf <= 0.0 { return None; }

    let adj_dp_conf = |idx: usize| -> f64 {
        let dp = dps[idx];
        if dp <= 0.0 { return 0.0; }
        let (mut best, mut found) = (1.0f64, false);
        if idx > 0 && one_x[idx - 1] && dps[idx - 1] > 0.0 {
            let r = (dp / dps[idx - 1]).max(dps[idx - 1] / dp);
            best = best.min(smooth_drop(r, 1.15, 1.45));
            found = true;
        }
        if idx + 1 < n_gaps && one_x[idx + 1] && dps[idx + 1] > 0.0 {
            let r = (dp / dps[idx + 1]).max(dps[idx + 1] / dp);
            best = best.min(smooth_drop(r, 1.15, 1.45));
            found = true;
        }
        if found { best } else { 0.0 }
    };

    for &si in &skips[..skip_count] { conf = conf.min(adj_dp_conf(si)); }
    if early_last { conf = conf.min(adj_dp_conf(last_k)); }
    conf = conf.min(smooth_drop(max_gap as f64, 34_000.0, FRAME_BEAT_MAX_US as f64));
    if conf <= 0.0 { return None; }

    let full_gaps = n_gaps - usize::from(early_last);
    let first_skip = if skip_count > 0 { skips[0] } else { 0 };
    let last_skip = if skip_count > 0 { skips[skip_count - 1] } else { 0 };
    let (mut lead_1x_w, mut lead_2x_w) = (0.0f64, 0.0f64);
    let b0 = buckets[0];
    let lg = b0.first_us.saturating_sub(prev.us);
    let ldp = (f64::from(b0.last_pos) - f64::from(prev.pos)).abs();
    let lr = lg as f64 / f;
    let mut first_1x_dp = 0.0;
    for k in 0..n_gaps {
        if one_x[k] && dps[k] > 0.0 { first_1x_dp = dps[k]; break; }
    }
    if first_1x_dp > 0.0 && ldp > 0.0 {
        let dp_w = smooth_drop((ldp / first_1x_dp).max(first_1x_dp / ldp), 1.15, 1.35);
        let lg_w = smooth_drop(lg as f64, 34_000.0, FRAME_BEAT_MAX_US as f64);
        lead_1x_w = dp_w * lg_w * smooth_drop((lr - 1.0).abs(), 0.05, 0.15);
        if skip_count > 0 && skips[0] > 0 {
            lead_2x_w = dp_w * lg_w * smooth_drop((lr - 2.0).abs(), 0.05, 0.15);
        }
    }

    Some(FrameBeat {
        frame_us: f, skip_count, first_skip, last_skip, full_gaps, lead_1x_w, lead_2x_w,
        confidence: conf,
    })
}

fn ols_slope(buckets: &[Bucket], base_idx: u64, base_us: u64, use_last: bool) -> Option<f64> {
    let n = buckets.len();
    if n == 0 { return None; }
    let (mut sx, mut sy) = (0.0, 0.0);
    for b in buckets {
        let (x, y) = if use_last {
            (b.last_idx.saturating_sub(base_idx) as f64, b.last_us.saturating_sub(base_us) as f64)
        } else {
            (b.first_idx.saturating_sub(base_idx) as f64, b.first_us.saturating_sub(base_us) as f64)
        };
        sx += x;
        sy += y;
    }
    let inv = 1.0 / (n as f64);
    let (mx, my) = (sx * inv, sy * inv);
    let (mut num, mut den) = (0.0, 0.0);
    for b in buckets {
        let (x, y) = if use_last {
            (b.last_idx.saturating_sub(base_idx) as f64, b.last_us.saturating_sub(base_us) as f64)
        } else {
            (b.first_idx.saturating_sub(base_idx) as f64, b.first_us.saturating_sub(base_us) as f64)
        };
        let dx = x - mx;
        num += dx * (y - my);
        den += dx * dx;
    }
    if den <= 0.0 || num <= 0.0 { None } else { Some(num / den) }
}

fn beat_period(frame: f64, skip_count: usize, first_skip: usize, last_skip: usize, full_gaps: usize) -> f64 {
    if skip_count >= 2 && last_skip > first_skip {
        frame * (1.0 + ((skip_count - 1) as f64) / ((last_skip - first_skip) as f64))
    } else if skip_count == 1 {
        let run = first_skip.max(full_gaps.saturating_sub(1).saturating_sub(first_skip));
        let eff = full_gaps.min(run.saturating_add(2)).max(2);
        let r_max = (1.0 / (eff as f64)).min(0.5);
        frame * (1.0 + r_max.powf(1.38))
    } else {
        frame
    }
}

/// Solves `max_{il > iu} (lo - hi) / (il - iu)` and `min_{iu > il} (hi - lo) / (iu - il)`
/// over non-decreasing index slices, using in-place dedup and a convex-hull vertex
/// reduction (`O(|H_L| * |H_U|)` over hull vertices, fallback to deduped scan when
/// infeasible) for `> 16` constraints.
fn solve_lp_bounds(lowers: &mut [(u64, f64)], uppers: &mut [(u64, f64)]) -> Option<(f64, f64)> {
    fn scan(ls: &[(u64, f64)], us: &[(u64, f64)]) -> Option<(f64, f64)> {
        let (mut ts_min, mut ts_max) = (0.0f64, f64::INFINITY);
        for &(il, lo) in ls {
            for &(iu, hi) in us {
                if iu > il {
                    let v = (hi - lo) / (iu.saturating_sub(il) as f64);
                    if v < ts_max { ts_max = v; }
                } else if il > iu {
                    let v = (lo - hi) / (il.saturating_sub(iu) as f64);
                    if v > ts_min { ts_min = v; }
                } else if lo > hi { return None; }
            }
        }
        Some((ts_min, ts_max))
    }
    if lowers.len() <= 16 && uppers.len() <= 16 { return scan(lowers, uppers); }

    fn dedup_in_place(buf: &mut [(u64, f64)], keep_max: bool) -> usize {
        let mut n = 0usize;
        for i in 0..buf.len() {
            let (x, y) = buf[i];
            if n > 0 && buf[n - 1].0 == x {
                if keep_max { if y > buf[n - 1].1 { buf[n - 1].1 = y; } }
                else if y < buf[n - 1].1 { buf[n - 1].1 = y; }
            } else { buf[n] = (x, y); n += 1; }
        }
        n
    }
    fn hull(src: &[(u64, f64)], upper: bool, out: &mut [(u64, f64)]) -> usize {
        let mut n = 0usize;
        for &(x3, y3) in src {
            while n >= 2 {
                let ((x1, y1), (x2, y2)) = (out[n - 2], out[n - 1]);
                let lhs = (x2.saturating_sub(x1) as f64) * (y3 - y1);
                let rhs = (y2 - y1) * (x3.saturating_sub(x1) as f64);
                if (upper && lhs >= rhs) || (!upper && lhs <= rhs) { n -= 1; } else { break; }
            }
            out[n] = (x3, y3);
            n += 1;
        }
        n
    }

    let (n_dl, n_dh) = (dedup_in_place(lowers, true), dedup_in_place(uppers, false));
    let (d_lo, d_hi) = (&lowers[..n_dl], &uppers[..n_dh]);
    let (mut i, mut j) = (0usize, 0usize);
    while i < n_dl && j < n_dh {
        if d_lo[i].0 == d_hi[j].0 {
            if d_lo[i].1 > d_hi[j].1 { return None; }
            i += 1; j += 1;
        } else if d_lo[i].0 < d_hi[j].0 { i += 1; } else { j += 1; }
    }
    let (ts_min, ts_max) = if n_dl <= FAST_LP && n_dh <= FAST_LP {
        let (mut h_lo, mut h_hi) = ([(0u64, 0.0f64); FAST_LP], [(0u64, 0.0f64); FAST_LP]);
        let (n_hl, n_hh) = (hull(d_lo, true, &mut h_lo), hull(d_hi, false, &mut h_hi));
        scan(&h_lo[..n_hl], &h_hi[..n_hh])?
    } else {
        let (mut h_lo, mut h_hi) = ([(0u64, 0.0f64); MAX_LP], [(0u64, 0.0f64); MAX_LP]);
        let (n_hl, n_hh) = (hull(d_lo, true, &mut h_lo), hull(d_hi, false, &mut h_hi));
        scan(&h_lo[..n_hl], &h_hi[..n_hh])?
    };
    if ts_min <= ts_max { Some((ts_min, ts_max)) } else { scan(d_lo, d_hi) }
}

#[allow(clippy::too_many_arguments)]
fn fill_and_solve_lp(
    buckets: &[Bucket], prev_first_us: u64, base_us: u64, base_idx: u64,
    start_stamped: bool, tick: f64, lowers: &mut [(u64, f64)], uppers: &mut [(u64, f64)],
) -> Option<(f64, f64)> {
    let m = buckets.len();
    let (mut n_low, mut n_up) = (0usize, 0usize);
    for (k, b) in buckets.iter().enumerate() {
        let (fu, lu) = (b.first_us.saturating_sub(base_us) as f64, b.last_us.saturating_sub(base_us) as f64);
        let (a, c) = (b.first_idx.saturating_sub(base_idx), b.last_idx.saturating_sub(base_idx));
        if !start_stamped {
            let prev = if k == 0 { prev_first_us } else { buckets[k - 1].first_us };
            let b_span = b.last_us.saturating_sub(b.first_us);
            let w_c = if b_span <= 500 { 0.0 } else { 1.0 - smooth_drop(b_span as f64, 500.0, (MIN_US / 2) as f64) };
            let lo_cont = prev.max(b.first_us.saturating_sub(RECENT_US));
            let lo_a = prev.saturating_sub(base_us) as f64 + w_c * (lo_cont.saturating_sub(prev) as f64);
            if n_low < lowers.len() { lowers[n_low] = (a, lo_a - CAUSAL_EPS_US); n_low += 1; }
            if n_up < uppers.len() { uppers[n_up] = (a, fu + CAUSAL_EPS_US); n_up += 1; }
            if c > a && n_up < uppers.len() { uppers[n_up] = (c, lu + CAUSAL_EPS_US); n_up += 1; }
            let done = fu + w_c * (lu - fu);
            if n_low < lowers.len() { lowers[n_low] = (c.saturating_add(1), done - CAUSAL_EPS_US); n_low += 1; }
        } else {
            if n_low < lowers.len() { lowers[n_low] = (a, fu - CAUSAL_EPS_US); n_low += 1; }
            if c > a && n_low < lowers.len() { lowers[n_low] = (c, lu - CAUSAL_EPS_US); n_low += 1; }
            if k > 0 && a > 0 && n_up < uppers.len() { uppers[n_up] = (a.saturating_sub(1), fu + CAUSAL_EPS_US); n_up += 1; }
            let next_fu = if k + 1 < m { buckets[k + 1].first_us.saturating_sub(base_us) as f64 } else { f64::INFINITY };
            if n_up < uppers.len() { uppers[n_up] = (c, (fu + tick).min(next_fu) + CAUSAL_EPS_US); n_up += 1; }
        }
    }
    solve_lp_bounds(&mut lowers[..n_low], &mut uppers[..n_up])
}

/// Reconstructs a constant-rate digitizer period `T_s` and its C1 feasibility
/// confidence `(T_s, confidence)` from causal bucket timestamp/count bounds.
pub(super) fn fit_causal_period(
    buckets: &[Bucket], prev_first_us: u64, start_stamped: bool, has_burst: bool, beat: Option<FrameBeat>,
) -> Option<(f64, f64)> {
    let m = buckets.len();
    if !(2..=MAX_BUCKETS).contains(&m) { return None; }
    let (base_us, base_idx) = (prev_first_us.min(buckets[0].first_us), buckets[0].first_idx);
    let n0 = buckets[0].last_idx.saturating_sub(buckets[0].first_idx);
    let (mut max_int, mut max_c, mut n_multi) = (0u64, 0u64, 0usize);
    for (k, b) in buckets.iter().enumerate() {
        let c = b.count();
        if c > max_c { max_c = c; }
        if c >= 2 { n_multi += 1; }
        if m >= 3 && k >= 1 && k + 1 < m { let d = c.saturating_sub(1); if d > max_int { max_int = d; } }
    }
    let gap_end = if m >= 3 { m - 1 } else { m };
    let (mut tick_int, mut max_gap) = (f64::INFINITY, 0.0f64);
    for k in 1..m {
        let g = buckets[k].first_us.saturating_sub(buckets[k - 1].first_us) as f64;
        if g > max_gap { max_gap = g; }
        if k < gap_end && g < tick_int { tick_int = g; }
    }
    let drop0 = m >= 3 && n0 < max_int && max_int >= 2;
    let (tick, tick_conf) = if start_stamped {
        let s0 = usize::from(drop0);
        let mut t = f64::INFINITY;
        for k in (s0 + 1)..m { let g = buckets[k].first_us.saturating_sub(buckets[k - 1].first_us) as f64; if g < t { t = g; } }
        if !t.is_finite() || t <= 0.0 { return None; }
        let tc = smooth_drop(t.max(tick_int), 34_000.0, FRAME_BEAT_MAX_US as f64);
        if tc <= 0.0 { return None; }
        (t, tc)
    } else if has_burst && m >= 3 && tick_int.is_finite() {
        let tc = smooth_drop(tick_int, 34_000.0, FRAME_BEAT_MAX_US as f64);
        if tc <= 0.0 { return None; }
        (0.0, tc)
    } else { (0.0, 1.0) };

    let (ts_min, ts_max) = if m <= 16 {
        let (mut lo, mut hi) = ([(0u64, 0.0f64); FAST_LP], [(0u64, 0.0f64); FAST_LP]);
        fill_and_solve_lp(buckets, prev_first_us, base_us, base_idx, start_stamped, tick, &mut lo, &mut hi)?
    } else {
        let (mut lo, mut hi) = ([(0u64, 0.0f64); MAX_LP], [(0u64, 0.0f64); MAX_LP]);
        fill_and_solve_lp(buckets, prev_first_us, base_us, base_idx, start_stamped, tick, &mut lo, &mut hi)?
    };
    if !ts_max.is_finite() || ts_max <= 0.0 { return None; }
    let lp_conf = if ts_min <= ts_max { 1.0 } else { smooth_drop(ts_min / ts_max, 1.00, 1.20) };
    if lp_conf <= 0.0 { return None; }

    let (lo_c, hi_c, mid) = (ts_min.min(ts_max), ts_min.max(ts_max), 0.5 * (ts_min + ts_max));
    let end_ols = |bs: &[Bucket]| -> f64 {
        ols_slope(bs, base_idx, base_us, true).or_else(|| ols_slope(bs, base_idx, base_us, false)).unwrap_or(mid)
    };
    let ols = if !has_burst {
        if let Some(b) = beat {
            let t0 = beat_period(b.frame_us, b.skip_count, b.first_skip, b.last_skip, b.full_gaps);
            let off = usize::from(b.skip_count > 0);
            let t1 = beat_period(b.frame_us, b.skip_count, b.first_skip + off, b.last_skip + off, b.full_gaps + 1);
            let t2 = beat_period(b.frame_us, b.skip_count + 1, 0, if b.skip_count > 0 { b.last_skip + 1 } else { 0 }, b.full_gaps + 1);
            t0 + b.lead_1x_w * (t1 - t0) + b.lead_2x_w * (t2 - t0)
        } else { mid }
    } else if !start_stamped && m == 2 {
        let (b0, b1) = (buckets[0], buckets[1]);
        let burst_w = smooth_drop(b0.last_us.saturating_sub(b0.first_us) as f64, 500.0, (MIN_US / 2) as f64)
            .min(smooth_drop(b1.last_us.saturating_sub(b1.first_us) as f64, 500.0, (MIN_US / 2) as f64));
        let (base_ols, n0c, n1c) = (end_ols(buckets), b0.count(), b1.count());
        let (df, f0) = (b1.first_us.saturating_sub(b0.first_us) as f64, b0.first_us.saturating_sub(prev_first_us) as f64);
        if burst_w > 0.0 && n0c.abs_diff(n1c) == 1 && df > 0.0 && f0 > 0.0 {
            let (r0, r1) = (f0 / (n0c as f64), df / (n1c as f64));
            let mut pb = smooth_drop((r0 / r1).max(r1 / r0), 1.02, 1.24);
            if n0c > n1c { pb *= 0.56 * smooth_drop(f0, RECENT_US as f64, 22_000.0); }
            let avg_ols = df / (0.5 * (n0c.saturating_add(n1c) as f64));
            base_ols + burst_w * ((pb * base_ols + (1.0 - pb) * avg_ols) - base_ols)
        } else { base_ols }
    } else if start_stamped && drop0 {
        ols_slope(&buckets[1..], base_idx, base_us, false).or_else(|| ols_slope(buckets, base_idx, base_us, false)).unwrap_or(mid)
    } else if !start_stamped {
        if (3..=4).contains(&m) && max_c <= 2 && max_gap > 0.0 {
            let b0_fu = buckets[0].first_us.saturating_sub(base_us) as f64;
            let mut hi_eff = hi_c.min(max_gap);
            for b in &buckets[1..m] {
                let c_k = b.last_idx.saturating_sub(base_idx);
                if c_k > 0 {
                    let lu_k = b.last_us.saturating_sub(base_us) as f64;
                    hi_eff = hi_eff.min((lu_k - (b0_fu - max_gap)) / (c_k as f64));
                }
            }
            let w_lo = if n_multi >= 2 { 0.52 } else { 0.48 };
            w_lo * lo_c + (1.0 - w_lo) * hi_eff.max(lo_c)
        } else { end_ols(buckets) }
    } else if (3..=4).contains(&m) && max_c <= 2 && max_gap > 0.0 {
        let lo_eff = lo_c.max(tick / (max_c as f64));
        let w_lo = if n_multi >= 2 { 0.52 } else { 0.48 };
        w_lo * lo_eff + (1.0 - w_lo) * hi_c.min(max_gap).max(lo_eff)
    } else {
        ols_slope(buckets, base_idx, base_us, false).or_else(|| ols_slope(buckets, base_idx, base_us, true)).unwrap_or(mid)
    };
    let ts = ols.clamp(lo_c, hi_c);
    if ts <= 0.0 || !ts.is_finite() { return None; }

    let mut conf = lp_conf.min(tick_conf);
    if has_burst {
        let mut ref_gap = u64::MAX;
        for k in 1..gap_end { let g = buckets[k].first_us.saturating_sub(buckets[k - 1].last_us); if g < ref_gap { ref_gap = g; } }
        if ref_gap > 0 && ref_gap < u64::MAX {
            let edge = |b: &Bucket| if start_stamped { (b.first_us, b.first_idx) } else { (b.last_us, b.last_idx) };
            for k in 1..m {
                let gap = buckets[k].first_us.saturating_sub(buckets[k - 1].last_us) as f64;
                let check_w = 1.0 - smooth_drop(gap / (ref_gap as f64), 1.08, 1.22);
                if check_w <= 0.0 { continue; }
                let mut ts_check = ts;
                if k >= 2 {
                    let ((t0, i0), (t1, i1)) = (edge(&buckets[0]), edge(&buckets[k - 1]));
                    let (dt, dn) = (t1.saturating_sub(t0) as f64, i1.saturating_sub(i0));
                    if dt > 0.0 && dn >= (k - 1) as u64 { ts_check = ts_check.min(dt / (dn as f64)); }
                }
                if k + 3 <= m {
                    let ((t0, i0), (t1, i1)) = (edge(&buckets[k]), edge(&buckets[m - 2]));
                    let (dt, dn) = (t1.saturating_sub(t0) as f64, i1.saturating_sub(i0));
                    if dt > 0.0 && dn >= (m - 2 - k) as u64 { ts_check = ts_check.min(dt / (dn as f64)); }
                }
                let nk = (if start_stamped {
                    let n_prev = buckets[k - 1].count();
                    if k == 1 { n_prev.max(buckets[k].count()) } else { n_prev }
                } else { buckets[k].count() }) as f64;
                conf = conf.min(1.0 - check_w * (1.0 - smooth_drop(gap / ts_check, nk + 0.50, nk + 0.80)));
                if conf <= 0.0 { return None; }
            }
        }
        for k in 0..m {
            let b_span = buckets[k].last_us.saturating_sub(buckets[k].first_us);
            if b_span > 500 {
                let gap = if k == 0 {
                    buckets[1].first_us.saturating_sub(buckets[0].last_us)
                } else {
                    buckets[k].first_us.saturating_sub(buckets[k - 1].last_us)
                } as f64;
                let w_sep = 1.0 - smooth_drop(b_span as f64, 500.0, 1_500.0);
                let sep_ok = 1.0 - smooth_drop(gap / (b_span as f64), 1.5, 3.0);
                conf = conf.min(1.0 - w_sep * (1.0 - sep_ok));
                if m == 2 {
                    let nk = if start_stamped { buckets[0].count() } else { buckets[1].count() } as f64;
                    conf = conf.min(1.0 - w_sep * (1.0 - smooth_drop(gap / ts, nk + 0.50, nk + 0.80)));
                }
                if k >= 1 {
                    let w_c = 1.0 - smooth_drop(b_span as f64, 500.0, (MIN_US / 2) as f64);
                    conf = conf.min(1.0 - w_c * (1.0 - smooth_drop(gap / (b_span as f64), 4.5, 6.0)));
                }
                if conf <= 0.0 { return None; }
            }
        }
        let avg_intra = |b: Bucket| -> (f64, f64) {
            let steps = b.last_idx.saturating_sub(b.first_idx);
            if steps > 0 {
                let dp = (f64::from(b.last_pos) - f64::from(b.first_pos)).abs() / (steps as f64);
                let dt = b.last_us.saturating_sub(b.first_us) as f64 / (steps as f64);
                (dp, dt)
            } else { (0.0, 0.0) }
        };
        let (mut all_dp, mut all_dt, mut all_v) = (0.0f64, 0.0f64, 0.0f64);
        for &b in buckets {
            let (dp, dt) = avg_intra(b);
            if dp > all_dp { all_dp = dp; }
            if dt > all_dt { all_dt = dt; }
            if dt > 0.0 {
                let v = dp / dt;
                if v > all_v { all_v = v; }
            }
        }
        for k in 1..m {
            let (b0, b1) = (buckets[k - 1], buckets[k]);
            let gap = b1.first_us.saturating_sub(b0.last_us) as f64;
            let dp_inter = (f64::from(b1.first_pos) - f64::from(b0.last_pos)).abs();
            let ((dp0, dt0), (dp1, dt1)) = (avg_intra(b0), avg_intra(b1));
            let pair_dp = dp0.max(dp1);
            let (dp_ref, dt_ref, v_ref) = if pair_dp > 0.0 {
                let v0 = if dt0 > 0.0 { dp0 / dt0 } else { 0.0 };
                let v1 = if dt1 > 0.0 { dp1 / dt1 } else { 0.0 };
                (pair_dp, dt0.max(dt1), v0.max(v1))
            } else {
                (all_dp, all_dt, all_v)
            };
            if dp_ref > 0.0 && dt_ref > 125.0 && gap > 0.0 {
                let w_dt = 1.0 - smooth_drop(dt_ref, 125.0, 240.0);
                let v_inter = dp_inter / gap;
                let w_cont = if v_ref > 0.0 { 1.0 - smooth_drop(v_inter / v_ref, 0.35, 0.60) } else { 0.0 };
                let drop_pen = 1.0 - smooth_drop(dp_inter / dp_ref, 1.45, 1.90);
                conf = conf.min(1.0 - w_dt * w_cont * drop_pen);
                let max_s = b0.last_us.saturating_sub(b0.first_us).max(b1.last_us.saturating_sub(b1.first_us));
                if max_s > 450 {
                    let w_drop = 1.0 - smooth_drop(max_s as f64, 450.0, 900.0);
                    conf = conf.min(1.0 - w_drop * (1.0 - smooth_drop(dp_inter / dp_ref, 1.75, 2.50)));
                }
                if conf <= 0.0 { return None; }
            }
        }
    }
    Some((ts, conf))
}

/// Evaluates LSQ1 velocity on reconstructed constant-period causal bucket endpoints.
/// Because `ts[i] == d_i * period`, time-axis and index-axis curvature are identical,
/// avoiding a redundant `poly23_signal` pass.
pub(super) fn eval_causal_work(work: &[Bucket], period: f64) -> f64 {
    if work.len() <= 16 {
        let (mut ps, mut ts) = ([0.0f64; FAST_LP], [0.0f64; FAST_LP]);
        eval_causal_with_bufs(work, period, &mut ps, &mut ts)
    } else {
        let (mut ps, mut ts) = ([0.0f64; MAX_LP], [0.0f64; MAX_LP]);
        eval_causal_with_bufs(work, period, &mut ps, &mut ts)
    }
}

fn eval_causal_with_bufs(work: &[Bucket], period: f64, ps: &mut [f64], ts: &mut [f64]) -> f64 {
    let (mut n, base_idx) = (0usize, work[0].first_idx);
    for b in work {
        if n < ps.len() {
            let d = b.first_idx.saturating_sub(base_idx) as f64;
            (ps[n], ts[n]) = (f64::from(b.first_pos), d * period);
            n += 1;
        }
        if b.last_idx > b.first_idx && n < ps.len() {
            let d = b.last_idx.saturating_sub(base_idx) as f64;
            (ps[n], ts[n]) = (f64::from(b.last_pos), d * period);
            n += 1;
        }
    }
    solve_lsq1(&ps[..n], &ts[..n], None, false, false, false, 0.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::kernel::{RAW_CAP, RawSample};
    #[test]
    fn cluster_samples_handles_sixty_six_buckets_inside_evict_window() {
        let mut ring = [RawSample::ZERO; RAW_CAP];
        for (i, slot) in ring.iter_mut().take(66).enumerate() {
            *slot = RawSample { pos: i as f32, rel_us: (i as u32) * (B_CUT_US as u32) };
        }
        let mut buckets = [Bucket::ZERO; MAX_BUCKETS];
        assert_eq!(cluster_samples(RingSlice::new(&ring, 0, 66, 0), 0, &mut buckets).len, 66);
    }
}
