//! Causal period reconstruction and smooth macro-stationary LSQ1 velocity estimation.

use nativeview_physics::VelocityTrackerConfig;

pub(super) const DRAG: VelocityTrackerConfig = VelocityTrackerConfig::DRAG;
pub(super) const MIN_US: u64 = DRAG.min_dt_ms.as_u64() * 1_000;
pub(super) const WINDOW_US: u64 = DRAG.pause_reset_ms.as_u64() * 1_000;
/// Held-frame span (one 60 Hz frame) when a lift arrives shortly after the final move.
pub(super) const RECENT_US: u64 = 16_667;
/// Gaussian recency scale (us) during speed transitions, ramps, pauses, and post-pause flicks.
const TAU_SHORT_US: f64 = 12_000.0;
/// Gaussian recency scale (us) during stationary steady drags (averages out jitter and 1x DPR rounding).
const TAU_STEADY_US: f64 = 38_000.0;
/// Gaussian support (us) for refresh-rate-invariant macro degree-2+3 curvature estimation.
const TAU_CURV_US: f64 = 42_000.0;
/// Curvature F-statistic scale separating steady jitter/rounding from real ramps, steps, and S-curves.
const CURV_SCALE: f64 = 0.015;
/// Microsecond rounding tolerance for integer-truncated host timestamps.
const CAUSAL_EPS_US: f64 = 2.0;
/// Fraction of an unobserved held-back lift interval attributed to the lift itself.
const LIFT_HOLD_BETA: f64 = 0.45;
/// Maximum inter-bucket gap (us) eligible as an isolated 2x display-frame skip.
pub(super) const FRAME_BEAT_MAX_US: u64 = 36_000;
pub(super) const CAPACITY: usize = (WINDOW_US.div_ceil(MIN_US) as usize + 1).next_power_of_two();
pub(super) const MAX_WORK: usize = CAPACITY + 1;
pub(super) const MAX_PTS: usize = 2 * MAX_WORK;

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(super) struct Mark {
    pub(super) pos: f32,
    pub(super) us: u64,
}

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
    pub(super) const ZERO: Self = Self {
        first_pos: 0.0, last_pos: 0.0, first_us: 0, last_us: 0, first_idx: 0, last_idx: 0,
    };

    pub(super) const fn single(pos: f32, us: u64, idx: u64) -> Self {
        Self { first_pos: pos, last_pos: pos, first_us: us, last_us: us, first_idx: idx, last_idx: idx }
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Pt {
    pub(super) pos: f32,
    pub(super) t: f64,
    pub(super) idx: f64,
    pub(super) weight: f64,
    pub(super) full: bool,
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

pub(super) fn clamp_velocity(speed: f64) -> f32 {
    if !speed.is_finite() { return 0.0; }
    let limit = f64::from(DRAG.max_velocity);
    speed.clamp(-limit, limit) as f32
}

pub(super) fn speed_between(from_pos: f32, from_us: u64, to_pos: f32, to_us: u64) -> f64 {
    let span = to_us.saturating_sub(from_us);
    if span == 0 { return 0.0; }
    (f64::from(to_pos) - f64::from(from_pos)) * 1_000_000.0 / (span.max(MIN_US) as f64)
}

/// C1 cubic Hermite drop: `1.0` for `x <= lo`, `0.0` for `x >= hi`.
pub(super) fn smooth_drop(x: f64, lo: f64, hi: f64) -> f64 {
    if x <= lo { return 1.0; }
    if x >= hi { return 0.0; }
    let u = (x - lo) / (hi - lo);
    1.0 - u * u * (3.0 - 2.0 * u)
}

/// Smoothly accounts for up to one unobserved held-back frame (`hold_cap`) while
/// preserving exact velocity invariance on a steady held lift sample.
pub(super) fn held_lift(dx: f64, dt_us: u64, prior_speed: f64, hold_cap: u64) -> f64 {
    if dx == 0.0 { return 0.0; }
    let dt_eff = dt_us.max(MIN_US) as f64;
    let hold = ((hold_cap as f64) - dt_eff).max(0.0);
    let prior = if dx * prior_speed > 0.0 { prior_speed.abs() } else { 0.0 };
    let mag = (dx.abs() - (1.0 - LIFT_HOLD_BETA) * prior * hold * 1e-6).max(0.0)
        * 1_000_000.0 / (dt_eff + LIFT_HOLD_BETA * hold);
    mag.copysign(dx)
}

/// Ordinary least-squares slope of `us(idx)`.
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

/// Estimated digitizer period for a single-sample quantized frame beat.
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
    if m < 2 { return None; }
    let (base_us, base_idx) = (prev_first_us.min(buckets[0].first_us), buckets[0].first_idx);
    let (mut lowers, mut uppers) = ([(0u64, 0.0f64); MAX_PTS], [(0u64, 0.0f64); MAX_PTS]);
    let (mut n_low, mut n_up) = (0usize, 0usize);
    let push = |buf: &mut [(u64, f64); MAX_PTS], n: &mut usize, idx: u64, val: f64| {
        buf[*n] = (idx, val);
        *n += 1;
    };

    let n0 = buckets[0].last_idx.saturating_sub(buckets[0].first_idx);
    let max_int = if m >= 3 {
        buckets[1..(m - 1)]
            .iter()
            .map(|b| b.last_idx.saturating_sub(b.first_idx))
            .max()
            .unwrap_or(0)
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
            let next_fu = if k + 1 < m { buckets[k + 1].first_us.saturating_sub(base_us) as f64 } else { f64::INFINITY };
            push(&mut uppers, &mut n_up, c, (fu + tick).min(next_fu) + CAUSAL_EPS_US);
            if k > 0 && a > 0 { push(&mut uppers, &mut n_up, a.saturating_sub(1), fu + CAUSAL_EPS_US); }
        }
    }

    let (mut ts_min, mut ts_max) = (0.0f64, f64::INFINITY);
    for &(il, lo) in &lowers[..n_low] {
        for &(iu, hi) in &uppers[..n_up] {
            if iu > il { ts_max = ts_max.min((hi - lo) / (iu.saturating_sub(il) as f64)); }
            else if il > iu { ts_min = ts_min.max((lo - hi) / (il.saturating_sub(iu) as f64)); }
            else if lo > hi { return None; }
        }
    }
    if !ts_max.is_finite() || ts_max <= 0.0 { return None; }

    // Taper smoothly across minor LP infeasibility to avoid 1 us cliffs at boundary transitions.
    let lp_conf = if ts_min <= ts_max { 1.0 } else { smooth_drop(ts_min / ts_max, 1.00, 1.20) };
    if lp_conf <= 0.0 { return None; }

    let (lo_c, hi_c) = (ts_min.min(ts_max), ts_min.max(ts_max));
    let mid = 0.5 * (ts_min + ts_max);
    let cont_w = if !start_stamped && has_burst {
        let max_duty = (0..(m - 1))
            .filter_map(|k| {
                let df = buckets[k + 1].first_us.saturating_sub(buckets[k].first_us) as f64;
                (df > 0.0).then(|| buckets[k].last_us.saturating_sub(buckets[k].first_us) as f64 / df)
            })
            .fold(0.0f64, f64::max);
        1.0 - smooth_drop(max_duty, 0.35, 0.50)
    } else {
        0.0
    };
    let end_ols = |buckets: &[Bucket]| -> f64 {
        let ols_last = ols_slope(buckets, base_idx, base_us, true);
        if cont_w > 0.0 {
            let first_slice = if buckets.len() >= 3
                && buckets[0].last_idx == buckets[0].first_idx
                && buckets[1].last_idx > buckets[1].first_idx
            {
                &buckets[1..]
            } else {
                buckets
            };
            if let (Some(ol), Some(of)) = (ols_last, ols_slope(first_slice, base_idx, base_us, false)) {
                return ol + cont_w * (of - ol);
            }
        }
        ols_last
            .or_else(|| ols_slope(buckets, base_idx, base_us, false))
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
        let n0 = b0.last_idx.saturating_sub(b0.first_idx).saturating_add(1);
        let n1 = b1.last_idx.saturating_sub(b1.first_idx).saturating_add(1);
        let df = b1.first_us.saturating_sub(b0.first_us) as f64;
        let f0 = b0.first_us.saturating_sub(prev_first_us) as f64;
        if burst_w > 0.0 && n0.abs_diff(n1) == 1 && df > 0.0 && f0 > 0.0 {
            // Proportional frames (mid-frame 1+2, or early flush 2+1 with f0 <= RECENT_US)
            // blend toward `df / n1`; fractional beats and multi-frame dwells use `df / (0.5*(n0+n1))`.
            let (r0, r1) = (f0 / (n0 as f64), df / (n1 as f64));
            let mut pb = smooth_drop((r0 / r1).max(r1 / r0), 1.02, 1.24);
            if n0 > n1 {
                pb *= 0.56 * smooth_drop(f0, RECENT_US as f64, 22_000.0);
            }
            let avg_ols = df / (0.5 * (n0.saturating_add(n1) as f64));
            let burst_ols = pb * base_ols + (1.0 - pb) * avg_ols;
            base_ols + burst_w * (burst_ols - base_ols)
        } else {
            base_ols
        }
    } else if start_stamped && m >= 3 && n0 < max_int {
        // Bucket 0 can begin arbitrarily late inside its first tick; buckets[1..] all
        // start within [0, T_s) after a tick boundary, making OLS on [1..] unbiased.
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

    // On burst streams, smoothly reject mid-drag silence exceeding the un-stretched cadence.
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
                    if dt > 0.0 && dn > (k - 1) as u64 { ts_check = ts_check.min(dt / (dn as f64)); }
                }
                if k + 3 <= m {
                    let ((t0, i0), (t1, i1)) = (edge(&buckets[k]), edge(&buckets[m - 2]));
                    let (dt, dn) = (t1.saturating_sub(t0) as f64, i1.saturating_sub(i0));
                    if dt > 0.0 && dn > (m - 2 - k) as u64 { ts_check = ts_check.min(dt / (dn as f64)); }
                }
                let nk = if start_stamped {
                    let n_prev = buckets[k - 1].last_idx.saturating_sub(buckets[k - 1].first_idx).saturating_add(1);
                    if k == 1 {
                        let n_curr = buckets[k].last_idx.saturating_sub(buckets[k].first_idx).saturating_add(1);
                        n_prev.max(n_curr)
                    } else {
                        n_prev
                    }
                } else {
                    buckets[k].last_idx.saturating_sub(buckets[k].first_idx).saturating_add(1)
                } as f64;
                let silence_conf = smooth_drop(gap / ts_check, nk + 0.50, nk + 0.80);
                conf = conf.min(1.0 - check_w * (1.0 - silence_conf));
                if conf <= 0.0 { return None; }
            }
        }
        // Smoothly reject a long silence pause directly preceding a continuous-timestamp bucket.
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

/// Degree-0 scale-invariant weighted orthogonal degree-(2,3) curvature signal `kappa * R^2^2`.
///
/// Orthogonalizes `(e2, e3)` against `(1, u)` under Gaussian recency weights so steady
/// drags with timestamp jitter or 1x DPR rounding stay small while monotonic ramps,
/// S-curve inflection points (`c2 == 0, c3 != 0`), and cosine bells yield `O(1)` signal
/// independent of refresh rate.
fn poly23_signal(xs: &[f64], ps: &[f64], cw: &[f64], dof_pts: f64) -> f64 {
    let n = xs.len();
    if n < 3 { return 0.0; }
    let sw: f64 = cw.iter().sum();
    if sw <= 0.0 { return 0.0; }
    let x_bar = cw.iter().zip(xs).map(|(&w, &x)| w * x).sum::<f64>() / sw;
    let var_x = cw.iter().zip(xs).map(|(&w, &x)| w * (x - x_bar).powi(2)).sum::<f64>() / sw;
    if var_x <= 1e-12 { return 0.0; }
    let x_rms = var_x.sqrt();

    let mut us = [0.0f64; MAX_PTS];
    for (u, &x) in us[..n].iter_mut().zip(xs) { *u = (x - x_bar) / x_rms; }
    let m3 = cw.iter().zip(&us[..n]).map(|(&w, &u)| w * u * u * u).sum::<f64>() / sw;

    let mut e2 = [0.0f64; MAX_PTS];
    let mut d2 = 0.0;
    for (i, q) in e2[..n].iter_mut().enumerate() {
        let u = us[i];
        *q = u * u - 1.0 - m3 * u;
        d2 += cw[i] * (*q) * (*q);
    }
    if d2 <= 1e-12 * sw { return 0.0; }

    let p_bar = cw.iter().zip(ps).map(|(&w, &p)| w * p).sum::<f64>() / sw;
    let p_scale = ps.iter().map(|&p| (p - p_bar).abs()).fold(0.0f64, f64::max);
    if p_scale <= 0.0 { return 0.0; }

    let mut dps = [0.0f64; MAX_PTS];
    let (mut c1, mut c2_num) = (0.0, 0.0);
    for i in 0..n {
        let dp = (ps[i] - p_bar) / p_scale;
        dps[i] = dp;
        c1 += cw[i] * us[i] * dp;
        c2_num += cw[i] * e2[i] * dp;
    }
    c1 /= sw;
    let c2 = c2_num / d2;
    let rss1: f64 = (0..n).map(|i| { let r = dps[i] - c1 * us[i]; cw[i] * r * r }).sum();
    let mut e_curv = c2 * c2 * d2;

    if n >= 4 {
        let a1 = (0..n).map(|i| cw[i] * us[i].powi(4)).sum::<f64>() / sw;
        let a2 = (0..n).map(|i| cw[i] * us[i].powi(3) * e2[i]).sum::<f64>() / d2;
        let (mut d3, mut c3_num, mut max_w) = (0.0, 0.0, 0.0f64);
        for i in 0..n {
            let u = us[i];
            let q3 = u * u * u - m3 - a1 * u - a2 * e2[i];
            d3 += cw[i] * q3 * q3;
            c3_num += cw[i] * q3 * dps[i];
            max_w = max_w.max(cw[i]);
        }
        if d3 > 1e-12 * sw && max_w > 0.0 {
            let c3 = c3_num / d3;
            let neff = sw / max_w;
            // Require >= 5 geometric points (non-zero residual DOF for a 4-parameter cubic),
            // tapering smoothly across `dof_pts in 4..5` so `b_span = 500 -> 501` stays C1.
            let dof_w = 1.0 - smooth_drop(dof_pts, 4.0, 5.0);
            let w3 = dof_w * (0.65 * (1.0 - smooth_drop(neff, 2.0, 2.65))
                + 0.35 * (1.0 - smooth_drop(neff, 3.0, 4.2)));
            e_curv += w3 * c3 * c3 * d3;
        }
    }

    let r2 = if rss1 > 0.0 { (e_curv / rss1).min(1.0) } else { 0.0 };
    let amp23 = (e_curv / sw).sqrt();
    let denom = c1.abs() + amp23;
    let kappa = if denom > 0.0 { amp23 / denom } else { 0.0 };
    kappa * r2 * r2
}

/// Evaluates the smooth pause / deceleration / initial-dwell stay factor (`0..=1`)
/// for a given full-point index sequence.
fn compute_pause_stay(
    pts: &[Pt],
    ps: &[f64],
    ts: &[f64],
    idxs: &[f64],
    full_idx: &[usize],
    origin_flags: (bool, bool),
) -> f64 {
    let (n, nf) = (pts.len(), full_idx.len());
    let (has_origin, skip_sub_1) = origin_flags;
    let mut pause_stay = 1.0f64;
    if nf >= 3 {
        let (f0, f1, f2) = (full_idx[0], full_idx[nf - 2], full_idx[nf - 1]);
        let dt_last = ts[f2] - ts[f1];
        let avg_prev = (ts[f1] - ts[f0]) / ((nf - 2) as f64);
        let mut dp_min = (ps[f2] - ps[f1]).abs();
        if nf >= 4 { dp_min = dp_min.min((ps[f1] - ps[full_idx[nf - 3]]).abs()); }
        let avg_dp = (ps[f1] - ps[f0]).abs() / ((nf - 2) as f64);
        if avg_prev > 0.0 {
            let ratio = dt_last / avg_prev;
            let mut decel_w = if avg_dp > 0.0 { smooth_drop(dp_min / avg_dp, 0.55, 0.85) } else { 1.0 };
            if nf >= 4 && dt_last > 0.0 && ts[f1] > ts[f0] {
                let two_step = (ts[f2] - ts[full_idx[nf - 3]]) / (2.0 * avg_prev);
                let stretch_w = 1.0 - smooth_drop(two_step, 1.25, 1.45);
                let avg_v = (ps[f1] - ps[f0]).abs() / (ts[f1] - ts[f0]);
                let mut v_last = (ps[f2] - ps[f1]).abs() / dt_last;
                if f2 > 0 && !pts[f2 - 1].full && pts[f2 - 1].weight > 0.0 {
                    let dt_sub = ts[f2] - ts[f2 - 1];
                    if dt_sub > 0.0 {
                        let v_sub = (ps[f2] - ps[f2 - 1]).abs() / dt_sub;
                        v_last += pts[f2 - 1].weight * (v_sub - v_last).max(0.0);
                    }
                }
                let v_drop = if avg_v > 0.0 { smooth_drop(v_last / avg_v, 0.55, 0.80) } else { 1.0 };
                decel_w = decel_w.max(stretch_w * v_drop);
            }
            let soft = 1.0 - decel_w * (1.0 - smooth_drop(ratio, 1.55, 1.95));
            pause_stay = pause_stay.min(soft).min(smooth_drop(ratio, 2.30, 2.80));
        }
    }

    for fi in 0..nf.saturating_sub(2) {
        let (i0, i1, i_end) = (full_idx[fi], full_idx[fi + 1], full_idx[nf - 1]);
        let gap_rate = (ts[i1] - ts[i0]) / (idxs[i1] - idxs[i0]).max(1.0);
        let after_dt = ts[i_end] - ts[i1];
        let after_di = (idxs[i_end] - idxs[i1]).max(1.0);
        if after_dt > 0.0 {
            let valid = 1.0 - smooth_drop(after_dt, 3_000.0, 5_000.0);
            let jump = gap_rate / (after_dt / after_di);
            pause_stay = pause_stay.min(1.0 - valid * (1.0 - smooth_drop(jump, 4.8, 6.2)));
            if fi == 0 && has_origin {
                // Only shorten tau on a clean initial dwell (uniform post-dwell full intervals).
                let (mut min_p, mut max_p) = (f64::INFINITY, 0.0f64);
                for fk in 1..(nf - 1) {
                    let (k0, k1) = (full_idx[fk], full_idx[fk + 1]);
                    let r = (ts[k1] - ts[k0]) / (idxs[k1] - idxs[k0]).max(1.0);
                    min_p = min_p.min(r);
                    max_p = max_p.max(r);
                }
                let unif_w = if min_p.is_finite() && min_p > 0.0 && max_p > 0.0 {
                    smooth_drop(max_p / min_p, 1.25, 1.55)
                } else { 1.0 };
                let t_long = 1.0 - smooth_drop(after_dt, 22_000.0, 32_000.0);
                let short_w = smooth_drop(after_dt, 36_000.0, 48_000.0);
                let jump_drop = smooth_drop(jump, 1.50 + 0.85 * t_long, 1.95 + 0.85 * t_long);
                pause_stay = pause_stay.min(1.0 - valid * unif_w * short_w * (1.0 - jump_drop));
            }
        }
    }
    // Also detect mid-drag pauses entering a continuous bucket's start sample (`!pt.full`),
    // weighted smoothly by `pt.weight` so `b_span = 500 -> 501` stays C1-continuous.
    for i in 1..(n - 1) {
        if (skip_sub_1 && i == 1) || pts[i].full || pts[i].weight <= 0.0 { continue; }
        let gap_rate = (ts[i] - ts[i - 1]) / (idxs[i] - idxs[i - 1]).max(1.0);
        let after_dt = ts[n - 1] - ts[i];
        let after_di = (idxs[n - 1] - idxs[i]).max(1.0);
        if after_dt > 0.0 {
            let valid = (1.0 - smooth_drop(after_dt, 3_000.0, 5_000.0)) * pts[i].weight;
            let jump = gap_rate / (after_dt / after_di);
            pause_stay = pause_stay.min(1.0 - valid * (1.0 - smooth_drop(jump, 4.8, 6.2)));
        }
    }
    pause_stay
}

/// Evaluates release velocity using smooth Gaussian recency-weighted pairwise
/// linear least squares (LSQ1): `sum(w_i * w_j * dt * dp) / sum(w_i * w_j * dt^2)`.
pub(super) fn solve_lsq1(pts: &[Pt], has_origin: bool) -> f64 {
    let n = pts.len();
    if n < 2 { return 0.0; }
    let (p_ref, t_ref) = (pts[n - 1].pos, pts[n - 1].t);
    let span = t_ref - pts[0].t;
    if span <= 0.0 { return 0.0; }
    if n == 2 {
        return (f64::from(p_ref) - f64::from(pts[0].pos)) * 1_000_000.0 / span.max(MIN_US as f64);
    }

    let (mut ps, mut ts, mut idxs, mut cw) = ([0.0f64; MAX_PTS], [0.0f64; MAX_PTS], [0.0f64; MAX_PTS], [0.0f64; MAX_PTS]);
    let (mut full_idx, mut nf, mut dof_pts) = ([0usize; MAX_PTS], 0usize, 0.0f64);
    for (i, pt) in pts.iter().enumerate() {
        ps[i] = f64::from(pt.pos);
        ts[i] = pt.t;
        idxs[i] = pt.idx;
        let a = (t_ref - pt.t) / TAU_CURV_US;
        cw[i] = pt.weight * (-(a * a)).exp();
        dof_pts += pt.weight;
        if pt.full { full_idx[nf] = i; nf += 1; }
    }
    let sig = poly23_signal(&ts[..n], &ps[..n], &cw[..n], dof_pts)
        .min(poly23_signal(&idxs[..n], &ps[..n], &cw[..n], dof_pts));

    let has_ot = has_origin && n >= 2 && !pts[1].full && pts[1].t < MIN_US as f64;
    let ps0 = compute_pause_stay(pts, &ps[..n], &ts[..n], &idxs[..n], &full_idx[..nf], (has_origin, has_ot));
    let pause_stay = if has_ot {
        let mut full_ot = [0usize; MAX_PTS];
        full_ot[0] = full_idx[0];
        full_ot[1] = 1;
        full_ot[2..=nf].copy_from_slice(&full_idx[1..nf]);
        let ps1 = compute_pause_stay(pts, &ps[..n], &ts[..n], &idxs[..n], &full_ot[..=nf], (has_origin, true));
        (1.0 - pts[1].weight) * ps0 + pts[1].weight * ps1
    } else {
        ps0
    };

    let steady = (-((sig / CURV_SCALE).powi(2))).exp() * pause_stay;
    let tau = TAU_SHORT_US + (TAU_STEADY_US - TAU_SHORT_US) * steady;

    let mut ws = [0.0f64; MAX_PTS];
    for (i, w) in ws[..n].iter_mut().enumerate() {
        let a = (t_ref - ts[i]) / tau;
        *w = (-(a * a)).exp();
    }
    let has_sub = (0..n).any(|i| !pts[i].full && pts[i].weight > 0.0 && pts[i].weight < 1.0);
    let mut den_full = 0.0f64;
    if has_sub {
        for a in 0..nf {
            let i = full_idx[a];
            for &j in &full_idx[(a + 1)..nf] {
                let dt = (ts[j] - ts[i]) / span;
                den_full += ws[i] * ws[j] * dt * dt;
            }
        }
    }
    for i in 0..n {
        let w_t = ws[i];
        let p = pts[i].weight;
        ws[i] = if !pts[i].full && p > 0.0 && p < 1.0 && den_full > 0.0 {
            // Harmonic blend calibrated to the full-point denominator so a sub-bucket
            // fade-in after a long pause spreads linearly across `p in [0, 1]`.
            let mut s_i = 0.0;
            for &k in &full_idx[..nf] {
                let dt = (ts[k] - ts[i]) / span;
                s_i += ws[k] * dt * dt;
            }
            if s_i > 0.0 {
                let c_i = (den_full / s_i).min(w_t);
                let denom = (1.0 - p) * w_t + p * c_i;
                if denom > 0.0 { w_t * p * c_i / denom } else { 0.0 }
            } else {
                p * w_t
            }
        } else {
            p * w_t
        };
    }
    let (mut num, mut den) = (0.0, 0.0);
    for i in 0..n {
        let (pi, ti, wi) = (ps[i], ts[i], ws[i]);
        for j in (i + 1)..n {
            let dt = (ts[j] - ti) / span;
            let w = wi * ws[j] * dt;
            num += w * (ps[j] - pi);
            den += w * dt;
        }
    }
    if den <= f64::MIN_POSITIVE { return 0.0; }
    let mut v = (num / den) * 1_000_000.0 / span;
    if nf == 2 {
        let full_span = ts[full_idx[1]] - ts[full_idx[0]];
        if full_span < MIN_US as f64 {
            let w_extra = pts.iter().filter(|p| !p.full).map(|p| p.weight).fold(0.0f64, f64::max);
            let floor = full_span / (MIN_US as f64);
            v *= floor + w_extra * (1.0 - floor);
        }
    }
    v
}
