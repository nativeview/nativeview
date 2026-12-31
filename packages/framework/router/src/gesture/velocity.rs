//! Directional velocity in logical pixels per second.
//!
//! Hardware digitizers sample at a steady sensor cadence while hosts drain
//! bursts per frame or quantize timestamps to coarse ticks. We reconstruct the
//! causally consistent digitizer period from timestamp/count bounds whenever a
//! genuine burst or repeating display-frame beat is present (rejecting pauses
//! and falling back to observed timestamps for variable-rate streams), then
//! evaluate release velocity with linear least squares (LSQ1) over the recent
//! 33 ms horizon. Because LSQ1 is strictly a non-negative weighted average of
//! pairwise secant slopes, the estimate never overshoots speed transitions and
//! never produces a negative velocity on a monotonic forward drag. Every
//! operation is strictly linear-homogeneous in position: scaling positions by
//! `k > 0` scales velocity by `k`, and negating positions negates velocity,
//! with zero hardcoded spatial or velocity thresholds.

use nativeview_physics::VelocityTrackerConfig;

const DRAG: VelocityTrackerConfig = VelocityTrackerConfig::DRAG;
const MIN_US: u64 = DRAG.min_dt_ms.as_u64() * 1_000;
const WINDOW_US: u64 = DRAG.pause_reset_ms.as_u64() * 1_000;
/// Held-frame span (one 60 Hz frame) when a lift arrives shortly after the final move.
const RECENT_US: u64 = 16_667;
/// Regression horizon for causally reconstructed jitter-free sensor timestamps (~2 frames at 60 Hz).
const HORIZON_US: f64 = 33_000.0;
/// Regression horizon for raw observed timestamps (two 60 Hz frames plus ~5 ms jitter tolerance).
const RAW_HORIZON_US: f64 = 38_500.0;
/// Microsecond rounding tolerance for integer-truncated host timestamps.
const CAUSAL_EPS_US: f64 = 2.0;
/// Fraction of an unobserved held-back lift interval attributed to the lift itself
/// (exact invariance on a held-back frame of any steady drag speed).
const LIFT_HOLD_BETA: f64 = 0.45;
/// Maximum inter-bucket gap (us) eligible as an isolated 2x display-frame skip
/// (covers Windows 15.625 ms x 2 = 31.25 ms and 60 Hz x 2 = 33.33 ms, strictly below pauses).
const FRAME_BEAT_MAX_US: u64 = 36_000;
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
    first_idx: u64,
    last_idx: u64,
}

impl Bucket {
    const ZERO: Self = Self {
        first_pos: 0.0, last_pos: 0.0, first_us: 0, last_us: 0, first_idx: 0, last_idx: 0,
    };

    const fn single(pos: f32, us: u64, idx: u64) -> Self {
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
) -> Option<f64> {
    let m = buckets.len();
    if m < 2 { return None; }
    let base_us = prev_first_us.min(buckets[0].first_us);
    let base_idx = buckets[0].first_idx;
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
        let fu = b.first_us.saturating_sub(base_us) as f64;
        let lu = b.last_us.saturating_sub(base_us) as f64;
        let (a, c) = (b.first_idx.saturating_sub(base_idx), b.last_idx.saturating_sub(base_idx));
        if !start_stamped {
            let prev = if k == 0 { prev_first_us } else { buckets[k - 1].first_us };
            let continuous = b.last_us.saturating_sub(b.first_us) >= MIN_US / 2;
            let lo_a = if continuous { prev.max(b.first_us.saturating_sub(RECENT_US)) } else { prev };
            push(&mut lowers, &mut n_low, a, lo_a.saturating_sub(base_us) as f64 - CAUSAL_EPS_US);
            push(&mut uppers, &mut n_up, a, fu + CAUSAL_EPS_US);
            if c > a { push(&mut uppers, &mut n_up, c, lu + CAUSAL_EPS_US); }
            // Completeness: sample `c + 1` had not arrived by the bucket's end.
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
    let ols = if !start_stamped && m == 2 {
        // Estimate 2-frame period purely from the two frames, never from unaligned `prev_first_us`.
        let n0 = buckets[0].last_idx.saturating_sub(buckets[0].first_idx).saturating_add(1);
        let n1 = buckets[1].last_idx.saturating_sub(buckets[1].first_idx).saturating_add(1);
        if n0 == n1 {
            ols_slope(buckets, base_idx, base_us, true).unwrap_or(mid)
        } else {
            let df = buckets[1].first_us.saturating_sub(buckets[0].first_us) as f64;
            let avg_n = 0.5 * (n0.saturating_add(n1) as f64);
            if df > 0.0 && avg_n > 0.0 { df / avg_n } else { mid }
        }
    } else {
        // Arrival-stamped frames track `last_idx`; start-stamped ticks track `first_idx`.
        ols_slope(buckets, base_idx, base_us, !start_stamped)
            .or_else(|| ols_slope(buckets, base_idx, base_us, start_stamped))
            .unwrap_or(mid)
    };
    let ts = ols.clamp(ts_min, ts_max);
    let a_lo = lowers[..n_low].iter().fold(f64::NEG_INFINITY, |m, &(i, lo)| m.max(lo - (i as f64) * ts));
    let a_hi = uppers[..n_up].iter().fold(f64::INFINITY, |m, &(i, hi)| m.min(hi - (i as f64) * ts));
    if a_lo > a_hi + 1e-6 || ts <= 0.0 || !ts.is_finite() { return None; }

    // On burst streams, reject any mid-drag silence exceeding the un-stretched
    // cadence without a matching burst of accumulated samples. Non-burst streams
    // already passed `has_frame_beat()`'s strict isolated 1x/2x skip validation.
    if has_burst {
        // Use interior gaps when `m >= 3` so an early final lift flush cannot shrink `ref_gap`.
        let gap_end = if m >= 3 { m - 1 } else { m };
        let mut ref_gap = u64::MAX;
        for k in 1..gap_end {
            ref_gap = ref_gap.min(buckets[k].first_us.saturating_sub(buckets[k - 1].last_us));
        }
        if ref_gap > 0 && ref_gap < u64::MAX {
            let edge = |b: &Bucket| if start_stamped { (b.first_us, b.first_idx) } else { (b.last_us, b.last_idx) };
            for k in 1..m {
                let gap = buckets[k].first_us.saturating_sub(buckets[k - 1].last_us) as f64;
                if gap <= 1.15 * (ref_gap as f64) { continue; }
                let mut ts_check = ts;
                // Tighten `ts_check` only from sub-runs that contain actual multi-sample bursts
                // (`dn > frames`), never from 1-sample-per-frame sub-rate runs (e.g. 100 Hz on 120 Hz).
                if k >= 2 {
                    let (t0, i0) = edge(&buckets[0]);
                    let (t1, i1) = edge(&buckets[k - 1]);
                    let (dt, dn) = (t1.saturating_sub(t0) as f64, i1.saturating_sub(i0));
                    if dt > 0.0 && dn > (k - 1) as u64 { ts_check = ts_check.min(dt / (dn as f64)); }
                }
                if k + 3 <= m {
                    let (t0, i0) = edge(&buckets[k]);
                    let (t1, i1) = edge(&buckets[m - 2]);
                    let (dt, dn) = (t1.saturating_sub(t0) as f64, i1.saturating_sub(i0));
                    if dt > 0.0 && dn > (m - 2 - k) as u64 { ts_check = ts_check.min(dt / (dn as f64)); }
                }
                let nk = buckets[k].last_idx.saturating_sub(buckets[k].first_idx).saturating_add(1) as f64;
                if gap > (nk + 0.75) * ts_check {
                    return None;
                }
            }
        }
    }
    Some(ts)
}

/// Evaluates release velocity using linear least squares (LSQ1) via its exact
/// pairwise secant identity `sum(dt * dp) / sum(dt^2)`.
///
/// Every term has non-negative weight `dt^2`, guaranteeing the slope stays inside
/// `[min_secant, max_secant]` (zero overshoot, zero negative values on monotonic
/// drags, bit-exact translation/odd/scale invariance).
fn solve_lsq1(pts: &[(f32, f64)]) -> f64 {
    let n = pts.len();
    if n < 2 { return 0.0; }
    let (p_ref, t_ref) = pts[n - 1];
    let span = t_ref - pts[0].1;
    if span <= 0.0 { return 0.0; }
    if n == 2 {
        return (f64::from(p_ref) - f64::from(pts[0].0)) * 1_000_000.0 / span.max(MIN_US as f64);
    }
    let (mut num, mut den) = (0.0, 0.0);
    for i in 0..n {
        let (pi, ti) = (f64::from(pts[i].0), pts[i].1);
        for &(pj, tj) in &pts[(i + 1)..] {
            let dt = (tj - ti) / span;
            num += dt * (f64::from(pj) - pi);
            den += dt * dt;
        }
    }
    if den <= 1e-18 { 0.0 } else { (num / den) * 1_000_000.0 / span }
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

    /// Detects an isolated 1x/2x display-frame quantization beat (e.g. Windows
    /// 15.625 ms ticks + 60 Hz, 50–59.94 Hz on 60 Hz, 60–89 Hz on 90 Hz,
    /// 90–119 Hz on 120 Hz, or a steady stream ending on an early lift flush)
    /// while rejecting consecutive 2x refresh-rate drops (ProMotion 120→60 Hz)
    /// and mid-drag pauses.
    fn has_frame_beat(&self) -> bool {
        let m = self.len;
        if m < 4 { return false; }
        let mut frame = u64::MAX;
        let mut max_gap = 0u64;
        for k in 1..m {
            let g = self.bucket(k).first_us.saturating_sub(self.bucket(k - 1).first_us);
            max_gap = max_gap.max(g);
            if k + 1 < m { frame = frame.min(g); }
        }
        if frame == 0 || frame == u64::MAX || max_gap > FRAME_BEAT_MAX_US { return false; }
        let f = frame as f64;
        let mut had_skip = false;
        let mut prev_skip = false;
        for k in 1..(m - 1) {
            let r = self.bucket(k).first_us.saturating_sub(self.bucket(k - 1).first_us) as f64 / f;
            if r <= 1.15 {
                prev_skip = false;
            } else if (1.85..=2.15).contains(&r) {
                if prev_skip { return false; }
                had_skip = true;
                prev_skip = true;
            } else {
                return false;
            }
        }
        let last_r = self.bucket(m - 1).first_us.saturating_sub(self.bucket(m - 2).first_us) as f64 / f;
        if last_r <= 1.15 {
            true
        } else if (1.85..=2.15).contains(&last_r) {
            !prev_skip
        } else {
            !prev_skip && had_skip && last_r <= 2.15
        }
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
        for i in 0..self.len {
            out[n] = self.bucket(i);
            n += 1;
        }
        n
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
        let (mut work, mut n_work, mut ts) = ([Bucket::ZERO; MAX_WORK], 0usize, None);
        if has_burst || self.has_frame_beat() {
            let allow_start = self.origin_same_ts
                || (0..m).all(|i| { let b = self.bucket(i); b.first_us == b.last_us });
            let prefer_start = self.origin_same_ts;
            for is_start in [prefer_start, !prefer_start] {
                if is_start && !allow_start { continue; }
                n_work = self.fill_buckets(is_start, &mut work);
                if let Some(period) = fit_causal_period(&work[..n_work], self.prev_evicted_us, is_start, has_burst) {
                    ts = Some(period);
                    break;
                }
            }
        }

        let (mut pts, mut n_pts) = ([(0.0f32, 0.0f64); MAX_PTS], 0usize);
        let horizon = if let Some(period) = ts {
            let base_idx = work[0].first_idx;
            for b in &work[..n_work] {
                pts[n_pts] = (b.first_pos, (b.first_idx.saturating_sub(base_idx) as f64) * period);
                n_pts += 1;
                if b.last_idx > b.first_idx {
                    pts[n_pts] = (b.last_pos, (b.last_idx.saturating_sub(base_idx) as f64) * period);
                    n_pts += 1;
                }
            }
            HORIZON_US
        } else {
            let base_us = if self.origin_in_window { self.origin.us } else { self.bucket(0).first_us };
            if self.origin_in_window { pts[n_pts] = (self.origin.pos, 0.0); n_pts += 1; }
            for i in 0..m {
                let b = self.bucket(i);
                // Preserve continuous high-rate (>125 Hz) bucket-start samples while
                // keeping microsecond-spaced host bursts collapsed to their frame tail.
                if b.last_us.saturating_sub(b.first_us) >= MIN_US / 2 {
                    pts[n_pts] = (b.first_pos, b.first_us.saturating_sub(base_us) as f64);
                    n_pts += 1;
                }
                pts[n_pts] = (b.last_pos, b.last_us.saturating_sub(base_us) as f64);
                n_pts += 1;
            }
            RAW_HORIZON_US
        };

        if n_pts < 2 { return 0.0; }
        let t_end = pts[n_pts - 1].1;
        let mut start = 0usize;
        while start + 2 < n_pts && t_end - pts[start].1 > horizon + 1.0 { start += 1; }
        solve_lsq1(&pts[start..n_pts])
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

    /// Retire the entire old direction before considering elapsed time. Even
    /// two events with the same timestamp can establish a turning point.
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
            let dx = f64::from(position) - f64::from(tail.pos);
            if dx == 0.0 {
                0.0
            } else {
                // Smoothly account for up to one held-back 60 Hz frame (`RECENT_US`)
                // while preserving exact velocity invariance on a steady held sample.
                let dt_eff = us.saturating_sub(tail.us).max(MIN_US) as f64;
                let hold = ((RECENT_US as f64) - dt_eff).max(0.0);
                let v0 = if flipped { -f64::from(self.speed) } else { f64::from(self.speed) };
                let prior = if dx * v0 > 0.0 { v0.abs() } else { 0.0 };
                let mag = (dx.abs() - (1.0 - LIFT_HOLD_BETA) * prior * hold * 1e-6).max(0.0)
                    * 1_000_000.0
                    / (dt_eff + LIFT_HOLD_BETA * hold);
                mag.copysign(dx)
            }
        } else if self.len == 1 {
            if self.origin_same_ts {
                // Two quantized ticks: moves up to `tail` span one tick, while lift
                // travel spans at least two ticks continuously across all timestamps.
                let v_tail = speed_between(self.origin_tail.pos, self.origin_tail.us, tail.pos, tail.us);
                let tick = tail.us.saturating_sub(self.origin_tail.us);
                let span_end = end.us.saturating_sub(self.origin_tail.us).max(tick.saturating_mul(2));
                let v_end = speed_between(self.origin_tail.pos, 0, end.pos, span_end);
                if v_end.abs() > v_tail.abs() { v_end } else { v_tail }
            } else {
                speed_between(self.origin_tail.pos, self.origin_tail.us, end.pos, end.us)
            }
        } else {
            speed_between(self.origin.pos, self.origin.us, end.pos, end.us)
        };
        let speed = clamp_velocity(raw);
        let signed = if flipped { -speed } else { speed };
        if signed.abs() > self.speed.abs() {
            self.speed = signed;
        }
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

    #[test]
    fn saturating_sample_counter_never_overflows() {
        for start_count in [u64::from(u32::MAX) - 1, u64::MAX - 1] {
            let mut v = DragVelocity::new(0.0, 0);
            v.total_samples = start_count;
            for &(p, us) in &[
                (4.0, 16_667), (8.0, 16_697),
                (12.0, 33_333), (16.0, 33_363),
                (20.0, 50_000), (24.0, 50_030),
            ] {
                v.sample(p, us, false);
                assert!(v.speed.is_finite() && v.speed >= 0.0);
            }
            v.lift(24.0, 51_000, false);
            assert!(v.speed.is_finite() && v.speed >= 0.0);
        }
    }
}
