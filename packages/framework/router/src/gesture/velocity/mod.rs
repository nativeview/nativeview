//! Directional velocity in logical pixels per second.
//!
//! Raw pointer samples are retained losslessly in a zero-allocation stack ring
//! buffer across the tracking window. At evaluation time, bursts separated by
//! `< B_CUT_US` are clustered once with C1 confidence tapering, isolated
//! display-frame quantization beats are detected scale-invariantly, aging leading
//! samples are peeled convexly in-place across `100..116 ms` for zero-cliff
//! window eviction, and release velocity is evaluated by O(N) Gaussian
//! recency-weighted linear least squares (LSQ1) with strict monotonicity and
//! exact algebraic invariance.

mod causal;
mod lsq;

use causal::{
    B_CUT_US, B_HI_US, Bucket, ClusterResult, FAST_BUCKETS, MAX_BUCKETS, cluster_samples,
    eval_causal_work, fit_causal_period, frame_beat,
};
use lsq::{
    EVICT_US, MIN_US, Mark, RAW_CAP, RAW_MASK, RECENT_US, RawSample, RingSlice, WINDOW_US,
    cap_full, cap_w, clamp_velocity, eval_raw_samples, held_lift, smooth_drop, speed_between,
    win_w,
};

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

    #[inline(always)]
    fn sample_at(&self, i: usize) -> RawSample {
        self.samples[(self.head + i) & RAW_MASK]
    }

    #[inline(always)]
    fn sample_us(&self, i: usize) -> u64 {
        self.base_us.saturating_add(u64::from(self.sample_at(i).rel_us))
    }

    #[inline(always)]
    fn ring_slice(&self) -> RingSlice<'_> {
        RingSlice::new(&self.samples, self.head, self.len, self.base_us)
    }

    fn eval_clustered(
        work: &[Bucket],
        cl: ClusterResult,
        prev: Mark,
        slice_motion: RingSlice<'_>,
        raw_fn: &mut impl FnMut() -> f64,
    ) -> f64 {
        let m = work.len();
        if m == 0 { return raw_fn(); }
        if m == 1 {
            let b0 = work[0];
            let w_burst = smooth_drop(b0.last_us.saturating_sub(b0.first_us) as f64, 500.0, B_CUT_US as f64);
            if w_burst <= 0.0 { return raw_fn(); }
            let t0_span = b0.first_us.saturating_sub(prev.us);
            let last_span = b0.last_us.saturating_sub(prev.us);
            let v_single = if t0_span == 0 || last_span == 0 {
                0.0
            } else {
                let count = b0.count() as usize;
                let div = if count >= 3 {
                    let (mut sum_d, mut sum_d2, mut p_prev) = (0.0f64, 0.0f64, f64::from(prev.pos));
                    for i in 0..count.min(slice_motion.len()) {
                        let p = f64::from(slice_motion.pos(i));
                        let d = (p - p_prev).abs();
                        sum_d += d;
                        sum_d2 += d * d;
                        p_prev = p;
                    }
                    let n_eff = if sum_d2 > 0.0 { (sum_d * sum_d) / sum_d2 } else { 1.0 };
                    1.0 + (n_eff - 1.0) * (1.0 - smooth_drop(n_eff, 2.0, 2.8))
                } else { 1.0 };
                let d_sub = (f64::from(b0.last_pos) - f64::from(b0.first_pos)).abs();
                let base_abs = (f64::from(b0.last_pos) - f64::from(prev.pos)).abs();
                let sub_w = if base_abs > 0.0 { 1.0 - smooth_drop(d_sub, 0.0, 0.05 * base_abs) } else { 0.0 };
                let eff_span = (t0_span as f64) + sub_w * (b0.last_us.saturating_sub(b0.first_us) as f64);
                let taper = 1.0 - smooth_drop(t0_span as f64, 0.0, 500.0);
                ((f64::from(b0.last_pos) - f64::from(prev.pos)) * 1_000_000.0
                    / eff_span.max(MIN_US as f64)
                    / div)
                    * taper
            };
            return if w_burst >= 1.0 { v_single } else { (1.0 - w_burst) * raw_fn() + w_burst * v_single };
        }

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
        let mut max_int = 0u64;
        if m >= 3 {
            for b in &work[1..(m - 1)] {
                let c = b.count();
                if c > max_int { max_int = c; }
            }
        }
        let drop0 = m >= 3 && n0 < max_int && max_int >= 3;
        let m_eff = m - usize::from(drop0);
        let start_k = usize::from(drop0);
        let mut max_active_prev_n = 0u64;
        for b in &work[start_k..(m - 1)] {
            let c = b.count();
            if c > max_active_prev_n { max_active_prev_n = c; }
        }
        let mut max_b_span = 0u64;
        for b in &work[start_k..] {
            let s = b.last_us.saturating_sub(b.first_us);
            if s > max_b_span { max_b_span = s; }
        }
        let same_ts_w = smooth_drop(max_b_span as f64, 0.0, 25.0);
        let pref_s0 = if m_eff >= 3 && n_last < max_active_prev_n { same_ts_w } else { 0.0 };

        if pref_s0 >= 1.0 && same_ts_w > 0.0 && m >= 3 {
            let (v_s0, c_s0) = fit_causal_period(work, prev.us, true, true, None)
                .map_or((0.0, 0.0), |(p, c)| (eval_causal_work(work, p), c * same_ts_w * cluster_conf));
            if c_s0 >= 1.0 { return v_s0; }
            let (v_end, c_end) = fit_causal_period(work, prev.us, false, true, None)
                .map_or((0.0, 0.0), |(p, c)| (eval_causal_work(work, p), c * cluster_conf));
            let rem = (1.0 - c_end) * (1.0 - c_s0);
            let vr = if rem > 0.0 { raw_fn() } else { 0.0 };
            return c_end * (1.0 - c_s0) * v_end + c_s0 * v_s0 + rem * vr;
        }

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
        let all = self.ring_slice();
        let n = all.len();
        if n < 2 {
            return if n == 1 && !self.origin_in_window {
                speed_between(self.prev_evicted_pos, self.prev_evicted_us, all.pos(0), all.us(0))
            } else { 0.0 };
        }
        let (motion, m_idx0, prev0, m_off) = if self.origin_in_window {
            (all.slice_from(1), self.first_idx.saturating_add(1), all.mark(0), 1usize)
        } else {
            (all, self.first_idx, Mark { pos: self.prev_evicted_pos, us: self.prev_evicted_us }, 0usize)
        };
        let k = motion.len();
        if k == 0 { return 0.0; }

        let mut raw_cache: Option<f64> = None;
        let origin_in_win = self.origin_in_window;
        let mut raw_fn = || -> f64 { *raw_cache.get_or_insert_with(|| eval_raw_samples(all, origin_in_win)) };

        // Cluster motion samples ONCE into a compact 16-bucket fast buffer (falls back to
        // MAX_BUCKETS only when > 16 clusters exist in the window).
        let mut fast_b = [Bucket::ZERO; FAST_BUCKETS];
        let cl_fast = cluster_samples(motion, m_idx0, &mut fast_b);
        if cl_fast.len > 0 {
            return self.eval_clustered_motion(all, motion, m_idx0, prev0, m_off, &mut fast_b, cl_fast, &mut raw_fn);
        }
        let mut full_b = [Bucket::ZERO; MAX_BUCKETS];
        let cl_full = cluster_samples(motion, m_idx0, &mut full_b);
        if cl_full.len == 0 { return raw_fn(); }
        self.eval_clustered_motion(all, motion, m_idx0, prev0, m_off, &mut full_b, cl_full, &mut raw_fn)
    }

    #[allow(clippy::too_many_arguments)]
    fn eval_clustered_motion(
        &self,
        all: RingSlice<'_>,
        motion: RingSlice<'_>,
        m_idx0: u64,
        prev0: Mark,
        m_off: usize,
        buckets: &mut [Bucket],
        cl: ClusterResult,
        raw_fn: &mut impl FnMut() -> f64,
    ) -> f64 {
        let m = cl.len;
        let motion_has_burst = cl.has_burst;
        if !motion_has_burst && m >= 2 {
            // Bit-exact non-burst uniform-gap fast path: if every inter-bucket gap lies within
            // 1.15x of the minimum gap, no suffix can contain a 2x skip or <0.85 early last,
            // so frame_beat() is guaranteed None across every peeling step.
            let (mut g_min, mut g_max) = (u64::MAX, 0u64);
            for i in 1..m {
                let g = buckets[i].first_us.saturating_sub(buckets[i - 1].first_us);
                if g < g_min { g_min = g; }
                if g > g_max { g_max = g; }
            }
            if m < 4 || g_max <= (g_min.saturating_mul(115)) / 100 {
                return raw_fn();
            }
        }
        let k = motion.len();
        let n = all.len();

        // Exact C1 telescoping peeling over aging/capacity-tapered leading motion samples
        // by advancing `buckets[b_idx]` in-place without re-clustering the suffix.
        let t_last = motion.us(k - 1);
        let cf = cap_full(n);
        let sample_eff_w = |j: usize| -> f64 {
            win_w(t_last.saturating_sub(motion.us(j)) as f64) * cap_w(j + m_off, cf)
        };
        let mut peel_end = 0usize;
        while peel_end + 2 <= k && sample_eff_w(peel_end) < 1.0 {
            peel_end += 1;
        }
        let v_ef = if peel_end == 0 {
            Self::eval_clustered(&buckets[..m], cl, prev0, motion, raw_fn)
        } else {
            let mut b_idx = 0usize;
            let advance_head = |j: usize, b_idx: &mut usize, buckets: &mut [Bucket]| {
                let target_idx = m_idx0.saturating_add(j as u64);
                while *b_idx < m && target_idx > buckets[*b_idx].last_idx {
                    *b_idx += 1;
                }
                if *b_idx < m && target_idx > buckets[*b_idx].first_idx {
                    let b = &mut buckets[*b_idx];
                    b.first_pos = motion.pos(j);
                    b.first_us = motion.us(j);
                    b.first_idx = target_idx;
                    if b.max_intra > 0 {
                        let last_local = b.last_idx.saturating_sub(m_idx0) as usize;
                        let mut mi = 0u32;
                        let mut p_us = b.first_us;
                        for s in (j + 1)..=last_local {
                            let u = motion.us(s);
                            let dt = u.saturating_sub(p_us) as u32;
                            if dt > mi { mi = dt; }
                            p_us = u;
                        }
                        b.max_intra = mi;
                    }
                }
            };

            let (mut acc, mut prev_w) = (0.0f64, 0.0f64);
            for j in 0..peel_end {
                let wj = sample_eff_w(j);
                let dw = wj - prev_w;
                if dw > 0.0 {
                    if j > 0 { advance_head(j, &mut b_idx, buckets); }
                    let slice = &buckets[b_idx..m];
                    let cl_j = if j == 0 { cl } else { ClusterResult::from_buckets(slice) };
                    let prev = if j == 0 { prev0 } else { motion.mark(j - 1) };
                    acc += dw * Self::eval_clustered(slice, cl_j, prev, motion.slice_from(j), raw_fn);
                    prev_w = wj;
                }
            }
            let rem_w = 1.0 - prev_w;
            if rem_w > 0.0 {
                advance_head(peel_end, &mut b_idx, buckets);
                let slice = &buckets[b_idx..m];
                let cl_end = ClusterResult::from_buckets(slice);
                acc += rem_w * Self::eval_clustered(slice, cl_end, motion.mark(peel_end - 1), motion.slice_from(peel_end), raw_fn);
            }
            acc
        };

        // Start-stamped origin burst (`origin_w > 0`) when motion itself contains a burst.
        if self.origin_in_window && motion_has_burst && m >= 2 {
            let origin_w = smooth_drop(all.us(1).saturating_sub(all.us(0)) as f64, 0.0, 25.0)
                * win_w(t_last.saturating_sub(all.us(0)) as f64)
                * cap_w(0, cf);
            if origin_w > 0.0 {
                let cl1 = cluster_samples(all, self.first_idx, buckets);
                if cl1.len >= 2 {
                    let work1 = &buckets[..cl1.len];
                    let mut max_bs1 = 0u64;
                    for b in work1 {
                        let s = b.last_us.saturating_sub(b.first_us);
                        if s > max_bs1 { max_bs1 = s; }
                    }
                    let sw1 = smooth_drop(max_bs1 as f64, 0.0, 25.0) * cl1.confidence();
                    if sw1 > 0.0 {
                        let (v_full, c_full) = fit_causal_period(work1, all.us(0), true, true, None)
                            .map_or((0.0, 0.0), |(p, c)| (eval_causal_work(work1, p), c * sw1));
                        let (v_sub, c_sub) = if c_full < 1.0 && work1.len() >= 4 {
                            let w_sub = &work1[1..];
                            let mut max_sub = 0u64;
                            for b in &w_sub[..(w_sub.len() - 1)] {
                                let c = b.count();
                                if c > max_sub { max_sub = c; }
                            }
                            if work1[0].count() < max_sub {
                                fit_causal_period(w_sub, work1[0].first_us, true, true, None)
                                    .map_or((0.0, 0.0), |(p, c)| (eval_causal_work(w_sub, p), c * sw1))
                            } else { (0.0, 0.0) }
                        } else { (0.0, 0.0) };
                        if c_full > 0.0 || c_sub > 0.0 {
                            let v_rem = c_sub * v_sub + (1.0 - c_sub) * v_ef;
                            let v_sf = c_full * v_full + (1.0 - c_full) * v_rem;
                            return (1.0 - origin_w) * v_ef + origin_w * v_sf;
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
            self.head = (self.head + 1) & RAW_MASK;
            self.len -= 1;
            self.first_idx = self.first_idx.saturating_add(1);
            self.origin_in_window = false;
        }
        if next.us.saturating_sub(self.base_us) > u64::from(u32::MAX) {
            if self.len > 0 {
                let shift = self.sample_at(0).rel_us;
                for i in 0..self.len {
                    let slot = (self.head + i) & RAW_MASK;
                    self.samples[slot].rel_us = self.samples[slot].rel_us.saturating_sub(shift);
                }
                self.base_us = self.base_us.saturating_add(u64::from(shift));
            } else {
                self.base_us = next.us;
            }
        }
        let slot = (self.head + self.len) & RAW_MASK;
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
        let origin_us = self.sample_us(0);
        let raw = if self.origin_in_window && self.len <= 1 {
            speed_between(self.origin_pos, origin_us, end.pos, end.us)
        } else {
            let v0 = if flipped { -f64::from(self.speed) } else { f64::from(self.speed) };
            let dx = f64::from(end.pos) - f64::from(tail.pos);
            let dt_lift = end.us.saturating_sub(tail.us);
            let v_multi = held_lift(dx, dt_lift, v0, RECENT_US as f64);

            let v = if self.origin_in_window {
                let all = self.ring_slice();
                let origin = all.mark(0);
                let motion = all.slice_from(1);
                let mut bs = [Bucket::ZERO; 3];
                let cl = cluster_samples(motion, self.first_idx.saturating_add(1), &mut bs);
                if cl.len == 1 {
                    let b0 = bs[0];
                    let w_s = smooth_drop(b0.last_us.saturating_sub(b0.first_us) as f64, 500.0, B_CUT_US as f64);
                    if w_s > 0.0 {
                        let base_dx = f64::from(tail.pos) - f64::from(origin.pos);
                        let base_abs = base_dx.abs();
                        let b_span = b0.last_us.saturating_sub(b0.first_us);
                        let d0 = (f64::from(b0.first_pos) - f64::from(origin.pos)).abs();
                        let d_sub = (f64::from(b0.last_pos) - f64::from(b0.first_pos)).abs();
                        let t1 = b0.last_us.saturating_sub(origin.us) as f64;
                        let cont_w = if b_span > 150 && base_abs > 0.0 {
                            (1.0 - smooth_drop(b_span as f64, 150.0, 500.0))
                                * (1.0 - smooth_drop(t1, 6_500.0, 7_900.0))
                                * (1.0 - smooth_drop(d_sub, 0.0, 0.02 * base_abs))
                                * (1.0 - smooth_drop(d0, 0.0, 0.02 * base_abs))
                        } else { 0.0 };
                        let single_frame_w = 1.0 - cont_w;
                        let d0_w = if base_abs > 0.0 { 1.0 - smooth_drop(d0, 0.0, 0.05 * base_abs) } else { 0.0 };
                        let first_dt = (t1 - d0_w * (b_span as f64)).min(RECENT_US as f64);
                        let hold_cap = RECENT_US as f64 - single_frame_w * (RECENT_US as f64 - first_dt);
                        let hold = (hold_cap - (dt_lift as f64)).max(0.0);
                        let end_span = end.us.saturating_sub(origin.us);
                        let span_end = end_span.max(MIN_US) as f64;
                        let extra_t = if base_dx * dx > 0.0 && base_abs > 0.0 {
                            hold * (dx.abs() / base_abs).min(1.0)
                        } else { 0.0 };
                        let v_total = (base_dx + dx) * 1_000_000.0 / (span_end + extra_t);
                        let v_prior = speed_between(origin.pos, origin.us, tail.pos, tail.us);
                        let v_lift = held_lift(dx, dt_lift, v_prior, hold_cap);
                        let v_raw = if v_lift.abs() > v_total.abs() { v_lift } else { v_total };
                        let d_total = f64::from(end.pos) - f64::from(origin.pos);
                        let base_frac = if d_total != 0.0 && base_dx * d_total > 0.0 {
                            (base_dx / d_total).min(1.0)
                        } else { 0.0 };
                        let base_w = 1.0 - smooth_drop(base_frac, 0.0, 0.15);
                        let v_zero = d_total * 1_000_000.0 / span_end;
                        let v_single = (1.0 - base_w) * v_zero + base_w * v_raw;
                        (1.0 - w_s) * v_multi + w_s * v_single
                    } else { v_multi }
                } else if cl.len == 2 {
                    let inter_w = 1.0 - smooth_drop(
                        bs[1].first_us.saturating_sub(bs[0].last_us) as f64,
                        B_CUT_US as f64,
                        B_HI_US,
                    );
                    let ow = smooth_drop(bs[0].last_us.saturating_sub(origin.us) as f64, 0.0, 20.0);
                    let w_s = inter_w * ow
                        * smooth_drop(bs[1].last_us.saturating_sub(bs[1].first_us) as f64, 500.0, B_CUT_US as f64);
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
            } else { v_multi };
            if self.origin_in_window {
                v * (1.0 - smooth_drop(end.us.saturating_sub(origin_us) as f64, 0.0, 500.0))
            } else { v }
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

    #[test]
    fn zero_move_lift_applies_single_sub_half_ms_taper() {
        for flipped in [false, true] {
            let mut v = DragVelocity::new(0.0, 0);
            v.lift(8.0, 250, flipped);
            let expected = if flipped { -500.0 } else { 500.0 };
            assert!(
                (v.speed - expected).abs() <= 0.5,
                "0-move lift at 250us (flipped={flipped}): got {}, expected {expected}",
                v.speed
            );
        }
    }
}
