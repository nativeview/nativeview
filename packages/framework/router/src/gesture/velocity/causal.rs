//! Evaluation-time C1 burst clustering, isolated display-frame beat detection,
//! and causal digitizer-period reconstruction.

use super::lsq::{MIN_US, Mark, RAW_CAP, RECENT_US, smooth_drop, solve_lsq1};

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
/// Maximum transient burst clusters across a 100 ms window (`100_000 / 1_800 < 64`).
pub(super) const MAX_BUCKETS: usize = 64;
const MAX_LP: usize = 2 * MAX_BUCKETS;

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(super) struct Bucket {
    pub(super) first_pos: f32,
    pub(super) last_pos: f32,
    pub(super) first_us: u64,
    pub(super) last_us: u64,
    pub(super) first_idx: u64,
    pub(super) last_idx: u64,
}

impl Bucket {
    pub(super) const ZERO: Self = Self::single(0.0, 0, 0);
    pub(super) const fn single(pos: f32, us: u64, idx: u64) -> Self {
        Self { first_pos: pos, last_pos: pos, first_us: us, last_us: us, first_idx: idx, last_idx: idx }
    }
    pub(super) const fn count(self) -> u64 { self.last_idx.saturating_sub(self.first_idx).saturating_add(1) }
}

#[derive(Debug, Clone, Copy)]
pub(super) struct ClusterResult {
    pub(super) len: usize,
    pub(super) has_burst: bool,
    pub(super) max_intra: u64,
    pub(super) min_inter: u64,
}

impl ClusterResult {
    /// C1 clustering confidence that smoothly reaches `0.0` at `B_CUT_US` from both sides.
    pub(super) fn confidence(self) -> f64 {
        smooth_drop(self.max_intra as f64, B_LO_US, B_CUT_US as f64)
            * (1.0 - smooth_drop(self.min_inter as f64, B_CUT_US as f64, B_HI_US))
    }
}

#[derive(Debug, Clone, Copy)]
pub(super) struct FrameBeat {
    pub(super) frame_us: f64,
    pub(super) skip_count: usize,
    pub(super) first_skip: usize,
    pub(super) last_skip: usize,
    pub(super) full_gaps: usize,
    pub(super) lead_1x_w: f64,
    pub(super) lead_2x_w: f64,
    pub(super) confidence: f64,
}

/// Clusters consecutive raw samples separated by `< B_CUT_US` into transient
/// stack buckets without mutating the underlying lossless ring buffer.
pub(super) fn cluster_samples(
    samples: &[Mark],
    first_idx: u64,
    out: &mut [Bucket; MAX_BUCKETS],
) -> ClusterResult {
    if samples.is_empty() {
        return ClusterResult { len: 0, has_burst: false, max_intra: 0, min_inter: u64::MAX };
    }
    let mut m = 0usize;
    let mut cur = Bucket::single(samples[0].pos, samples[0].us, first_idx);
    let (mut max_intra, mut min_inter, mut has_burst) = (0u64, u64::MAX, false);
    for i in 1..samples.len() {
        let dt = samples[i].us.saturating_sub(samples[i - 1].us);
        let idx = first_idx.saturating_add(i as u64);
        if dt < B_CUT_US {
            cur.last_pos = samples[i].pos;
            cur.last_us = samples[i].us;
            cur.last_idx = idx;
            max_intra = max_intra.max(dt);
            has_burst = true;
        } else {
            if m + 1 >= MAX_BUCKETS {
                return ClusterResult { len: 0, has_burst: false, max_intra: 0, min_inter: 0 };
            }
            out[m] = cur;
            m += 1;
            min_inter = min_inter.min(dt);
            cur = Bucket::single(samples[i].pos, samples[i].us, idx);
        }
    }
    out[m] = cur;
    m += 1;
    ClusterResult { len: m, has_burst, max_intra, min_inter }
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
        min_all = min_all.min(g);
        max_gap = max_gap.max(g);
        if k + 1 < n_gaps { min_g = min_g.min(g); }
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
    let first_1x_dp = (0..n_gaps).find(|&k| one_x[k] && dps[k] > 0.0).map_or(0.0, |k| dps[k]);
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
    let xy = |b: &Bucket| if use_last {
        (b.last_idx.saturating_sub(base_idx) as f64, b.last_us.saturating_sub(base_us) as f64)
    } else {
        (b.first_idx.saturating_sub(base_idx) as f64, b.first_us.saturating_sub(base_us) as f64)
    };
    let inv = 1.0 / (buckets.len() as f64);
    let (sx, sy) = buckets.iter().fold((0.0, 0.0), |(ax, ay), b| { let (x, y) = xy(b); (ax + x, ay + y) });
    let (mx, my) = (sx * inv, sy * inv);
    let (num, den) = buckets.iter().fold((0.0, 0.0), |(n, d), b| {
        let (x, y) = xy(b);
        let dx = x - mx;
        (n + dx * (y - my), d + dx * dx)
    });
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
/// over non-decreasing index slices, using a bit-exact O(m) convex-hull fast path for
/// large bucket counts (`> 16`) when feasible.
fn solve_lp_bounds(lowers: &[(u64, f64)], uppers: &[(u64, f64)]) -> Option<(f64, f64)> {
    let scan = |ls: &[(u64, f64)], us: &[(u64, f64)]| -> Option<(f64, f64)> {
        let (mut ts_min, mut ts_max) = (0.0f64, f64::INFINITY);
        for &(il, lo) in ls {
            for &(iu, hi) in us {
                if iu > il { ts_max = ts_max.min((hi - lo) / (iu.saturating_sub(il) as f64)); }
                else if il > iu { ts_min = ts_min.max((lo - hi) / (il.saturating_sub(iu) as f64)); }
                else if lo > hi { return None; }
            }
        }
        Some((ts_min, ts_max))
    };
    if lowers.len() <= 16 && uppers.len() <= 16 { return scan(lowers, uppers); }

    let dedup = |src: &[(u64, f64)], keep_max: bool, out: &mut [(u64, f64); MAX_LP]| -> usize {
        let mut n = 0usize;
        for &(x, y) in src {
            if n > 0 && out[n - 1].0 == x {
                if keep_max { out[n - 1].1 = out[n - 1].1.max(y); }
                else { out[n - 1].1 = out[n - 1].1.min(y); }
            } else { out[n] = (x, y); n += 1; }
        }
        n
    };
    let hull = |src: &[(u64, f64)], upper: bool, out: &mut [(u64, f64); MAX_LP]| -> usize {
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
    };

    let (mut d_lo, mut d_hi) = ([(0u64, 0.0f64); MAX_LP], [(0u64, 0.0f64); MAX_LP]);
    let (n_dl, n_dh) = (dedup(lowers, true, &mut d_lo), dedup(uppers, false, &mut d_hi));
    let (mut i, mut j) = (0usize, 0usize);
    while i < n_dl && j < n_dh {
        if d_lo[i].0 == d_hi[j].0 {
            if d_lo[i].1 > d_hi[j].1 { return None; }
            i += 1; j += 1;
        } else if d_lo[i].0 < d_hi[j].0 { i += 1; } else { j += 1; }
    }
    let (mut h_lo, mut h_hi) = ([(0u64, 0.0f64); MAX_LP], [(0u64, 0.0f64); MAX_LP]);
    let (n_hl, n_hh) = (hull(&d_lo[..n_dl], true, &mut h_lo), hull(&d_hi[..n_dh], false, &mut h_hi));
    let (ts_min, ts_max) = scan(&h_lo[..n_hl], &h_hi[..n_hh])?;
    if ts_min <= ts_max { Some((ts_min, ts_max)) } else { scan(&d_lo[..n_dl], &d_hi[..n_dh]) }
}

/// Reconstructs a constant-rate digitizer period `T_s` and its C1 feasibility
/// confidence `(T_s, confidence)` from causal bucket timestamp/count bounds.
pub(super) fn fit_causal_period(
    buckets: &[Bucket],
    prev_first_us: u64,
    start_stamped: bool,
    has_burst: bool,
    beat: Option<FrameBeat>,
) -> Option<(f64, f64)> {
    let m = buckets.len();
    if !(2..=MAX_BUCKETS).contains(&m) { return None; }
    let (base_us, base_idx) = (prev_first_us.min(buckets[0].first_us), buckets[0].first_idx);
    let (mut lowers, mut uppers) = ([(0u64, 0.0f64); MAX_LP], [(0u64, 0.0f64); MAX_LP]);
    let (mut n_low, mut n_up) = (0usize, 0usize);
    let push = |buf: &mut [(u64, f64); MAX_LP], n: &mut usize, idx: u64, val: f64| {
        if *n < MAX_LP {
            buf[*n] = (idx, val);
            *n += 1;
        }
    };

    let n0 = buckets[0].last_idx.saturating_sub(buckets[0].first_idx);
    let max_int = if m >= 3 {
        buckets[1..(m - 1)].iter().map(|b| b.last_idx.saturating_sub(b.first_idx)).max().unwrap_or(0)
    } else { 0 };
    let gap_end = if m >= 3 { m - 1 } else { m };
    let tick_int = buckets[..gap_end]
        .windows(2)
        .map(|w| w[1].first_us.saturating_sub(w[0].first_us) as f64)
        .fold(f64::INFINITY, f64::min);

    let (tick, tick_conf) = if start_stamped {
        let tick_slice = if m >= 3 && n0 < max_int { &buckets[1..] } else { buckets };
        let t = tick_slice.windows(2)
            .map(|w| w[1].first_us.saturating_sub(w[0].first_us) as f64)
            .fold(f64::INFINITY, f64::min);
        if !t.is_finite() || t <= 0.0 { return None; }
        let tc = smooth_drop(t.max(tick_int), 34_000.0, FRAME_BEAT_MAX_US as f64);
        if tc <= 0.0 { return None; }
        (t, tc)
    } else if has_burst && m >= 3 && tick_int.is_finite() {
        let tc = smooth_drop(tick_int, 34_000.0, FRAME_BEAT_MAX_US as f64);
        if tc <= 0.0 { return None; }
        (0.0, tc)
    } else { (0.0, 1.0) };

    for (k, b) in buckets.iter().enumerate() {
        let (fu, lu) = (b.first_us.saturating_sub(base_us) as f64, b.last_us.saturating_sub(base_us) as f64);
        let (a, c) = (b.first_idx.saturating_sub(base_idx), b.last_idx.saturating_sub(base_idx));
        if !start_stamped {
            let prev = if k == 0 { prev_first_us } else { buckets[k - 1].first_us };
            let b_span = b.last_us.saturating_sub(b.first_us);
            let w_c = 1.0 - smooth_drop(b_span as f64, 500.0, (MIN_US / 2) as f64);
            let lo_cont = prev.max(b.first_us.saturating_sub(RECENT_US));
            let lo_a = prev.saturating_sub(base_us) as f64 + w_c * (lo_cont.saturating_sub(prev) as f64);
            push(&mut lowers, &mut n_low, a, lo_a - CAUSAL_EPS_US);
            push(&mut uppers, &mut n_up, a, fu + CAUSAL_EPS_US);
            if c > a { push(&mut uppers, &mut n_up, c, lu + CAUSAL_EPS_US); }
            let done = fu + w_c * (lu - fu);
            push(&mut lowers, &mut n_low, c.saturating_add(1), done - CAUSAL_EPS_US);
        } else {
            push(&mut lowers, &mut n_low, a, fu - CAUSAL_EPS_US);
            if c > a { push(&mut lowers, &mut n_low, c, lu - CAUSAL_EPS_US); }
            if k > 0 && a > 0 { push(&mut uppers, &mut n_up, a.saturating_sub(1), fu + CAUSAL_EPS_US); }
            let next_fu = if k + 1 < m { buckets[k + 1].first_us.saturating_sub(base_us) as f64 } else { f64::INFINITY };
            push(&mut uppers, &mut n_up, c, (fu + tick).min(next_fu) + CAUSAL_EPS_US);
        }
    }

    let (ts_min, ts_max) = solve_lp_bounds(&lowers[..n_low], &uppers[..n_up])?;
    if !ts_max.is_finite() || ts_max <= 0.0 { return None; }
    let lp_conf = if ts_min <= ts_max { 1.0 } else { smooth_drop(ts_min / ts_max, 1.00, 1.20) };
    if lp_conf <= 0.0 { return None; }

    let (lo_c, hi_c) = (ts_min.min(ts_max), ts_min.max(ts_max));
    let mid = 0.5 * (ts_min + ts_max);
    let end_ols = |bs: &[Bucket]| -> f64 {
        ols_slope(bs, base_idx, base_us, true)
            .or_else(|| ols_slope(bs, base_idx, base_us, false))
            .unwrap_or(mid)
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
        let base_ols = end_ols(buckets);
        let (n0c, n1c) = (b0.count(), b1.count());
        let df = b1.first_us.saturating_sub(b0.first_us) as f64;
        let f0 = b0.first_us.saturating_sub(prev_first_us) as f64;
        if burst_w > 0.0 && n0c.abs_diff(n1c) == 1 && df > 0.0 && f0 > 0.0 {
            let (r0, r1) = (f0 / (n0c as f64), df / (n1c as f64));
            let mut pb = smooth_drop((r0 / r1).max(r1 / r0), 1.02, 1.24);
            if n0c > n1c { pb *= 0.56 * smooth_drop(f0, RECENT_US as f64, 22_000.0); }
            let avg_ols = df / (0.5 * (n0c.saturating_add(n1c) as f64));
            base_ols + burst_w * ((pb * base_ols + (1.0 - pb) * avg_ols) - base_ols)
        } else { base_ols }
    } else if start_stamped && m >= 3 && n0 < max_int {
        ols_slope(&buckets[1..], base_idx, base_us, false)
            .or_else(|| ols_slope(buckets, base_idx, base_us, false))
            .unwrap_or(mid)
    } else if !start_stamped {
        end_ols(buckets)
    } else {
        ols_slope(buckets, base_idx, base_us, false)
            .or_else(|| ols_slope(buckets, base_idx, base_us, true))
            .unwrap_or(mid)
    };
    let ts = ols.clamp(lo_c, hi_c);
    if ts <= 0.0 || !ts.is_finite() { return None; }

    let mut conf = lp_conf.min(tick_conf);
    if has_burst {
        let ref_gap = (1..gap_end)
            .map(|k| buckets[k].first_us.saturating_sub(buckets[k - 1].last_us))
            .min().unwrap_or(0);
        if ref_gap > 0 {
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
                let nk = if start_stamped {
                    let n_prev = buckets[k - 1].count();
                    if k == 1 { n_prev.max(buckets[k].count()) } else { n_prev }
                } else {
                    buckets[k].count()
                } as f64;
                let silence_conf = smooth_drop(gap / ts_check, nk + 0.50, nk + 0.80);
                conf = conf.min(1.0 - check_w * (1.0 - silence_conf));
                if conf <= 0.0 { return None; }
            }
        }
        for k in 1..m {
            let b_span = buckets[k].last_us.saturating_sub(buckets[k].first_us);
            if b_span > 500 {
                let w_c = 1.0 - smooth_drop(b_span as f64, 500.0, (MIN_US / 2) as f64);
                let gap = buckets[k].first_us.saturating_sub(buckets[k - 1].last_us) as f64;
                conf = conf.min(1.0 - w_c * (1.0 - smooth_drop(gap / (b_span as f64), 4.5, 6.0)));
                if conf <= 0.0 { return None; }
            }
        }
    }
    Some((ts, conf))
}

/// Evaluates LSQ1 velocity on reconstructed constant-period causal bucket endpoints.
pub(super) fn eval_causal_work(work: &[Bucket], period: f64) -> f64 {
    let (mut ps, mut ts, mut idxs, p_raw) = (
        [0.0f64; RAW_CAP], [0.0f64; RAW_CAP], [0.0f64; RAW_CAP], [1.0f64; RAW_CAP],
    );
    let mut n = 0usize;
    let base_idx = work[0].first_idx;
    let mut push = |pos: f32, idx: u64| {
        if n < RAW_CAP {
            let d = idx.saturating_sub(base_idx) as f64;
            (ps[n], ts[n], idxs[n]) = (f64::from(pos), d * period, d);
            n += 1;
        }
    };
    for b in work {
        push(b.first_pos, b.first_idx);
        if b.last_idx > b.first_idx { push(b.last_pos, b.last_idx); }
    }
    solve_lsq1(&ps[..n], &ts[..n], &idxs[..n], &p_raw[..n], false, false)
}
