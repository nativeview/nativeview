//! Directional velocity in logical pixels per second.
//!
//! Hardware digitizers sample at a steady sensor cadence while hosts drain
//! bursts per frame or quantize timestamps to coarse ticks. We reconstruct the
//! causally consistent digitizer period from timestamp/count bounds (falling
//! back to observed timestamps for variable-rate streams), then evaluate the
//! release velocity with an overdetermined 2nd-order polynomial least-squares
//! fit (LSQ2, falling back to linear LSQ1 for `< 4` points) over the recent
//! 60 ms horizon. Every operation is strictly linear-homogeneous in position:
//! scaling positions by `k > 0` scales velocity by `k`, and negating positions
//! negates velocity, with zero hardcoded spatial or velocity thresholds.

use nativeview_physics::VelocityTrackerConfig;

const DRAG: VelocityTrackerConfig = VelocityTrackerConfig::DRAG;
const MIN_US: u64 = DRAG.min_dt_ms.as_u64() * 1_000;
const WINDOW_US: u64 = DRAG.pause_reset_ms.as_u64() * 1_000;
/// Held-frame floor when a lift arrives within `MIN_US` of the final move.
const RECENT_US: u64 = 2 * MIN_US;
/// Recent regression horizon matching roughly 3–4 display frames at 60 Hz.
const HORIZON_US: f64 = 60_000.0;
/// Microsecond rounding tolerance for integer-truncated host timestamps.
const CAUSAL_EPS_US: f64 = 2.0;
/// Dimensionless jump multiple distinguishing a fresh lift flick from one
/// held-back sample of the ongoing drag.
const LIFT_JUMP_RATIO: f64 = 1.25;
const CAPACITY: usize = (WINDOW_US.div_ceil(MIN_US) as usize + 1).next_power_of_two();
const MAX_WORK: usize = CAPACITY + 1;
const MAX_PTS: usize = 2 * MAX_WORK;

#[derive(Debug, Clone, Copy, PartialEq, Default)]
struct Mark {
    pos: f32,
    us: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
struct Bucket {
    first_pos: f32,
    last_pos: f32,
    first_us: u64,
    last_us: u64,
    first_idx: u32,
    last_idx: u32,
}

impl Bucket {
    const ZERO: Self = Self {
        first_pos: 0.0, last_pos: 0.0, first_us: 0, last_us: 0, first_idx: 0, last_idx: 0,
    };

    const fn single(pos: f32, us: u64, idx: u32) -> Self {
        Self { first_pos: pos, last_pos: pos, first_us: us, last_us: us, first_idx: idx, last_idx: idx }
    }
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

/// Ordinary least-squares slope of `us(idx)` and its sum of squared residuals.
fn ols_slope_and_err(buckets: &[Bucket], base_idx: u32, base_us: u64, use_last: bool) -> Option<(f64, f64)> {
    let xy = |b: &Bucket| if use_last {
        (f64::from(b.last_idx - base_idx), b.last_us.saturating_sub(base_us) as f64)
    } else {
        (f64::from(b.first_idx - base_idx), b.first_us.saturating_sub(base_us) as f64)
    };
    let inv = 1.0 / (buckets.len() as f64);
    let (sx, sy) = buckets.iter().fold((0.0, 0.0), |(ax, ay), b| { let (x, y) = xy(b); (ax + x, ay + y) });
    let (mx, my) = (sx * inv, sy * inv);
    let (num, den) = buckets.iter().fold((0.0, 0.0), |(n, d), b| {
        let (x, y) = xy(b);
        let dx = x - mx;
        (n + dx * (y - my), d + dx * dx)
    });
    if den <= 0.0 || num <= 0.0 { return None; }
    let slope = num / den;
    let err = buckets.iter().fold(0.0, |acc, b| {
        let (x, y) = xy(b);
        let r = (y - my) - slope * (x - mx);
        acc + r * r
    });
    Some((slope, err))
}

/// Checks whether a constant-rate digitizer (`t_j = alpha + j * T_s`) satisfies
/// every bucket's causal timestamp bounds and returns the constrained `T_s`.
fn fit_causal_period(buckets: &[Bucket], prev_first_us: u64, start_stamped: bool) -> Option<f64> {
    let m = buckets.len();
    if m < 2 { return None; }
    let base_us = prev_first_us.min(buckets[0].first_us);
    let base_idx = buckets[0].first_idx;
    let (mut lowers, mut uppers) = ([(0u32, 0.0f64); MAX_PTS], [(0u32, 0.0f64); MAX_PTS]);
    let (mut n_low, mut n_up) = (0usize, 0usize);
    let push = |buf: &mut [(u32, f64); MAX_PTS], n: &mut usize, idx: u32, val: f64| {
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
        let fu = b.first_us.saturating_sub(base_us) as f64;
        let lu = b.last_us.saturating_sub(base_us) as f64;
        let (a, c) = (b.first_idx - base_idx, b.last_idx - base_idx);
        if !start_stamped {
            let prev = if k == 0 { prev_first_us } else { buckets[k - 1].first_us };
            push(&mut lowers, &mut n_low, a, prev.saturating_sub(base_us) as f64 - CAUSAL_EPS_US);
            push(&mut uppers, &mut n_up, a, fu + CAUSAL_EPS_US);
            if c > a { push(&mut uppers, &mut n_up, c, lu + CAUSAL_EPS_US); }
            // Completeness: sample `c + 1` was not drained into this frame.
            push(&mut lowers, &mut n_low, c + 1, fu - CAUSAL_EPS_US);
        } else {
            push(&mut lowers, &mut n_low, a, fu - CAUSAL_EPS_US);
            if c > a { push(&mut lowers, &mut n_low, c, lu - CAUSAL_EPS_US); }
            let next_fu = if k + 1 < m { buckets[k + 1].first_us.saturating_sub(base_us) as f64 } else { f64::INFINITY };
            push(&mut uppers, &mut n_up, c, (fu + tick).min(next_fu) + CAUSAL_EPS_US);
            if k > 0 && a > 0 { push(&mut uppers, &mut n_up, a - 1, fu + CAUSAL_EPS_US); }
        }
    }

    let (mut ts_min, mut ts_max) = (0.0f64, f64::INFINITY);
    for &(il, lo) in &lowers[..n_low] {
        for &(iu, hi) in &uppers[..n_up] {
            if iu > il { ts_max = ts_max.min((hi - lo) / f64::from(iu - il)); }
            else if il > iu { ts_min = ts_min.max((lo - hi) / f64::from(il - iu)); }
            else if lo > hi { return None; }
        }
    }
    if ts_min > ts_max || !ts_max.is_finite() || ts_max <= 0.0 { return None; }

    let ols = match (
        ols_slope_and_err(buckets, base_idx, base_us, false),
        ols_slope_and_err(buckets, base_idx, base_us, true),
    ) {
        (Some((sf, ef)), Some((sl, el))) => if ef <= el { sf } else { sl },
        (Some((s, _)), None) | (None, Some((s, _))) => s,
        (None, None) => 0.5 * (ts_min + ts_max),
    };
    let ts = ols.clamp(ts_min, ts_max);
    let a_lo = lowers[..n_low].iter().fold(f64::NEG_INFINITY, |m, &(i, lo)| m.max(lo - f64::from(i) * ts));
    let a_hi = uppers[..n_up].iter().fold(f64::INFINITY, |m, &(i, hi)| m.min(hi - f64::from(i) * ts));
    (a_lo <= a_hi + 1e-6 && ts > 0.0 && ts.is_finite()).then_some(ts)
}

/// Evaluates release velocity at the newest sample (`u = 0`) using overdetermined
/// quadratic least squares (LSQ2 for `n >= 4`), falling back to linear LSQ1.
fn solve_lsq(pts: &[(f32, f64)]) -> f64 {
    let n = pts.len();
    if n < 2 { return 0.0; }
    let (p_ref, t_ref) = pts[n - 1];
    let span = t_ref - pts[0].1;
    if span <= 0.0 { return 0.0; }
    if n == 2 {
        return (f64::from(p_ref) - f64::from(pts[0].0)) * 1_000_000.0 / span.max(MIN_US as f64);
    }
    let (mut s0, mut s1, mut s2, mut s3, mut s4) = (0.0, 0.0, 0.0, 0.0, 0.0);
    let (mut y0, mut y1, mut y2) = (0.0, 0.0, 0.0);
    for &(p, t) in pts {
        let (u, y) = ((t - t_ref) / span, f64::from(p) - f64::from(p_ref));
        let u2 = u * u;
        s0 += 1.0; s1 += u; s2 += u2; s3 += u2 * u; s4 += u2 * u2;
        y0 += y; y1 += u * y; y2 += u2 * y;
    }
    let linear = || {
        let denom = s0 * s2 - s1 * s1;
        if denom.abs() < 1e-18 { 0.0 } else { ((s0 * y1 - s1 * y0) / denom) * 1_000_000.0 / span }
    };
    if n < 4 { return linear(); }
    // Closed-form row-1 cofactor solution of the 3x3 symmetric normal matrix.
    let (c00, c01, c02) = (s2 * s4 - s3 * s3, s2 * s3 - s1 * s4, s1 * s3 - s2 * s2);
    let det = s0 * c00 + s1 * c01 + s2 * c02;
    if det.abs() < 1e-12 { return linear(); }
    let (c11, c12) = (s0 * s4 - s2 * s2, s1 * s2 - s0 * s3);
    ((c01 * y0 + c11 * y1 + c12 * y2) / det) * 1_000_000.0 / span
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(super) struct DragVelocity {
    origin: Mark,
    origin_tail: Mark,
    origin_n: u32,
    origin_same_ts: bool,
    origin_in_window: bool,
    prev_evicted_us: u64,
    buckets: [Bucket; CAPACITY],
    head: usize,
    len: usize,
    total_samples: u32,
    last_us: u64,
    sample_period_us: f64,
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
            last_us: us, sample_period_us: MIN_US as f64, latest: position, speed: 0.0,
        }
    }

    fn bucket(&self, i: usize) -> Bucket { self.buckets[(self.head + i) % CAPACITY] }

    fn newest_first_us(&self) -> u64 {
        if self.len == 0 { self.origin.us } else { self.bucket(self.len - 1).first_us }
    }

    fn fill_buckets(&self, start_stamped: bool, out: &mut [Bucket; MAX_WORK]) -> usize {
        let mut n = 0;
        if start_stamped && self.origin_in_window && self.origin_same_ts {
            out[n] = Bucket {
                first_pos: self.origin.pos, last_pos: self.origin_tail.pos,
                first_us: self.origin.us, last_us: self.origin_tail.us,
                first_idx: 0, last_idx: self.origin_n - 1,
            };
            n += 1;
        } else if !start_stamped && self.origin_in_window && self.origin_n >= 2 && !self.origin_same_ts {
            out[n] = Bucket::single(self.origin_tail.pos, self.origin_tail.us, self.origin_n - 1);
            n += 1;
        }
        for i in 0..self.len {
            out[n] = self.bucket(i);
            n += 1;
        }
        n
    }

    fn estimate_speed(&mut self) -> f64 {
        let m = self.len;
        if m == 0 { return 0.0; }
        if m == 1 {
            let b = self.bucket(0);
            return speed_between(self.origin.pos, self.origin.us, b.first_pos, b.first_us);
        }

        let has_burst = (self.origin_in_window && self.origin_n >= 2)
            || (0..m).any(|i| { let b = self.bucket(i); b.last_idx > b.first_idx });
        let (mut work, mut n_work, mut ts) = ([Bucket::ZERO; MAX_WORK], 0usize, None);
        if has_burst || m >= 3 {
            let prefer_start = self.origin_in_window && self.origin_same_ts;
            for is_start in [prefer_start, !prefer_start] {
                n_work = self.fill_buckets(is_start, &mut work);
                if let Some(period) = fit_causal_period(&work[..n_work], self.prev_evicted_us, is_start) {
                    ts = Some(period);
                    break;
                }
            }
        }

        let (mut pts, mut n_pts) = ([(0.0f32, 0.0f64); MAX_PTS], 0usize);
        if let Some(period) = ts {
            self.sample_period_us = period;
            let base_idx = work[0].first_idx;
            for b in &work[..n_work] {
                pts[n_pts] = (b.first_pos, f64::from(b.first_idx - base_idx) * period);
                n_pts += 1;
                if b.last_idx > b.first_idx {
                    pts[n_pts] = (b.last_pos, f64::from(b.last_idx - base_idx) * period);
                    n_pts += 1;
                }
            }
        } else {
            self.sample_period_us = self.bucket(m - 1).first_us.saturating_sub(self.bucket(m - 2).first_us) as f64;
            let base_us = if self.origin_in_window { self.origin.us } else { self.bucket(0).first_us };
            if self.origin_in_window { pts[n_pts] = (self.origin.pos, 0.0); n_pts += 1; }
            for i in 0..m {
                let b = self.bucket(i);
                pts[n_pts] = (b.last_pos, b.last_us.saturating_sub(base_us) as f64);
                n_pts += 1;
            }
        }

        if n_pts < 2 { return 0.0; }
        let t_end = pts[n_pts - 1].1;
        let mut start = 0usize;
        while start + 2 < n_pts && t_end - pts[start].1 > HORIZON_US + 1.0 { start += 1; }
        solve_lsq(&pts[start..n_pts])
    }

    fn record(&mut self, next: Mark) {
        self.total_samples = self.total_samples.saturating_add(1);
        if next.us - self.newest_first_us() < MIN_US {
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
        while self.len > 0 && (next.us - self.buckets[self.head].first_us > WINDOW_US || self.len == CAPACITY) {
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

    /// Retire the entire old direction before considering elapsed time. Even
    /// two events with the same timestamp can establish a turning point.
    fn accept(&mut self, next: Mark) -> bool {
        if !next.pos.is_finite() || next.us < self.last_us { return false; }
        if next.us - self.last_us > WINDOW_US {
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
            let dt = us.saturating_sub(tail.us);
            let dx = f64::from(position) - f64::from(self.latest);
            if dt >= MIN_US {
                // Compare lift travel against one held-back sample of the ongoing
                // drag using a purely dimensionless ratio.
                let span_held = (dt as f64).max(self.sample_period_us);
                let expected_held = f64::from(self.speed.abs()) * span_held * 1e-6;
                let span = if dx.abs() > LIFT_JUMP_RATIO * expected_held { dt as f64 } else { span_held };
                dx * 1_000_000.0 / span
            } else {
                dx * 1_000_000.0 / (RECENT_US as f64).max(self.sample_period_us)
            }
        } else if self.len == 1 && us - self.newest_first_us() < MIN_US {
            speed_between(self.origin_tail.pos, self.origin.us, tail.pos, tail.us)
        } else {
            speed_between(self.origin.pos, self.origin.us, end.pos, end.us)
        };
        let speed = clamp_velocity(raw);
        if speed.abs() > self.speed.abs() { self.speed = if flipped { -speed } else { speed }; }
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
}
