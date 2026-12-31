//! Directional velocity in logical pixels per second.
//!
//! Hardware digitizers sample at a steady sensor cadence while hosts drain
//! bursts per frame or quantize timestamps to coarse ticks. We reconstruct the
//! causally consistent digitizer period from timestamp/count bounds whenever a
//! genuine burst or scale-invariant isolated display-frame beat is present
//! (rejecting pauses, dropped frames, and refresh-rate drops with C1 confidence
//! tapering), then evaluate release velocity with smooth Gaussian recency-weighted
//! linear least squares (LSQ1). Every pairwise secant slope carries strictly
//! non-negative weight, guaranteeing zero overshoot, zero negative velocities on
//! monotonic forward drags, and exact linear-homogeneity, odd symmetry, and
//! translation invariance with zero hardcoded spatial or velocity thresholds.

mod causal;

use causal::{
    Bucket, CAPACITY, FRAME_BEAT_MAX_US, FrameBeat, MAX_PTS, MAX_WORK, MIN_US, Mark, RECENT_US,
    WINDOW_US, clamp_velocity, fit_causal_period, held_lift, smooth_drop, solve_lsq1,
    speed_between,
};

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(super) struct DragVelocity {
    origin: Mark,
    origin_tail: Mark,
    origin_n: u64,
    origin_same_ts: bool,
    origin_in_window: bool,
    prev_evicted_us: u64,
    prev_evicted_pos: f32,
    prev_was_evicted: bool,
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
            origin_in_window: true, prev_evicted_us: us, prev_evicted_pos: position,
            prev_was_evicted: false, buckets: [Bucket::ZERO; CAPACITY], head: 0, len: 0,
            total_samples: 0, last_us: us, latest: position, speed: 0.0,
        }
    }

    fn bucket(&self, i: usize) -> Bucket { self.buckets[(self.head + i) % CAPACITY] }

    fn newest_first_us(&self) -> u64 {
        if self.len == 0 { self.origin.us } else { self.bucket(self.len - 1).first_us }
    }

    /// Detects an isolated 1x/2x display-frame quantization beat (Windows
    /// 15.625 ms ticks + 60 Hz, sub-display-rate sensors, or an early final
    /// lift flush) using immediate-neighbor degree-0 displacement consistency.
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
                conf = conf.min(smooth_drop((r - 1.0).abs(), 0.03, 0.08));
            } else if (1.92..=2.08).contains(&r) {
                if prev_skip { return None; }
                skips[skip_count] = k;
                skip_count += 1;
                prev_skip = true;
                conf = conf.min(smooth_drop((r - 2.0).abs(), 0.03, 0.08));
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
            conf = conf.min(smooth_drop((last_r - 1.0).abs(), 0.03, 0.08));
        } else if (1.92..=2.08).contains(&last_r) {
            if prev_skip { return None; }
            skips[skip_count] = last_k;
            skip_count += 1;
            conf = conf.min(smooth_drop((last_r - 2.0).abs(), 0.03, 0.08));
        } else { return None; }

        if (skip_count == 0 && !early_last) || n_one_x == 0 || conf <= 0.0 { return None; }

        // Compare each 2x skip / early flush strictly against its immediate 1x neighbors
        // so a dropped frame right after a speed drop cannot match an older faster step.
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

        // Include the preceding grid-aligned gap (`prev_evicted_us -> b0.first_us`) when its
        // ratio and displacement match, extending short 4-6 bucket sub-rate runs cleanly.
        let mut full_gaps = n_gaps - usize::from(early_last);
        let mut first_skip = if skip_count > 0 { skips[0] } else { 0 };
        let mut last_skip = if skip_count > 0 { skips[skip_count - 1] } else { 0 };
        if self.prev_was_evicted || (self.origin_n == 1 && !self.origin_same_ts) {
            let b0 = self.bucket(0);
            let lg = b0.first_us.saturating_sub(self.prev_evicted_us);
            let ldp = (f64::from(b0.last_pos) - f64::from(self.prev_evicted_pos)).abs();
            let lr = lg as f64 / f;
            let first_1x_dp = (0..n_gaps).find(|&k| one_x[k] && dps[k] > 0.0).map_or(0.0, |k| dps[k]);
            if first_1x_dp > 0.0 && ldp > 0.0 && (ldp / first_1x_dp).max(first_1x_dp / ldp) <= 1.25 {
                if (lr - 1.0).abs() <= 0.05 {
                    full_gaps += 1;
                    if skip_count > 0 { first_skip += 1; last_skip += 1; }
                } else if (lr - 2.0).abs() <= 0.05 && (skip_count == 0 || skips[0] > 0) {
                    full_gaps += 1;
                    last_skip = if skip_count > 0 { last_skip + 1 } else { 0 };
                    first_skip = 0;
                    skip_count += 1;
                }
            }
        }

        Some(FrameBeat { frame_us: frame, skip_count, first_skip, last_skip, full_gaps, confidence: conf })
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
        let (mut pts, mut n_pts) = ([(0.0f32, 0.0f64, 0.0f64); MAX_PTS], 0usize);
        let base_us = if self.origin_in_window { self.origin.us } else { self.bucket(0).first_us };
        let base_idx = if self.origin_in_window { 0 } else { self.bucket(0).first_idx };
        if self.origin_in_window { pts[n_pts] = (self.origin.pos, 0.0, 0.0); n_pts += 1; }
        for i in 0..self.len {
            let b = self.bucket(i);
            if b.last_us.saturating_sub(b.first_us) >= MIN_US / 2 {
                pts[n_pts] = (
                    b.first_pos,
                    b.first_us.saturating_sub(base_us) as f64,
                    b.first_idx.saturating_sub(base_idx) as f64,
                );
                n_pts += 1;
            }
            pts[n_pts] = (
                b.last_pos,
                b.last_us.saturating_sub(base_us) as f64,
                b.last_idx.saturating_sub(base_idx) as f64,
            );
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
        let (mut work, mut n_work, mut fit) = ([Bucket::ZERO; MAX_WORK], 0usize, None);
        if has_burst || beat.is_some() {
            let allow_start = self.origin_same_ts
                || (0..m).all(|i| { let b = self.bucket(i); b.first_us == b.last_us });
            let n_first = { let b = self.bucket(0); b.last_idx.saturating_sub(b.first_idx).saturating_add(1) };
            let n_last = { let b = self.bucket(m - 1); b.last_idx.saturating_sub(b.first_idx).saturating_add(1) };
            let prefer_start = self.origin_same_ts || (allow_start && n_first > n_last);
            for is_start in [prefer_start, !prefer_start] {
                if is_start && !allow_start { continue; }
                n_work = self.fill_buckets(is_start, &mut work);
                if let Some(res) = fit_causal_period(&work[..n_work], self.prev_evicted_us, is_start, has_burst, beat) {
                    fit = Some(res);
                    break;
                }
            }
        }

        let Some((period, lp_conf)) = fit else { return self.eval_raw(); };
        let (mut pts, mut n_pts) = ([(0.0f32, 0.0f64, 0.0f64); MAX_PTS], 0usize);
        let base_idx = work[0].first_idx;
        for b in &work[..n_work] {
            let d0 = b.first_idx.saturating_sub(base_idx) as f64;
            pts[n_pts] = (b.first_pos, d0 * period, d0);
            n_pts += 1;
            if b.last_idx > b.first_idx {
                let d1 = b.last_idx.saturating_sub(base_idx) as f64;
                pts[n_pts] = (b.last_pos, d1 * period, d1);
                n_pts += 1;
            }
        }
        let v_causal = solve_lsq1(&pts[..n_pts]);
        let conf = match beat { Some(b) => lp_conf.min(b.confidence), None => lp_conf };
        if conf < 1.0 {
            return (1.0 - conf) * self.eval_raw() + conf * v_causal;
        }
        v_causal
    }

    fn record(&mut self, next: Mark) {
        self.total_samples = self.total_samples.saturating_add(1);
        if self.origin_in_window && next.us.saturating_sub(self.origin.us) > WINDOW_US {
            self.origin_in_window = false;
        }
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
            let ev = self.buckets[self.head];
            self.prev_evicted_us = ev.first_us;
            self.prev_evicted_pos = ev.last_pos;
            self.prev_was_evicted = true;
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
        if !self.accept(next) || (position == self.latest && us.saturating_sub(self.newest_first_us()) < MIN_US) {
            return;
        }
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
            held_lift(f64::from(position) - f64::from(tail.pos), us.saturating_sub(tail.us), v0, RECENT_US)
        } else if self.len == 1 {
            if self.origin_same_ts {
                let v_tail = speed_between(self.origin_tail.pos, self.origin_tail.us, tail.pos, tail.us);
                let tick = tail.us.saturating_sub(self.origin_tail.us);
                let span_end = end.us.saturating_sub(self.origin_tail.us).max(tick.saturating_mul(2));
                let v_end = speed_between(self.origin_tail.pos, 0, end.pos, span_end);
                if v_end.abs() > v_tail.abs() { v_end } else { v_tail }
            } else {
                let anchor = if tail.us.saturating_sub(self.origin_tail.us) >= MIN_US {
                    self.origin_tail
                } else {
                    self.origin
                };
                let base_dx = f64::from(tail.pos) - f64::from(anchor.pos);
                let dx = f64::from(end.pos) - f64::from(tail.pos);
                let span_end = end.us.saturating_sub(anchor.us).max(MIN_US) as f64;
                let dt_lift = end.us.saturating_sub(tail.us);
                let first_dt = tail.us.saturating_sub(self.origin.us).min(RECENT_US);
                let hold_cap = if self.origin_n == 1 { first_dt } else { RECENT_US };
                let hold = ((hold_cap as f64) - (dt_lift as f64)).max(0.0);
                let extra_t = if base_dx * dx > 0.0 && base_dx.abs() > 0.0 {
                    hold * (dx.abs() / base_dx.abs()).min(1.0)
                } else { 0.0 };
                let v_total = (base_dx + dx) * 1_000_000.0 / (span_end + extra_t);
                let v_prior = speed_between(anchor.pos, anchor.us, tail.pos, tail.us);
                let v_lift = held_lift(dx, dt_lift, v_prior, hold_cap);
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
            (&[(1.0, 10_000), (1.0, 60_000), (11.0, 68_333)], (11.0, 69_333)),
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
