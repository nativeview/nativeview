//! Directional velocity in logical pixels per second.
//!
//! Raw pointer samples are retained losslessly in a zero-allocation stack ring
//! buffer across the tracking window. At evaluation time, bursts separated by
//! `< B_CUT_US` are clustered with C1 confidence tapering, isolated display-frame
//! quantization beats are detected scale-invariantly, aging leading samples are
//! peeled convexly across `80..100 ms` for zero-cliff window eviction, and
//! release velocity is evaluated by O(N) Gaussian recency-weighted linear least
//! squares (LSQ1) with strict monotonicity and exact algebraic invariance.

mod causal;
mod lsq;

use causal::{
    B_CUT_US, Bucket, MAX_BUCKETS, cluster_samples, eval_causal_work, fit_causal_period,
    frame_beat,
};
use lsq::{
    EVICT_US, MIN_US, Mark, RAW_CAP, RECENT_US, WINDOW_US, clamp_velocity, eval_raw_samples,
    held_lift, smooth_drop, speed_between, win_w,
};

#[derive(Debug, Clone, Copy, PartialEq, Default)]
struct RawSample {
    pos: f32,
    rel_us: u32,
}

impl RawSample {
    const ZERO: Self = Self { pos: 0.0, rel_us: 0 };
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct DragVelocity {
    base_us: u64,
    samples: [RawSample; RAW_CAP],
    head: usize,
    len: usize,
    first_idx: u64,
    origin_in_window: bool,
    origin_pos: f32,
    prev_evicted_us: u64,
    prev_evicted_pos: f32,
    last_us: u64,
    pub(super) latest: f32,
    pub(super) speed: f32,
}

impl Default for DragVelocity {
    fn default() -> Self {
        Self::new(0.0, 0)
    }
}

impl DragVelocity {
    pub(super) const fn new(position: f32, us: u64) -> Self {
        let mut samples = [RawSample::ZERO; RAW_CAP];
        samples[0] = RawSample { pos: position, rel_us: 0 };
        Self {
            base_us: us,
            samples,
            head: 0,
            len: 1,
            first_idx: 0,
            origin_in_window: true,
            origin_pos: position,
            prev_evicted_us: us,
            prev_evicted_pos: position,
            last_us: us,
            latest: position,
            speed: 0.0,
        }
    }

    fn sample_at(&self, i: usize) -> RawSample {
        self.samples[(self.head + i) % RAW_CAP]
    }

    fn sample_us(&self, i: usize) -> u64 {
        self.base_us.saturating_add(u64::from(self.sample_at(i).rel_us))
    }

    fn flatten(&self, out: &mut [Mark; RAW_CAP]) -> usize {
        for (i, slot) in out[..self.len].iter_mut().enumerate() {
            let s = self.sample_at(i);
            *slot = Mark { pos: s.pos, us: self.base_us.saturating_add(u64::from(s.rel_us)) };
        }
        self.len
    }

    fn eval_motion_slice(
        motion: &[Mark],
        start_idx: u64,
        prev: Mark,
        raw_fn: &mut impl FnMut() -> f64,
    ) -> f64 {
        let mut buckets = [Bucket::ZERO; MAX_BUCKETS];
        let cl = cluster_samples(motion, start_idx, &mut buckets);
        let m = cl.len;
        if m == 0 { return raw_fn(); }
        if m == 1 {
            let b0 = buckets[0];
            let w_burst = smooth_drop(b0.last_us.saturating_sub(b0.first_us) as f64, 500.0, B_CUT_US as f64);
            if w_burst <= 0.0 { return raw_fn(); }
            let v_single = speed_between(prev.pos, prev.us, b0.first_pos, b0.first_us);
            return if w_burst >= 1.0 { v_single } else { (1.0 - w_burst) * raw_fn() + w_burst * v_single };
        }

        let work = &buckets[..m];
        if !cl.has_burst {
            let Some(beat) = frame_beat(work, prev) else { return raw_fn(); };
            let Some((period, lp_conf)) = fit_causal_period(work, prev.us, false, false, Some(beat)) else {
                return raw_fn();
            };
            let conf = lp_conf.min(beat.confidence);
            let v_c = eval_causal_work(work, period);
            return if conf >= 1.0 { v_c } else { (1.0 - conf) * raw_fn() + conf * v_c };
        }

        let cluster_conf = cl.confidence();
        if cluster_conf <= 0.0 { return raw_fn(); }

        let n0 = work[0].count();
        let n_last = work[m - 1].count();
        let max_int = if m >= 3 { work[1..(m - 1)].iter().map(|b| b.count()).max().unwrap_or(0) } else { 0 };
        let drop0 = m >= 3 && n0 < max_int;
        let m_eff = m - usize::from(drop0);
        let start_k = usize::from(drop0);
        let max_active_prev_n = work[start_k..(m - 1)].iter().map(|b| b.count()).max().unwrap_or(0);
        let max_b_span = work[start_k..].iter().map(|b| b.last_us.saturating_sub(b.first_us)).max().unwrap_or(0);
        let same_ts_w = smooth_drop(max_b_span as f64, 0.0, 25.0);
        let pref_s0 = if m_eff >= 3 && n_last < max_active_prev_n { same_ts_w } else { 0.0 };

        let (v_end, c_end) = fit_causal_period(work, prev.us, false, true, None)
            .map_or((0.0, 0.0), |(p, c)| (eval_causal_work(work, p), c * cluster_conf));

        if c_end >= 1.0 && pref_s0 <= 0.0 { return v_end; }

        let (v_s0, c_s0) = if same_ts_w > 0.0 && m >= 3 {
            fit_causal_period(work, prev.us, true, true, None)
                .map_or((0.0, 0.0), |(p, c)| (eval_causal_work(work, p), c * same_ts_w * cluster_conf))
        } else { (0.0, 0.0) };

        let rem = (1.0 - c_end) * (1.0 - c_s0);
        let vr = if rem > 0.0 { raw_fn() } else { 0.0 };
        let w_end = c_end * (1.0 - c_s0 * pref_s0);
        let w_s0 = c_s0 * (1.0 - c_end * (1.0 - pref_s0));
        w_end * v_end + w_s0 * v_s0 + rem * vr
    }

    fn estimate_speed(&self) -> f64 {
        let mut flat = [Mark::default(); RAW_CAP];
        let n = self.flatten(&mut flat);
        if n < 2 {
            return if n == 1 && !self.origin_in_window {
                speed_between(self.prev_evicted_pos, self.prev_evicted_us, flat[0].pos, flat[0].us)
            } else { 0.0 };
        }
        let all = &flat[..n];
        let (motion, m_idx0, prev0) = if self.origin_in_window {
            (&all[1..], self.first_idx.saturating_add(1), all[0])
        } else {
            (all, self.first_idx, Mark { pos: self.prev_evicted_pos, us: self.prev_evicted_us })
        };
        if motion.is_empty() { return 0.0; }

        let mut raw_cache: Option<f64> = None;
        let origin_in_win = self.origin_in_window;
        let mut raw_fn = || -> f64 { *raw_cache.get_or_insert_with(|| eval_raw_samples(all, origin_in_win)) };

        // Single-cluster fast path (tight 1-frame burst or continuous high-Hz stream).
        let has_split = motion.windows(2).any(|w| w[1].us.saturating_sub(w[0].us) >= B_CUT_US);
        if !has_split {
            return Self::eval_motion_slice(motion, m_idx0, prev0, &mut raw_fn);
        }

        // Exact C1 telescoping peeling over aging leading motion samples (`win_w < 1.0`).
        let k = motion.len();
        let t_last = motion[k - 1].us;
        let mut peel_end = 0usize;
        while peel_end + 2 <= k && win_w(t_last.saturating_sub(motion[peel_end].us) as f64) < 1.0 {
            peel_end += 1;
        }
        let v_ef = if peel_end == 0 {
            Self::eval_motion_slice(motion, m_idx0, prev0, &mut raw_fn)
        } else {
            let (mut acc, mut prev_w) = (0.0f64, 0.0f64);
            for j in 0..peel_end {
                let wj = win_w(t_last.saturating_sub(motion[j].us) as f64);
                let dw = wj - prev_w;
                if dw > 0.0 {
                    let prev = if j == 0 { prev0 } else { motion[j - 1] };
                    acc += dw * Self::eval_motion_slice(&motion[j..], m_idx0.saturating_add(j as u64), prev, &mut raw_fn);
                    prev_w = wj;
                }
            }
            let rem_w = 1.0 - prev_w;
            if rem_w > 0.0 {
                acc += rem_w * Self::eval_motion_slice(
                    &motion[peel_end..],
                    m_idx0.saturating_add(peel_end as u64),
                    motion[peel_end - 1],
                    &mut raw_fn,
                );
            }
            acc
        };

        // Start-stamped origin burst (`origin_w > 0`) when motion itself contains a burst.
        if self.origin_in_window {
            let origin_w = smooth_drop(all[1].us.saturating_sub(all[0].us) as f64, 0.0, 25.0)
                * win_w(t_last.saturating_sub(all[0].us) as f64);
            if origin_w > 0.0 {
                let mut m_buf = [Bucket::ZERO; MAX_BUCKETS];
                if cluster_samples(motion, m_idx0, &mut m_buf).has_burst {
                    let mut s_buf = [Bucket::ZERO; MAX_BUCKETS];
                    let cl1 = cluster_samples(all, self.first_idx, &mut s_buf);
                    if cl1.len >= 2 {
                        let work1 = &s_buf[..cl1.len];
                        let max_bs1 = work1.iter().map(|b| b.last_us.saturating_sub(b.first_us)).max().unwrap_or(0);
                        let sw1 = smooth_drop(max_bs1 as f64, 0.0, 25.0) * cl1.confidence();
                        if sw1 > 0.0 {
                            let mut s1 = fit_causal_period(work1, all[0].us, true, true, None)
                                .map(|(p, c)| (eval_causal_work(work1, p), c * sw1));
                            if s1.is_none() && work1.len() >= 4 {
                                let w_sub = &work1[1..];
                                let max_sub = w_sub[..(w_sub.len() - 1)].iter().map(|b| b.count()).max().unwrap_or(0);
                                if work1[0].count() < max_sub {
                                    s1 = fit_causal_period(w_sub, work1[0].first_us, true, true, None)
                                        .map(|(p, c)| (eval_causal_work(w_sub, p), c * sw1));
                                }
                            }
                            if let Some((v_s1, c_s1)) = s1 {
                                let v_sf = if c_s1 >= 1.0 { v_s1 } else { c_s1 * v_s1 + (1.0 - c_s1) * v_ef };
                                return (1.0 - origin_w) * v_ef + origin_w * v_sf;
                            }
                        }
                    }
                }
            }
        }
        v_ef
    }

    fn record(&mut self, next: Mark) {
        while self.len > 0 && (next.us.saturating_sub(self.sample_us(0)) > EVICT_US || self.len == RAW_CAP) {
            let ev = self.sample_at(0);
            self.prev_evicted_us = self.base_us.saturating_add(u64::from(ev.rel_us));
            self.prev_evicted_pos = ev.pos;
            self.head = (self.head + 1) % RAW_CAP;
            self.len -= 1;
            self.first_idx = self.first_idx.saturating_add(1);
            self.origin_in_window = false;
        }
        if next.us.saturating_sub(self.base_us) > u64::from(u32::MAX) {
            if self.len > 0 {
                let shift = self.sample_at(0).rel_us;
                for i in 0..self.len {
                    let slot = (self.head + i) % RAW_CAP;
                    self.samples[slot].rel_us = self.samples[slot].rel_us.saturating_sub(shift);
                }
                self.base_us = self.base_us.saturating_add(u64::from(shift));
            } else {
                self.base_us = next.us;
            }
        }
        let slot = (self.head + self.len) % RAW_CAP;
        self.samples[slot] = RawSample {
            pos: next.pos,
            rel_us: next.us.saturating_sub(self.base_us) as u32,
        };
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
        let dir = f64::from(self.latest) - f64::from(self.origin_pos);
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
        let raw = if self.origin_in_window && self.len <= 1 {
            let origin = Mark { pos: self.origin_pos, us: self.base_us };
            let span = end.us.saturating_sub(origin.us);
            speed_between(origin.pos, origin.us, end.pos, end.us)
                * (1.0 - smooth_drop(span as f64, 0.0, 500.0))
        } else {
            let v0 = if flipped { -f64::from(self.speed) } else { f64::from(self.speed) };
            let dx = f64::from(end.pos) - f64::from(tail.pos);
            let dt_lift = end.us.saturating_sub(tail.us);
            let v_multi = held_lift(dx, dt_lift, v0, RECENT_US);

            if self.origin_in_window {
                let mut flat = [Mark::default(); RAW_CAP];
                let n = self.flatten(&mut flat);
                let origin = flat[0];
                let motion = &flat[1..n];
                let mut bs = [Bucket::ZERO; MAX_BUCKETS];
                let cl = cluster_samples(motion, self.first_idx.saturating_add(1), &mut bs);
                if cl.len == 1 {
                    let b0 = bs[0];
                    let w_s = smooth_drop(b0.last_us.saturating_sub(b0.first_us) as f64, 500.0, B_CUT_US as f64);
                    if w_s > 0.0 {
                        let first_dt = tail.us.saturating_sub(origin.us).min(RECENT_US);
                        let hold_cap = if motion.len() == 1 { first_dt } else { RECENT_US };
                        let hold = ((hold_cap as f64) - (dt_lift as f64)).max(0.0);
                        let base_dx = f64::from(tail.pos) - f64::from(origin.pos);
                        let end_span = end.us.saturating_sub(origin.us);
                        let span_end = end_span.max(MIN_US) as f64;
                        let extra_t = if base_dx * dx > 0.0 && base_dx.abs() > 0.0 {
                            hold * (dx.abs() / base_dx.abs()).min(1.0)
                        } else { 0.0 };
                        let v_total = (base_dx + dx) * 1_000_000.0 / (span_end + extra_t)
                            * (1.0 - smooth_drop(end_span as f64, 0.0, 500.0));
                        let v_prior = speed_between(origin.pos, origin.us, tail.pos, tail.us);
                        let v_lift = held_lift(dx, dt_lift, v_prior, hold_cap);
                        let v_single = if v_lift.abs() > v_total.abs() { v_lift } else { v_total };
                        (1.0 - w_s) * v_multi + w_s * v_single
                    } else { v_multi }
                } else if cl.len == 2 {
                    let ow = smooth_drop(bs[0].last_us.saturating_sub(origin.us) as f64, 0.0, 20.0);
                    let w_s = ow * smooth_drop(bs[1].last_us.saturating_sub(bs[1].first_us) as f64, 500.0, B_CUT_US as f64);
                    if w_s > 0.0 {
                        let (ot_pos, ot_us) = (bs[0].last_pos, bs[0].last_us);
                        let v_tail = speed_between(ot_pos, ot_us, tail.pos, tail.us);
                        let tick = tail.us.saturating_sub(ot_us);
                        let span_end = end.us.saturating_sub(ot_us).max(tick.saturating_mul(2));
                        let v_end = speed_between(ot_pos, 0, end.pos, span_end);
                        let v_start = if v_end.abs() > v_tail.abs() { v_end } else { v_tail };
                        (1.0 - w_s) * v_multi + w_s * v_start
                    } else { v_multi }
                } else { v_multi }
            } else { v_multi }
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
            (&[(0.25, 10_000), (0.5, 20_000), (0.75, 60_000), (3.25, 63_000)], (3.25, 64_000)),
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
    fn saturating_sample_counter_and_u32_timestamp_rebase_never_overflow() {
        for start_count in [u64::from(u32::MAX) - 1, u64::MAX - 1] {
            let mut v = DragVelocity::new(0.0, 0);
            v.first_idx = start_count;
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

        // Cross u32::MAX microseconds (~71.5 minutes) continuously without losing accuracy.
        let base_t = u64::from(u32::MAX) - 50_000;
        let mut v = DragVelocity::new(0.0, 0);
        v.base_us = 0;
        v.last_us = base_t;
        v.samples[0] = RawSample { pos: 0.0, rel_us: base_t as u32 };
        let mut t = base_t;
        let mut p = 0.0f32;
        for _ in 0..12 {
            t += 16_667;
            p += 10.0;
            v.sample(p, t, false);
            assert!(v.speed.is_finite() && v.speed >= 0.0);
        }
        assert!((v.speed - 600.0).abs() <= 5.0, "post-rebase speed={}", v.speed);
    }
}
