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
/// Gaussian support (us) for refresh-rate-invariant macro quadratic curvature estimation.
const TAU_CURV_US: f64 = 42_000.0;
/// Curvature F-statistic scale separating steady jitter/rounding from real ramps and steps.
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

#[derive(Debug, Clone, Copy)]
pub(super) struct FrameBeat {
    pub(super) frame_us: u64,
    pub(super) skip_count: usize,
    pub(super) first_skip: usize,
    pub(super) last_skip: usize,
    pub(super) full_gaps: usize,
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

    let tick = if start_stamped {
        let t = buckets.windows(2)
            .map(|w| w[1].first_us.saturating_sub(w[0].first_us) as f64)
            .fold(f64::INFINITY, f64::min);
        if !t.is_finite() || t <= 0.0 { return None; }
        t
    } else { 0.0 };

    for (k, b) in buckets.iter().enumerate() {
        let (fu, lu) = (b.first_us.saturating_sub(base_us) as f64, b.last_us.saturating_sub(base_us) as f64);
        let (a, c) = (b.first_idx.saturating_sub(base_idx), b.last_idx.saturating_sub(base_idx));
        if !start_stamped {
            let prev = if k == 0 { prev_first_us } else { buckets[k - 1].first_us };
            let continuous = b.last_us.saturating_sub(b.first_us) >= MIN_US / 2;
            let lo_a = if continuous { prev.max(b.first_us.saturating_sub(RECENT_US)) } else { prev };
            push(&mut lowers, &mut n_low, a, lo_a.saturating_sub(base_us) as f64 - CAUSAL_EPS_US);
            push(&mut uppers, &mut n_up, a, fu + CAUSAL_EPS_US);
            if c > a { push(&mut uppers, &mut n_up, c, lu + CAUSAL_EPS_US); }
            let done = if continuous { lu } else { fu };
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

    // Taper smoothly across minor m == 2 LP infeasibility instead of creating a 1 us cliff.
    let lp_conf = if ts_min <= ts_max {
        1.0
    } else if !start_stamped && m == 2 {
        smooth_drop(ts_min / ts_max, 1.00, 1.20)
    } else {
        0.0
    };
    if lp_conf <= 0.0 { return None; }

    let (lo_c, hi_c) = (ts_min.min(ts_max), ts_min.max(ts_max));
    let mid = 0.5 * (ts_min + ts_max);
    let ols = if !has_burst {
        if let Some(b) = beat {
            let f = b.frame_us as f64;
            if b.skip_count >= 2 && b.last_skip > b.first_skip {
                f * (1.0 + ((b.skip_count - 1) as f64) / ((b.last_skip - b.first_skip) as f64))
            } else if b.skip_count == 1 {
                let r_max = (1.0 / (b.full_gaps.saturating_sub(1).max(1) as f64)).min(0.5);
                f * (1.0 + r_max).sqrt()
            } else { f }
        } else { mid }
    } else if !start_stamped && m == 2 {
        let (b0, b1) = (buckets[0], buckets[1]);
        let both_burst = b0.last_us.saturating_sub(b0.first_us) < MIN_US / 2
            && b1.last_us.saturating_sub(b1.first_us) < MIN_US / 2;
        let base_ols = ols_slope(buckets, base_idx, base_us, true).unwrap_or(mid);
        let n0 = b0.last_idx.saturating_sub(b0.first_idx).saturating_add(1);
        let n1 = b1.last_idx.saturating_sub(b1.first_idx).saturating_add(1);
        let df = b1.first_us.saturating_sub(b0.first_us) as f64;
        let f0 = b0.first_us.saturating_sub(prev_first_us) as f64;
        if both_burst && n0.abs_diff(n1) == 1 && df > 0.0 && f0 > 0.0 {
            // Proportional frames (`f0/n0 ~ df/n1`, e.g. mid-frame 1+2 or early flush 2+1)
            // use `df / n1`; fractional beats (90/60, 120/90, 180/120) use `df / (0.5*(n0+n1))`.
            let (r0, r1) = (f0 / (n0 as f64), df / (n1 as f64));
            let prop_blend = smooth_drop((r0 / r1).max(r1 / r0), 1.02, 1.24);
            let avg_ols = df / (0.5 * (n0.saturating_add(n1) as f64));
            prop_blend * base_ols + (1.0 - prop_blend) * avg_ols
        } else {
            base_ols
        }
    } else {
        ols_slope(buckets, base_idx, base_us, !start_stamped)
            .or_else(|| ols_slope(buckets, base_idx, base_us, start_stamped))
            .unwrap_or(mid)
    };
    let ts = ols.clamp(lo_c, hi_c);
    if ts <= 0.0 || !ts.is_finite() { return None; }

    // On burst streams, smoothly reject mid-drag silence exceeding the un-stretched cadence.
    let mut conf = lp_conf;
    if has_burst {
        let gap_end = if m >= 3 { m - 1 } else { m };
        let ref_gap = (1..gap_end)
            .map(|k| buckets[k].first_us.saturating_sub(buckets[k - 1].last_us))
            .min().unwrap_or(0);
        if ref_gap > 0 {
            let edge = |b: &Bucket| if start_stamped { (b.first_us, b.first_idx) } else { (b.last_us, b.last_idx) };
            for k in 1..m {
                let gap = buckets[k].first_us.saturating_sub(buckets[k - 1].last_us) as f64;
                if gap <= 1.15 * (ref_gap as f64) { continue; }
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
                let nk = buckets[k].last_idx.saturating_sub(buckets[k].first_idx).saturating_add(1) as f64;
                conf = conf.min(smooth_drop(gap / ts_check, nk + 0.50, nk + 0.80));
                if conf <= 0.0 { return None; }
            }
        }
        // Reject a long silence pause directly preceding a continuous-timestamp bucket.
        for k in 1..m {
            let b_span = buckets[k].last_us.saturating_sub(buckets[k].first_us);
            if b_span >= MIN_US / 2 {
                let gap = buckets[k].first_us.saturating_sub(buckets[k - 1].last_us) as f64;
                conf = conf.min(smooth_drop(gap / (b_span as f64), 4.5, 6.0));
                if conf <= 0.0 { return None; }
            }
        }
    }
    Some((ts, conf))
}

/// Degree-0 scale-invariant weighted quadratic curvature signal `kappa * R^2_quad^2`.
///
/// Using an orthogonal quadratic basis `(1, u, u^2 - 1 - m3*u)` normalized by both
/// time/index RMS and position spread, steady drags with timestamp jitter or 1x DPR
/// rounding keep small `R^2_quad`, while smooth ramps and steps yield `O(1)` signal
/// independent of refresh rate.
fn quad_signal(xs: &[f64], ps: &[f64], cw: &[f64]) -> f64 {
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

    let (mut c1, mut c2_num) = (0.0, 0.0);
    for i in 0..n {
        let dp = (ps[i] - p_bar) / p_scale;
        c1 += cw[i] * us[i] * dp;
        c2_num += cw[i] * e2[i] * dp;
    }
    c1 /= sw;
    let c2 = c2_num / d2;
    let rss1: f64 = (0..n).map(|i| {
        let r = (ps[i] - p_bar) / p_scale - c1 * us[i];
        cw[i] * r * r
    }).sum();
    let e_quad = c2 * c2 * d2;
    let r2 = if rss1 > 0.0 { (e_quad / rss1).min(1.0) } else { 0.0 };
    let denom = c1.abs() + c2.abs();
    let kappa = if denom > 0.0 { c2.abs() / denom } else { 0.0 };
    kappa * r2 * r2
}

/// Evaluates release velocity using smooth Gaussian recency-weighted pairwise
/// linear least squares (LSQ1): `sum(w_i * w_j * dt * dp) / sum(w_i * w_j * dt^2)`.
pub(super) fn solve_lsq1(pts: &[(f32, f64, f64)]) -> f64 {
    let n = pts.len();
    if n < 2 { return 0.0; }
    let (p_ref, t_ref, _) = pts[n - 1];
    let span = t_ref - pts[0].1;
    if span <= 0.0 { return 0.0; }
    if n == 2 {
        return (f64::from(p_ref) - f64::from(pts[0].0)) * 1_000_000.0 / span.max(MIN_US as f64);
    }

    let (mut ps, mut ts, mut idxs, mut cw) = ([0.0f64; MAX_PTS], [0.0f64; MAX_PTS], [0.0f64; MAX_PTS], [0.0f64; MAX_PTS]);
    for (i, &(p, t, idx)) in pts.iter().enumerate() {
        ps[i] = f64::from(p);
        ts[i] = t;
        idxs[i] = idx;
        let a = (t_ref - t) / TAU_CURV_US;
        cw[i] = (-(a * a)).exp();
    }
    let sig = quad_signal(&ts[..n], &ps[..n], &cw[..n])
        .min(quad_signal(&idxs[..n], &ps[..n], &cw[..n]));
    let dt_last = ts[n - 1] - ts[n - 2];
    let avg_prev = if n >= 3 { (ts[n - 2] - ts[0]) / ((n - 2) as f64) } else { dt_last };
    let mut pause_stay = if avg_prev > 0.0 { smooth_drop(dt_last / avg_prev, 1.55, 1.95) } else { 1.0 };
    for i in 0..(n - 2) {
        let gap_rate = (ts[i + 1] - ts[i]) / (idxs[i + 1] - idxs[i]).max(1.0);
        let after_dt = ts[n - 1] - ts[i + 1];
        let after_di = (idxs[n - 1] - idxs[i + 1]).max(1.0);
        if after_dt > 0.0 {
            let valid = 1.0 - smooth_drop(after_dt, 3_000.0, 5_000.0);
            let jump = gap_rate / (after_dt / after_di);
            pause_stay = pause_stay.min(1.0 - valid * (1.0 - smooth_drop(jump, 4.8, 6.2)));
        }
    }
    let steady = (-((sig / CURV_SCALE).powi(2))).exp() * pause_stay;
    let tau = TAU_SHORT_US + (TAU_STEADY_US - TAU_SHORT_US) * steady;

    let mut ws = [0.0f64; MAX_PTS];
    for (w, &t) in ws[..n].iter_mut().zip(&ts[..n]) {
        let a = (t_ref - t) / tau;
        *w = (-(a * a)).exp();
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
    if den <= f64::MIN_POSITIVE { 0.0 } else { (num / den) * 1_000_000.0 / span }
}
