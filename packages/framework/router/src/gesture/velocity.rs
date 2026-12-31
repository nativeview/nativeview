//! Directional velocity in logical pixels per second.
//!
//! Hardware digitizers sample at a steady sensor cadence while hosts drain
//! bursts per frame or quantize timestamps to coarse ticks. We reconstruct the
//! causally consistent digitizer period from timestamp/count bounds whenever a
//! genuine burst or scale-invariant isolated display-frame beat is present
//! (rejecting pauses, dropped frames, and refresh-rate drops), then evaluate
//! release velocity with smooth Gaussian recency-weighted linear least squares
//! (LSQ1). Because every pairwise secant slope carries strictly non-negative
//! weight, the estimate never overshoots speed transitions, never produces a
//! negative velocity on a monotonic forward drag, and has no discrete horizon
//! cutoff cliffs. Every operation is strictly linear-homogeneous in position:
//! scaling positions by `k > 0` scales velocity by `k`, and negating positions
//! negates velocity, with zero hardcoded spatial or velocity thresholds.

use nativeview_physics::VelocityTrackerConfig;

const DRAG: VelocityTrackerConfig = VelocityTrackerConfig::DRAG;
const MIN_US: u64 = DRAG.min_dt_ms.as_u64() * 1_000;
const WINDOW_US: u64 = DRAG.pause_reset_ms.as_u64() * 1_000;
/// Held-frame span (one 60 Hz frame) when a lift arrives shortly after the final move.
const RECENT_US: u64 = 16_667;
/// Gaussian recency scale (us) during speed transitions, pauses, and post-pause flicks.
const TAU_SHORT_US: f64 = 12_000.0;
/// Gaussian recency scale (us) during stationary steady drags (averages out single-frame jitter).
const TAU_STEADY_US: f64 = 36_000.0;
/// Microsecond rounding tolerance for integer-truncated host timestamps.
const CAUSAL_EPS_US: f64 = 2.0;
/// Fraction of an unobserved held-back lift interval attributed to the lift itself.
const LIFT_HOLD_BETA: f64 = 0.45;
/// Maximum inter-bucket gap (us) eligible as an isolated 2x display-frame skip.
const FRAME_BEAT_MAX_US: u64 = 36_000;
const CAPACITY: usize = (WINDOW_US.div_ceil(MIN_US) as usize + 1).next_power_of_two();
const MAX_WORK: usize = CAPACITY + 1;
const MAX_PTS: usize = 2 * MAX_WORK;

#[derive(Debug, Clone, Copy, PartialEq, Default)]
struct Mark { pos: f32, us: u64 }

#[derive(Debug, Clone, Copy, PartialEq, Default)]
struct Bucket {
    first_pos: f32, last_pos: f32,
    first_us: u64, last_us: u64,
    first_idx: u64, last_idx: u64,
}

impl Bucket {
    const ZERO: Self = Self { first_pos: 0.0, last_pos: 0.0, first_us: 0, last_us: 0, first_idx: 0, last_idx: 0 };
    const fn single(pos: f32, us: u64, idx: u64) -> Self {
        Self { first_pos: pos, last_pos: pos, first_us: us, last_us: us, first_idx: idx, last_idx: idx }
    }
}

#[derive(Debug, Clone, Copy)]
struct FrameBeat {
    frame_us: u64, skip_count: usize, first_skip: usize, last_skip: usize, full_gaps: usize, confidence: f64,
}

fn clamp_velocity(speed: f64) -> f32 {
    if !speed.is_finite() { return 0.0; }
    let limit = f64::from(DRAG.max_velocity);
    speed.clamp(-limit, limit) as f32
}

fn speed_between(from_pos: f32, from_us: u64, to_pos: f32, to_us: u64) -> f64 {
    let span = to_us.saturating_sub(from_us);
    if span == 0 { return 0.0; }
    (f64::from(to_pos) - f64::from(from_pos)) * 1_000_000.0 / (span.max(MIN_US) as f64)
}

/// C1 cubic Hermite drop: `1.0` for `x <= lo`, `0.0` for `x >= hi`.
fn smooth_drop(x: f64, lo: f64, hi: f64) -> f64 {
    if x <= lo { return 1.0; }
    if x >= hi { return 0.0; }
    let u = (x - lo) / (hi - lo);
    1.0 - u * u * (3.0 - 2.0 * u)
}

/// Degree-0 scale-invariant squared relative difference `(a - b)^2 / (a^2 + b^2)`.
fn rel_sq_diff(a: f64, b: f64) -> f64 {
    let scale = a.max(b);
    if scale <= 0.0 { return 1.0; }
    let (na, nb) = (a / scale, b / scale);
    let d = na - nb;
    (d * d) / (na * na + nb * nb)
}

/// Smoothly accounts for up to one held-back 60 Hz frame (`RECENT_US`) while
/// preserving exact velocity invariance on a steady held lift sample.
fn held_lift(dx: f64, dt_us: u64, prior_speed: f64) -> f64 {
    if dx == 0.0 { return 0.0; }
    let dt_eff = dt_us.max(MIN_US) as f64;
    let hold = ((RECENT_US as f64) - dt_eff).max(0.0);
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

/// Checks whether a constant-rate digitizer (`t_j = alpha + j * T_s`) satisfies
/// every bucket's causal timestamp bounds without spanning a mid-drag pause, and
/// returns the constrained `T_s`.
fn fit_causal_period(
    buckets: &[Bucket],
    prev_first_us: u64,
    start_stamped: bool,
    has_burst: bool,
    beat: Option<FrameBeat>,
) -> Option<f64> {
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
    if ts_min > ts_max || !ts_max.is_finite() || ts_max <= 0.0 { return None; }

    let mid = 0.5 * (ts_min + ts_max);
    let ols = if !has_burst {
        if let Some(b) = beat {
            let f = b.frame_us as f64;
            if b.skip_count >= 2 && b.last_skip > b.first_skip {
                f * (1.0 + ((b.skip_count - 1) as f64) / ((b.last_skip - b.first_skip) as f64))
            } else if b.skip_count == 1 {
                f * (1.0 + 1.0 / (b.full_gaps.max(6) as f64)).sqrt()
            } else { f }
        } else { mid }
    } else if !start_stamped && m == 2 {
        // `df / n1` is exact for equal counts, dropped frames, early flushes, and dwells;
        // smoothly blend `(f0 + df) / (n0 + n1)` when `|n0 - n1| == 1` and `f0 <= df`.
        let n0 = buckets[0].last_idx.saturating_sub(buckets[0].first_idx).saturating_add(1);
        let n1 = buckets[1].last_idx.saturating_sub(buckets[1].first_idx).saturating_add(1);
        let base_ols = ols_slope(buckets, base_idx, base_us, true).unwrap_or(mid);
        let df = buckets[1].first_us.saturating_sub(buckets[0].first_us) as f64;
        let f0 = buckets[0].first_us.saturating_sub(prev_first_us) as f64;
        if n0.abs_diff(n1) == 1 && df > 0.0 {
            let blend = smooth_drop(f0 / df, 1.05, 1.18);
            (1.0 - blend) * base_ols + blend * ((f0 + df) / (n0.saturating_add(n1) as f64))
        } else { base_ols }
    } else {
        ols_slope(buckets, base_idx, base_us, !start_stamped)
            .or_else(|| ols_slope(buckets, base_idx, base_us, start_stamped))
            .unwrap_or(mid)
    };
    let ts = ols.clamp(ts_min, ts_max);
    let a_lo = lowers[..n_low].iter().fold(f64::NEG_INFINITY, |acc, &(i, lo)| acc.max(lo - (i as f64) * ts));
    let a_hi = uppers[..n_up].iter().fold(f64::INFINITY, |acc, &(i, hi)| acc.min(hi - (i as f64) * ts));
    if a_lo > a_hi + 1e-6 || ts <= 0.0 || !ts.is_finite() { return None; }

    // On burst streams, reject any mid-drag silence exceeding the un-stretched cadence.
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
                if gap > (nk + 0.75) * ts_check { return None; }
            }
        }
    }
    Some(ts)
}

/// Evaluates release velocity using smooth Gaussian recency-weighted pairwise
/// linear least squares (LSQ1): `sum(w_i * w_j * dt * dp) / sum(w_i * w_j * dt^2)`.
fn solve_lsq1(pts: &[(f32, f64)]) -> f64 {
    let n = pts.len();
    if n < 2 { return 0.0; }
    let (p_ref, t_ref) = pts[n - 1];
    let span = t_ref - pts[0].1;
    if span <= 0.0 { return 0.0; }
    if n == 2 {
        return (f64::from(p_ref) - f64::from(pts[0].0)) * 1_000_000.0 / span.max(MIN_US as f64);
    }

    // Age-weighted step stationarity smoothly adapts `tau` from `TAU_SHORT_US`
    // (speed transitions, pauses, post-pause flicks) to `TAU_STEADY_US` (jittered steady drags).
    let (mut dp_err, mut dt_err) = (0.0f64, 0.0f64);
    let mut prev: Option<(f64, f64)> = None;
    for i in 0..(n - 1) {
        let dp = (f64::from(pts[i + 1].0) - f64::from(pts[i].0)).abs();
        let dt = pts[i + 1].1 - pts[i].1;
        if dt <= 0.0 { continue; }
        if let Some((p_dp, p_dt)) = prev {
            let age = (t_ref - pts[i + 1].1) / TAU_STEADY_US;
            let w_age = (-(age * age)).exp();
            dp_err = dp_err.max(w_age * rel_sq_diff(p_dp, dp));
            dt_err = dt_err.max(w_age * rel_sq_diff(p_dt, dt));
        }
        prev = Some((dp, dt));
    }
    let steady = if prev.is_some() {
        (-dp_err / 0.015 - (dt_err - 0.18).max(0.0) / 0.04).exp()
    } else { 0.0 };
    let tau = TAU_SHORT_US + (TAU_STEADY_US - TAU_SHORT_US) * steady;

    let mut ws = [0.0f64; MAX_PTS];
    for i in 0..n {
        let a = (t_ref - pts[i].1) / tau;
        ws[i] = (-(a * a)).exp();
    }
    let (mut num, mut den) = (0.0, 0.0);
    for i in 0..n {
        let (pi, ti, wi) = (f64::from(pts[i].0), pts[i].1, ws[i]);
        for j in (i + 1)..n {
            let dt = (pts[j].1 - ti) / span;
            let w = wi * ws[j] * dt;
            num += w * (f64::from(pts[j].0) - pi);
            den += w * dt;
        }
    }
    if den <= f64::MIN_POSITIVE { 0.0 } else { (num / den) * 1_000_000.0 / span }
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(super) struct DragVelocity {
    origin: Mark,
    origin_tail: Mark,
    origin_n: u64,
    origin_same_ts: bool,
    origin_in_window: bool,
    prev_evicted_us: u64,
    buckets: [Bucket; CAPACITY],
    head: usize,
    len: usize,
    total_samples: u64,
    last_us: u64,
    pub(super) latest: f32,
    pub(super) speed: f32,
}

impl DragVelocity {
    pub(super) const fn new(position: f32, us: u64) -> Self {
        let origin = Mark { pos: position, us };
        Self {
            origin, origin_tail: origin, origin_n: 1, origin_same_ts: false,
            origin_in_window: true, prev_evicted_us: us,
            buckets: [Bucket::ZERO; CAPACITY], head: 0, len: 0, total_samples: 0,
            last_us: us, latest: position, speed: 0.0,
        }
    }

    fn bucket(&self, i: usize) -> Bucket { self.buckets[(self.head + i) % CAPACITY] }

    fn newest_first_us(&self) -> u64 {
        if self.len == 0 { self.origin.us } else { self.bucket(self.len - 1).first_us }
    }

    /// Detects an isolated 1x/2x display-frame quantization beat (Windows
    /// 15.625 ms ticks + 60 Hz, sub-display-rate sensors, or an early final
    /// lift flush) using degree-0 scale-invariant displacement consistency.
    fn frame_beat(&self) -> Option<FrameBeat> {
        let m = self.len;
        if m < 4 { return None; }
        let n_gaps = m - 1;
        let (mut gaps, mut dps) = ([0u64; CAPACITY], [0.0f64; CAPACITY]);
        let (mut frame, mut max_gap) = (u64::MAX, 0u64);
        for k in 0..n_gaps {
            let (prev, curr) = (self.bucket(k), self.bucket(k + 1));
            let g = curr.first_us.saturating_sub(prev.first_us);
            gaps[k] = g;
            dps[k] = (f64::from(curr.last_pos) - f64::from(prev.last_pos)).abs();
            max_gap = max_gap.max(g);
            if k + 1 < n_gaps { frame = frame.min(g); }
        }
        if frame == 0 || frame == u64::MAX || max_gap > FRAME_BEAT_MAX_US { return None; }

        let f = frame as f64;
        let (mut one_x, mut skips) = ([false; CAPACITY], [0usize; CAPACITY]);
        let (mut n_one_x, mut skip_count, mut prev_skip, mut conf) = (0usize, 0usize, false, 1.0f64);
        for k in 0..(n_gaps - 1) {
            let r = gaps[k] as f64 / f;
            if r <= 1.15 {
                prev_skip = false;
                one_x[k] = true;
                n_one_x += 1;
                conf = conf.min(smooth_drop((r - 1.0).abs(), 0.05, 0.15));
            } else if (1.85..=2.15).contains(&r) {
                if prev_skip { return None; }
                skips[skip_count] = k;
                skip_count += 1;
                prev_skip = true;
                conf = conf.min(smooth_drop((r - 2.0).abs(), 0.05, 0.15));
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
        } else if (1.85..=2.15).contains(&last_r) {
            if prev_skip { return None; }
            skips[skip_count] = last_k;
            skip_count += 1;
            conf = conf.min(smooth_drop((last_r - 2.0).abs(), 0.05, 0.15));
        } else { return None; }

        if (skip_count == 0 && !early_last) || n_one_x == 0 || conf <= 0.0 { return None; }

        let adj_dp_conf = |idx: usize| -> f64 {
            let dp = dps[idx];
            if dp <= 0.0 { return 0.0; }
            let (mut best_near, mut has_near, mut best_all) = (0.0f64, false, 0.0f64);
            for j in 0..n_gaps {
                if !one_x[j] || dps[j] <= 0.0 { continue; }
                let c = smooth_drop((dp / dps[j]).max(dps[j] / dp), 1.15, 1.50);
                best_all = best_all.max(c);
                if j.abs_diff(idx) <= 2 { has_near = true; best_near = best_near.max(c); }
            }
            if has_near { best_near } else { best_all }
        };

        for &si in &skips[..skip_count] { conf = conf.min(adj_dp_conf(si)); }
        if early_last { conf = conf.min(adj_dp_conf(last_k)); }
        conf = conf.min(smooth_drop(max_gap as f64, 34_000.0, FRAME_BEAT_MAX_US as f64));
        if conf <= 0.0 { return None; }

        Some(FrameBeat {
            frame_us: frame, skip_count,
            first_skip: if skip_count > 0 { skips[0] } else { 0 },
            last_skip: if skip_count > 0 { skips[skip_count - 1] } else { 0 },
            full_gaps: n_gaps - usize::from(early_last),
            confidence: conf,
        })
    }

    fn fill_buckets(&self, start_stamped: bool, out: &mut [Bucket; MAX_WORK]) -> usize {
        let mut n = 0;
        if start_stamped && self.origin_in_window && self.origin_same_ts {
            out[n] = Bucket {
                first_pos: self.origin.pos, last_pos: self.origin_tail.pos,
                first_us: self.origin.us, last_us: self.origin_tail.us,
                first_idx: 0, last_idx: self.origin_n.saturating_sub(1),
            };
            n += 1;
        } else if !start_stamped && self.origin_in_window && self.origin_n >= 2 && !self.origin_same_ts {
            out[n] = Bucket::single(self.origin_tail.pos, self.origin_tail.us, self.origin_n.saturating_sub(1));
            n += 1;
        }
        for i in 0..self.len { out[n] = self.bucket(i); n += 1; }
        n
    }

    fn eval_raw(&self) -> f64 {
        let (mut pts, mut n_pts) = ([(0.0f32, 0.0f64); MAX_PTS], 0usize);
        let base_us = if self.origin_in_window { self.origin.us } else { self.bucket(0).first_us };
        if self.origin_in_window { pts[n_pts] = (self.origin.pos, 0.0); n_pts += 1; }
        for i in 0..self.len {
            let b = self.bucket(i);
            if b.last_us.saturating_sub(b.first_us) >= MIN_US / 2 {
                pts[n_pts] = (b.first_pos, b.first_us.saturating_sub(base_us) as f64);
                n_pts += 1;
            }
            pts[n_pts] = (b.last_pos, b.last_us.saturating_sub(base_us) as f64);
            n_pts += 1;
        }
        solve_lsq1(&pts[..n_pts])
    }

    fn estimate_speed(&self) -> f64 {
        let m = self.len;
        if m == 0 { return 0.0; }
        if m == 1 {
            let b = self.bucket(0);
            return speed_between(self.origin.pos, self.origin.us, b.first_pos, b.first_us);
        }

        let has_burst = (self.origin_in_window && self.origin_same_ts && self.origin_n >= 2)
            || (0..m).any(|i| { let b = self.bucket(i); b.last_idx > b.first_idx });
        let beat = if has_burst { None } else { self.frame_beat() };
        let (mut work, mut n_work, mut ts) = ([Bucket::ZERO; MAX_WORK], 0usize, None);
        if has_burst || beat.is_some() {
            let allow_start = self.origin_same_ts
                || (0..m).all(|i| { let b = self.bucket(i); b.first_us == b.last_us });
            let prefer_start = self.origin_same_ts;
            for is_start in [prefer_start, !prefer_start] {
                if is_start && !allow_start { continue; }
                n_work = self.fill_buckets(is_start, &mut work);
                if let Some(period) = fit_causal_period(&work[..n_work], self.prev_evicted_us, is_start, has_burst, beat) {
                    ts = Some(period);
                    break;
                }
            }
        }

        let Some(period) = ts else { return self.eval_raw(); };
        let (mut pts, mut n_pts) = ([(0.0f32, 0.0f64); MAX_PTS], 0usize);
        let base_idx = work[0].first_idx;
        for b in &work[..n_work] {
            pts[n_pts] = (b.first_pos, (b.first_idx.saturating_sub(base_idx) as f64) * period);
            n_pts += 1;
            if b.last_idx > b.first_idx {
                pts[n_pts] = (b.last_pos, (b.last_idx.saturating_sub(base_idx) as f64) * period);
                n_pts += 1;
            }
        }
        let v_causal = solve_lsq1(&pts[..n_pts]);
        if let Some(b) = beat && b.confidence < 1.0 {
            return (1.0 - b.confidence) * self.eval_raw() + b.confidence * v_causal;
        }
        v_causal
    }

    fn record(&mut self, next: Mark) {
        self.total_samples = self.total_samples.saturating_add(1);
        if next.us.saturating_sub(self.newest_first_us()) < MIN_US {
            if self.len > 0 {
                let slot = (self.head + self.len - 1) % CAPACITY;
                self.buckets[slot].last_pos = next.pos;
                self.buckets[slot].last_us = next.us;
                self.buckets[slot].last_idx = self.total_samples;
            } else {
                if next.us == self.origin.us { self.origin_same_ts = true; }
                self.origin_tail = next;
                self.origin_n = self.origin_n.saturating_add(1);
            }
            return;
        }
        while self.len > 0 && (next.us.saturating_sub(self.buckets[self.head].first_us) > WINDOW_US || self.len == CAPACITY) {
            self.prev_evicted_us = self.buckets[self.head].first_us;
            self.head = (self.head + 1) % CAPACITY;
            self.len -= 1;
            self.origin_in_window = false;
            if self.len == 0 {
                *self = Self::new(self.latest, self.last_us);
                self.total_samples = 1;
            }
        }
        let slot = (self.head + self.len) % CAPACITY;
        self.buckets[slot] = Bucket::single(next.pos, next.us, self.total_samples);
        self.len += 1;
    }

    /// Retire the entire old direction before considering elapsed time.
    fn accept(&mut self, next: Mark) -> bool {
        if !next.pos.is_finite() || next.us < self.last_us { return false; }
        if next.us.saturating_sub(self.last_us) > WINDOW_US {
            *self = Self::new(next.pos, next.us);
            return false;
        }
        let step = f64::from(next.pos) - f64::from(self.latest);
        let dir = f64::from(self.latest) - f64::from(self.origin.pos);
        if step * dir < 0.0 { *self = Self::new(self.latest, self.last_us); }
        true
    }

    pub(super) fn sample(&mut self, position: f32, us: u64, flipped: bool) {
        let next = Mark { pos: position, us };
        if !self.accept(next) || position == self.latest { return; }
        self.record(next);
        self.latest = position;
        self.last_us = us;
        let speed = clamp_velocity(self.estimate_speed());
        self.speed = if flipped { -speed } else { speed };
    }

    pub(super) fn lift(&mut self, position: f32, us: u64, flipped: bool) {
        let end = Mark { pos: position, us };
        if !self.accept(end) { return; }
        let tail = Mark { pos: self.latest, us: self.last_us };
        let raw = if self.len >= 2 {
            let v0 = if flipped { -f64::from(self.speed) } else { f64::from(self.speed) };
            held_lift(f64::from(position) - f64::from(tail.pos), us.saturating_sub(tail.us), v0)
        } else if self.len == 1 {
            if self.origin_same_ts {
                let v_tail = speed_between(self.origin_tail.pos, self.origin_tail.us, tail.pos, tail.us);
                let tick = tail.us.saturating_sub(self.origin_tail.us);
                let span_end = end.us.saturating_sub(self.origin_tail.us).max(tick.saturating_mul(2));
                let v_end = speed_between(self.origin_tail.pos, 0, end.pos, span_end);
                if v_end.abs() > v_tail.abs() { v_end } else { v_tail }
            } else {
                let base_dx = f64::from(tail.pos) - f64::from(self.origin_tail.pos);
                let dx = f64::from(end.pos) - f64::from(tail.pos);
                let span_end = end.us.saturating_sub(self.origin_tail.us).max(MIN_US) as f64;
                let dt_lift = end.us.saturating_sub(tail.us);
                let hold = ((RECENT_US as f64) - (dt_lift as f64)).max(0.0);
                let extra_t = if base_dx * dx > 0.0 && base_dx.abs() > 0.0 {
                    hold * (dx.abs() / base_dx.abs()).min(1.0)
                } else { 0.0 };
                let v_total = (base_dx + dx) * 1_000_000.0 / (span_end + extra_t);
                let v_prior = speed_between(self.origin_tail.pos, self.origin_tail.us, tail.pos, tail.us);
                let v_lift = held_lift(dx, dt_lift, v_prior);
                if v_lift.abs() > v_total.abs() { v_lift } else { v_total }
            }
        } else {
            speed_between(self.origin.pos, self.origin.us, end.pos, end.us)
        };
        let speed = clamp_velocity(raw);
        let signed = if flipped { -speed } else { speed };
        if signed.abs() > self.speed.abs() { self.speed = signed; }
        self.latest = position;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    type TraceCase<'a> = (&'a [(f32, u64)], (f32, u64));

    fn replay(origin: (f32, u64), moves: &[(f32, u64)], lift: (f32, u64), flipped: bool) -> (f32, f32) {
        let mut v = DragVelocity::new(origin.0, origin.1);
        for &(p, us) in moves { v.sample(p, us, flipped); }
        let after_moves = v.speed;
        v.lift(lift.0, lift.1, flipped);
        (after_moves, v.speed)
    }

    #[test]
    fn exact_linear_scale_odd_and_translation_invariance() {
        let traces: &[TraceCase<'_>] = &[
            (&[(1.5, 16_667), (3.0, 16_697), (4.5, 33_333), (6.0, 33_363), (7.5, 50_000), (9.0, 50_030), (10.5, 66_667), (12.0, 66_697)], (13.5, 74_697)),
            (&[(1.0, 16_667), (2.0, 16_697), (3.0, 33_333), (4.0, 33_363), (5.0, 50_000), (6.0, 50_030), (11.0, 66_667), (16.0, 66_697), (21.0, 83_000)], (29.0, 91_000)),
            (&[(12.0, 16_667), (24.0, 33_333), (36.0, 50_000), (37.0, 66_667), (38.0, 83_333), (39.0, 100_000)], (39.0, 101_000)),
            (&[(1.0, 10_000), (2.0, 20_000), (3.0, 30_000), (8.0, 80_000), (14.0, 88_000), (20.0, 96_000)], (27.0, 104_000)),
            (&[(1.0, 0), (2.0, 0), (3.0, 0), (4.0, 16_000), (5.0, 16_000), (6.0, 16_000), (7.0, 16_000), (8.0, 32_000)], (8.5, 32_001)),
            (&[(10.0, 16_667), (20.0, 33_333), (30.0, 50_000), (40.0, 83_333), (50.0, 100_000)], (50.0, 101_000)),
            (&[(6.67, 16_667)], (13.33, 16_668)),
        ];
        for &(moves, lift) in traces {
            let (base_m, base_l) = replay((0.0, 0), moves, lift, false);
            assert!(base_m.abs() > 0.0 && base_l.abs() > 0.0);
            for &k in &[0.25f32, 0.5, 1.0, 2.0, 4.0] {
                let scaled: Vec<(f32, u64)> = moves.iter().map(|&(p, u)| (p * k, u)).collect();
                let (sm, sl) = replay((0.0, 0), &scaled, (lift.0 * k, lift.1), false);
                let eps = 1e-3 * k.max(1.0);
                assert!((sm - k * base_m).abs() <= eps, "k={k}: {sm} vs {}", k * base_m);
                assert!((sl - k * base_l).abs() <= eps, "k={k}: {sl} vs {}", k * base_l);
            }
            let negated: Vec<(f32, u64)> = moves.iter().map(|&(p, u)| (-p, u)).collect();
            let (nm, nl) = replay((0.0, 0), &negated, (-lift.0, lift.1), false);
            assert!((nm + base_m).abs() <= 1e-3 && (nl + base_l).abs() <= 1e-3);
            let (fm, fl) = replay((0.0, 0), moves, lift, true);
            assert!((fm + base_m).abs() <= 1e-3 && (fl + base_l).abs() <= 1e-3);
            let shifted: Vec<(f32, u64)> = moves.iter().map(|&(p, u)| (p + 137.5, u)).collect();
            let (tm, tl) = replay((137.5, 0), &shifted, (lift.0 + 137.5, lift.1), false);
            assert!((tm - base_m).abs() <= 1e-2 && (tl - base_l).abs() <= 1e-2);
        }
    }

    #[test]
    fn saturating_sample_counter_never_overflows() {
        for start_count in [u64::from(u32::MAX) - 1, u64::MAX - 1] {
            let mut v = DragVelocity::new(0.0, 0);
            v.total_samples = start_count;
            for &(p, us) in &[
                (4.0, 16_667), (8.0, 16_697), (12.0, 33_333),
                (16.0, 33_363), (20.0, 50_000), (24.0, 50_030),
            ] {
                v.sample(p, us, false);
                assert!(v.speed.is_finite() && v.speed >= 0.0);
            }
            v.lift(24.0, 51_000, false);
            assert!(v.speed.is_finite() && v.speed >= 0.0);
        }
    }
}
