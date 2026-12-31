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
    Bucket, CAPACITY, FRAME_BEAT_MAX_US, FrameBeat, MAX_PTS, MAX_WORK, MIN_US, Mark, Pt,
    RECENT_US, WINDOW_US, clamp_velocity, fit_causal_period, held_lift, smooth_drop, solve_lsq1,
    speed_between,
};

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(super) struct DragVelocity {
    origin: Mark,
    origin_tail: Mark,
    origin_n: u64,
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
            origin, origin_tail: origin, origin_n: 1,
            origin_in_window: true, prev_evicted_us: us, prev_evicted_pos: position,
            prev_was_evicted: false, buckets: [Bucket::ZERO; CAPACITY], head: 0, len: 0,
            total_samples: 0, last_us: us, latest: position, speed: 0.0,
        }
    }

    /// C1 weight (`1.0` at `dt = 0`, `0.0` at `dt >= 20 us`) indicating that
    /// `origin` accumulated a simultaneous start-stamped tick while still in-window,
    /// smoothly tapered to `0.0` before window eviction (`85..100 ms`).
    fn origin_same_ts_weight(&self) -> f64 {
        if self.origin_in_window && self.origin_n >= 2 {
            let dt = self.origin_tail.us.saturating_sub(self.origin.us) as f64;
            let age = if self.len > 0 {
                self.bucket(self.len - 1).last_us.saturating_sub(self.origin.us) as f64
            } else { 0.0 };
            smooth_drop(dt, 0.0, 20.0) * smooth_drop(age, 85_000.0, WINDOW_US as f64)
        } else {
            0.0
        }
    }

    fn bucket(&self, i: usize) -> Bucket { self.buckets[(self.head + i) % CAPACITY] }

    fn newest_first_us(&self) -> u64 {
        if self.len == 0 { self.origin.us } else { self.bucket(self.len - 1).first_us }
    }

    /// Detects an isolated 1x/2x display-frame quantization beat (Windows
    /// 15.625 ms / integer-ms ticks + 60 Hz, sub-display-rate sensors, or an
    /// early final lift flush) using immediate-neighbor degree-0 displacement
    /// consistency and C1 leading-gap weighting.
    fn frame_beat(&self) -> Option<FrameBeat> {
        let m = self.len;
        if m < 4 { return None; }
        let n_gaps = m - 1;
        let (mut gaps, mut dps) = ([0u64; CAPACITY], [0.0f64; CAPACITY]);
        let (mut min_g, mut max_gap) = (u64::MAX, 0u64);
        for k in 0..n_gaps {
            let (prev, curr) = (self.bucket(k), self.bucket(k + 1));
            let g = curr.first_us.saturating_sub(prev.first_us);
            gaps[k] = g;
            dps[k] = (f64::from(curr.last_pos) - f64::from(prev.last_pos)).abs();
            max_gap = max_gap.max(g);
            if k + 1 < n_gaps { min_g = min_g.min(g); }
        }
        if min_g == 0 || min_g == u64::MAX || max_gap > FRAME_BEAT_MAX_US { return None; }

        // Smooth C1-weighted mean of 1x gaps normalizes integer-ms ticks (15/16 ms) without cliffs.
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

        let (mut one_x, mut skips) = ([false; CAPACITY], [0usize; CAPACITY]);
        let (mut n_one_x, mut skip_count, mut prev_skip, mut conf) = (0usize, 0usize, false, 1.0f64);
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

        // Smooth C1 leading-gap weights (`prev_evicted_us -> b0.first_us`) bounded by FRAME_BEAT_MAX_US.
        let full_gaps = n_gaps - usize::from(early_last);
        let first_skip = if skip_count > 0 { skips[0] } else { 0 };
        let last_skip = if skip_count > 0 { skips[skip_count - 1] } else { 0 };
        let (mut lead_1x_w, mut lead_2x_w) = (0.0f64, 0.0f64);
        if self.prev_was_evicted || self.origin_n == 1 {
            let b0 = self.bucket(0);
            let lg = b0.first_us.saturating_sub(self.prev_evicted_us);
            let ldp = (f64::from(b0.last_pos) - f64::from(self.prev_evicted_pos)).abs();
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
        }

        Some(FrameBeat {
            frame_us: f, skip_count, first_skip, last_skip, full_gaps, lead_1x_w, lead_2x_w,
            confidence: conf,
        })
    }

    fn fill_buckets(&self, start_stamped: bool, include_origin: bool, out: &mut [Bucket; MAX_WORK]) -> usize {
        let mut n = 0;
        if include_origin && self.origin_in_window && self.origin_n >= 2 {
            out[n] = if start_stamped {
                Bucket {
                    first_pos: self.origin.pos, last_pos: self.origin_tail.pos,
                    first_us: self.origin.us, last_us: self.origin_tail.us,
                    first_idx: 0, last_idx: self.origin_n.saturating_sub(1),
                }
            } else {
                Bucket::single(self.origin_tail.pos, self.origin_tail.us, self.origin_n.saturating_sub(1))
            };
            n += 1;
        }
        for i in 0..self.len { out[n] = self.bucket(i); n += 1; }
        n
    }

    fn eval_causal_work(work: &[Bucket], period: f64) -> f64 {
        let (mut pts, mut n_pts) = ([Pt::default(); MAX_PTS], 0usize);
        let base_idx = work[0].first_idx;
        for b in work {
            let d0 = b.first_idx.saturating_sub(base_idx) as f64;
            pts[n_pts] = Pt { pos: b.first_pos, t: d0 * period, idx: d0, weight: 1.0, full: true };
            n_pts += 1;
            if b.last_idx > b.first_idx {
                let d1 = b.last_idx.saturating_sub(base_idx) as f64;
                pts[n_pts] = Pt { pos: b.last_pos, t: d1 * period, idx: d1, weight: 1.0, full: true };
                n_pts += 1;
            }
        }
        solve_lsq1(&pts[..n_pts], false)
    }

    fn eval_raw(&self) -> f64 {
        let (mut pts, mut n_pts) = ([Pt::default(); MAX_PTS], 0usize);
        let base_us = if self.origin_in_window { self.origin.us } else { self.bucket(0).first_us };
        let base_idx = if self.origin_in_window { 0 } else { self.bucket(0).first_idx };
        if self.origin_in_window {
            pts[n_pts] = Pt { pos: self.origin.pos, t: 0.0, idx: 0.0, weight: 1.0, full: true };
            n_pts += 1;
            if self.origin_n >= 2 {
                let o_span = self.origin_tail.us.saturating_sub(self.origin.us);
                if o_span > 500 {
                    let pw = 1.0 - smooth_drop(o_span as f64, 500.0, MIN_US as f64);
                    if pw > 0.0 {
                        pts[n_pts] = Pt {
                            pos: self.origin_tail.pos,
                            t: o_span as f64,
                            idx: self.origin_n.saturating_sub(1) as f64,
                            weight: pw,
                            full: false,
                        };
                        n_pts += 1;
                    }
                }
            }
        }
        for i in 0..self.len {
            let b = self.bucket(i);
            let b_span = b.last_us.saturating_sub(b.first_us);
            if b_span > 500 {
                let pw = 1.0 - smooth_drop(b_span as f64, 500.0, (MIN_US / 2) as f64);
                if pw > 0.0 {
                    pts[n_pts] = Pt {
                        pos: b.first_pos,
                        t: b.first_us.saturating_sub(base_us) as f64,
                        idx: b.first_idx.saturating_sub(base_idx) as f64,
                        weight: pw,
                        full: false,
                    };
                    n_pts += 1;
                }
            }
            pts[n_pts] = Pt {
                pos: b.last_pos,
                t: b.last_us.saturating_sub(base_us) as f64,
                idx: b.last_idx.saturating_sub(base_idx) as f64,
                weight: 1.0,
                full: true,
            };
            n_pts += 1;
        }
        solve_lsq1(&pts[..n_pts], self.origin_in_window)
    }

    fn estimate_speed(&self) -> f64 {
        let m = self.len;
        if m == 0 { return 0.0; }
        if m == 1 {
            let b = self.bucket(0);
            return speed_between(self.origin.pos, self.origin.us, b.first_pos, b.first_us);
        }

        let has_burst = (0..m).any(|i| { let b = self.bucket(i); b.last_idx > b.first_idx });
        let mut work = [Bucket::ZERO; MAX_WORK];
        if !has_burst {
            let Some(beat) = self.frame_beat() else { return self.eval_raw(); };
            let n_work = self.fill_buckets(false, true, &mut work);
            let Some((period, lp_conf)) = fit_causal_period(
                &work[..n_work], self.prev_evicted_us, false, false, Some(beat),
            ) else { return self.eval_raw(); };
            let v_causal = Self::eval_causal_work(&work[..n_work], period);
            let conf = lp_conf.min(beat.confidence);
            return if conf < 1.0 { (1.0 - conf) * self.eval_raw() + conf * v_causal } else { v_causal };
        }

        // Smooth C1 arbitration between end-stamped and start-stamped coarse-clock models:
        // start-stamped participates when window buckets are simultaneous (`same_ts_w > 0`)
        // or continuous sub-MIN_US multi-tick buckets (`cont_w > 0`), never on `intra=30..1000us`
        // frame bursts (`duty <= 0.30`).
        let max_b_span = (0..m)
            .map(|i| { let b = self.bucket(i); b.last_us.saturating_sub(b.first_us) })
            .max().unwrap_or(0);
        let same_ts_w = smooth_drop(max_b_span as f64, 0.0, 20.0);
        let max_duty = (0..(m - 1))
            .filter_map(|i| {
                let (b, next) = (self.bucket(i), self.bucket(i + 1));
                let df = next.first_us.saturating_sub(b.first_us) as f64;
                (df > 0.0).then(|| b.last_us.saturating_sub(b.first_us) as f64 / df)
            })
            .fold(0.0f64, f64::max);
        let start_w = same_ts_w.max(1.0 - smooth_drop(max_duty, 0.35, 0.50));
        let origin_w = self.origin_same_ts_weight();

        let last_b = self.bucket(m - 1);
        let age_w = smooth_drop(last_b.last_us.saturating_sub(self.origin.us) as f64, 85_000.0, WINDOW_US as f64);
        let ot_w = if self.origin_in_window && self.origin_n >= 2 {
            let o_span = self.origin_tail.us.saturating_sub(self.origin.us);
            if o_span > 500 {
                (1.0 - smooth_drop(o_span as f64, 500.0, MIN_US as f64)) * age_w
            } else { 0.0 }
        } else { 0.0 };
        let ot_end_w = if ot_w > 0.0 {
            let gap_b0 = self.bucket(0).first_us.saturating_sub(self.origin_tail.us);
            ot_w * (1.0 - smooth_drop(gap_b0 as f64, 500.0, MIN_US as f64))
        } else { 0.0 };
        let n_last = last_b.last_idx.saturating_sub(last_b.first_idx).saturating_add(1);
        let min_prev_n = (0..(m - 1))
            .map(|i| { let b = self.bucket(i); b.last_idx.saturating_sub(b.first_idx).saturating_add(1) })
            .min().unwrap_or(0);
        let pref_s0 = if m >= 5 && n_last < min_prev_n { same_ts_w } else { 0.0 };

        let eval_end = |buf: &mut [Bucket; MAX_WORK], with_ot: bool| -> (f64, f64) {
            let n = self.fill_buckets(false, with_ot, buf);
            fit_causal_period(&buf[..n], self.prev_evicted_us, false, true, None)
                .map_or((0.0, 0.0), |(p, c)| (Self::eval_causal_work(&buf[..n], p), c))
        };
        let (v_end, c_end) = if ot_end_w <= 0.0 {
            eval_end(&mut work, false)
        } else if ot_end_w >= 1.0 {
            eval_end(&mut work, true)
        } else {
            let (v0, c0) = eval_end(&mut work, false);
            let (v1, c1) = eval_end(&mut work, true);
            let c = (1.0 - ot_end_w) * c0 + ot_end_w * c1;
            let v = if c > 0.0 { ((1.0 - ot_end_w) * c0 * v0 + ot_end_w * c1 * v1) / c } else { 0.0 };
            (v, c)
        };

        let mut raw_cache: Option<f64> = None;
        let mut raw_val = || -> f64 { *raw_cache.get_or_insert_with(|| self.eval_raw()) };

        // End-preferred estimate (independent of `origin_w` so `t1 = 19 -> 20 us` never cliffs);
        // long pure `t+0` partial-end drags (`m >= 5`) smoothly prefer start-stamped `v_s0`.
        let v_ef = if c_end >= 1.0 && pref_s0 <= 0.0 {
            v_end
        } else {
            let (v_s0, c_s0) = if start_w > 0.0 {
                if m >= 3 {
                    let n = self.fill_buckets(true, false, &mut work);
                    fit_causal_period(&work[..n], self.prev_evicted_us, true, true, None)
                        .map_or((0.0, 0.0), |(p, c)| (Self::eval_causal_work(&work[..n], p), c * start_w))
                } else if ot_w > 0.0 {
                    let n = self.fill_buckets(false, true, &mut work);
                    fit_causal_period(&work[..n], self.prev_evicted_us, true, true, None)
                        .map_or((0.0, 0.0), |(p, c)| (Self::eval_causal_work(&work[..n], p), c * ot_w * start_w))
                } else { (0.0, 0.0) }
            } else { (0.0, 0.0) };
            let rem = (1.0 - c_end) * (1.0 - c_s0);
            let vr = if rem > 0.0 { raw_val() } else { 0.0 };
            let w_end = c_end * (1.0 - c_s0 * pref_s0);
            let w_s0 = c_s0 * (1.0 - c_end * (1.0 - pref_s0));
            w_end * v_end + w_s0 * v_s0 + rem * vr
        };

        if origin_w <= 0.0 { return v_ef; }

        let (v_s1, c_s1) = if start_w > 0.0 {
            let n_s1 = self.fill_buckets(true, true, &mut work);
            fit_causal_period(&work[..n_s1], self.prev_evicted_us, true, true, None)
                .map_or((0.0, 0.0), |(p, c)| (Self::eval_causal_work(&work[..n_s1], p), c * start_w))
        } else { (0.0, 0.0) };
        let v_sf = if c_s1 >= 1.0 { v_s1 } else { c_s1 * v_s1 + (1.0 - c_s1) * v_ef };
        (1.0 - origin_w) * v_ef + origin_w * v_sf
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
            held_lift(f64::from(position) - f64::from(tail.pos), us.saturating_sub(tail.us), v0, RECENT_US)
        } else if self.len == 1 {
            let dt_lift = end.us.saturating_sub(tail.us);
            let first_dt = tail.us.saturating_sub(self.origin.us).min(RECENT_US);
            let hold_cap = if self.origin_n == 1 { first_dt } else { RECENT_US };
            let hold = ((hold_cap as f64) - (dt_lift as f64)).max(0.0);
            let dx = f64::from(end.pos) - f64::from(tail.pos);
            let eval_anchor = |anchor: Mark| -> f64 {
                let base_dx = f64::from(tail.pos) - f64::from(anchor.pos);
                let span_end = end.us.saturating_sub(anchor.us).max(MIN_US) as f64;
                let extra_t = if base_dx * dx > 0.0 && base_dx.abs() > 0.0 {
                    hold * (dx.abs() / base_dx.abs()).min(1.0)
                } else { 0.0 };
                let v_total = (base_dx + dx) * 1_000_000.0 / (span_end + extra_t);
                let v_prior = speed_between(anchor.pos, anchor.us, tail.pos, tail.us);
                let v_lift = held_lift(dx, dt_lift, v_prior, hold_cap);
                if v_lift.abs() > v_total.abs() { v_lift } else { v_total }
            };
            let v0 = eval_anchor(self.origin);
            if self.origin_n >= 2 {
                let dt_ot = tail.us.saturating_sub(self.origin_tail.us) as f64;
                let w_ot = 1.0 - smooth_drop(dt_ot, 2_000.0, MIN_US as f64);
                let v_end_model = (1.0 - w_ot) * v0 + w_ot * eval_anchor(self.origin_tail);
                let ow = smooth_drop(self.origin_tail.us.saturating_sub(self.origin.us) as f64, 0.0, 20.0);
                if ow > 0.0 {
                    let v_tail = speed_between(self.origin_tail.pos, self.origin_tail.us, tail.pos, tail.us);
                    let tick = tail.us.saturating_sub(self.origin_tail.us);
                    let span_end = end.us.saturating_sub(self.origin_tail.us).max(tick.saturating_mul(2));
                    let v_end = speed_between(self.origin_tail.pos, 0, end.pos, span_end);
                    let v_start_model = if v_end.abs() > v_tail.abs() { v_end } else { v_tail };
                    (1.0 - ow) * v_end_model + ow * v_start_model
                } else {
                    v_end_model
                }
            } else {
                v0
            }
        } else {
            let span = end.us.saturating_sub(self.origin.us);
            speed_between(self.origin.pos, self.origin.us, end.pos, end.us)
                * (1.0 - smooth_drop(span as f64, 0.0, 500.0))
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
