//! Piecewise timing compilation. Split the input trajectory before mapping its values, so
//! an arbitrarily narrow interpolation range can never disappear between adjacent frames.

use nativeview_motion::{EasingCurve, LinearCurve};

use super::{Compiler, MAX_INTERPOLATE_STOPS, Sample, TIMING_STOPS, UNROLL_BUDGET, clamp_state, push};

impl Compiler<'_> {
    pub(super) fn emit_timing(&self, idx: u8, easing: EasingCurve, t0: f32, clamp: (f32, f32), out: &mut Vec<Sample>) {
        let span = self.active.span(idx);
        let d = span.duration_s;
        if let EasingCurve::Step { count, .. } = easing.sanitized() {
            // Duplicate offsets create instantaneous jumps. Sample inside each plateau so
            // finite-precision division at an edge cannot round back to the previous step.
            if count as usize > UNROLL_BUDGET {
                return self.sample_uniform(idx, d, t0, clamp, UNROLL_BUDGET, out);
            }
            for i in 0..count {
                let at = |k| d * (k as f32 / count as f32);
                let p = (i as f32 + 0.5) / count as f32;
                let v = span.start + (span.end - span.start) * easing.evaluate(p);
                let (v, vel) = clamp_state((v, 0.0), clamp.0, clamp.1);
                for t in [at(i), at(i + 1)] {
                    push(out, Sample { t: t0 + t, v, vel });
                }
            }
            return self.sample(idx, d, t0, clamp, out);
        }
        if let EasingCurve::LinearStops(linear) = easing.sanitized() {
            return self.emit_linear_stops(idx, linear, t0, clamp, out);
        }
        let mut knots = [0.0; MAX_INTERPOLATE_STOPS];
        let count = self.chain.linear_knots(&mut knots);
        let linear = easing == EasingCurve::Linear;
        let intervals = if linear && count.is_some() { 1 } else { TIMING_STOPS - 1 };
        let mut cuts = [0.0; MAX_INTERPOLATE_STOPS + 2];
        self.sample(idx, 0.0, t0, clamp, out);
        let mut lo = 0.0;
        let mut a = span.start;
        for i in 1..=intervals {
            let hi = d * (i as f32 / intervals as f32);
            let b = self.active.eval_node(idx, hi).0;
            let mut n = 0;
            for &k in knots[..count.unwrap_or(0)].iter().chain(&[clamp.0, clamp.1]) {
                if k > a.min(b) && k < a.max(b) {
                    cuts[n] = if linear {
                        lo + (hi - lo) * ((k - a) / (b - a))
                    } else {
                        self.crossing(idx, k, lo, hi, a < b)
                    };
                    n += 1;
                }
            }
            cuts[..n].sort_unstable_by(f32::total_cmp);
            for &t in &cuts[..n] {
                self.sample(idx, t, t0, clamp, out);
            }
            self.sample(idx, hi, t0, clamp, out);
            (lo, a) = (hi, b);
        }
    }

    fn emit_linear_stops(
        &self,
        idx: u8,
        linear: LinearCurve,
        t0: f32,
        clamp: (f32, f32),
        out: &mut Vec<Sample>,
    ) {
        let span = self.active.span(idx);
        let d = span.duration_s;
        let delta = span.end - span.start;
        let mut knots = [0.0; MAX_INTERPOLATE_STOPS];
        let knot_count = self.chain.linear_knots(&mut knots);
        let mut cuts = [0.0; MAX_INTERPOLATE_STOPS + 2];
        let keep_vel = self.chain.uses_velocity();

        linear.with_stops(|stops| {
            let mut p_lo = 0.0_f32;
            let mut stop_idx = 0usize;
            while p_lo < 1.0 {
                while stop_idx < stops.len() && stops[stop_idx].input <= p_lo {
                    stop_idx += 1;
                }
                let p_hi = if stop_idx < stops.len() && stops[stop_idx].input < 1.0 {
                    stops[stop_idx].input
                } else {
                    1.0
                };
                let (y_lo, y_hi) = LinearCurve::segment_limits_of(stops, p_lo, p_hi);
                let t_lo = p_lo * d;
                let t_hi = p_hi * d;
                let seg_d = t_hi - t_lo;
                let a = span.start + delta * y_lo;
                let b = span.start + delta * y_hi;
                let vel = if keep_vel && seg_d > 0.0 {
                    let v = (b - a) / seg_d;
                    if v.is_finite() { v } else { 0.0 }
                } else {
                    0.0
                };
                if let Some(k_count) = knot_count {
                    let (va, vela) = clamp_state((a, vel), clamp.0, clamp.1);
                    push(out, Sample { t: t0 + t_lo, v: va, vel: vela });
                    let mut n = 0usize;
                    let (lo_v, hi_v) = (a.min(b), a.max(b));
                    for &k in knots[..k_count].iter().chain(&[clamp.0, clamp.1]) {
                        if k > lo_v && k < hi_v && n < cuts.len() {
                            cuts[n] = t_lo + seg_d * ((k - a) / (b - a));
                            n += 1;
                        }
                    }
                    cuts[..n].sort_unstable_by(f32::total_cmp);
                    for &tc in &cuts[..n] {
                        let frac = if seg_d > 0.0 { ((tc - t_lo) / seg_d).clamp(0.0, 1.0) } else { 0.0 };
                        let vc = a + (b - a) * frac;
                        let (vc, velc) = clamp_state((vc, vel), clamp.0, clamp.1);
                        push(out, Sample { t: t0 + tc, v: vc, vel: velc });
                    }
                    let (vb, velb) = clamp_state((b, vel), clamp.0, clamp.1);
                    push(out, Sample { t: t0 + t_hi, v: vb, vel: velb });
                } else {
                    let sub = (((p_hi - p_lo) * (TIMING_STOPS - 1) as f32).ceil() as usize).max(1);
                    for j in 0..=sub {
                        let frac = j as f32 / sub as f32;
                        let tj = t_lo + seg_d * frac;
                        let vj = a + (b - a) * frac;
                        let (vj, velj) = clamp_state((vj, vel), clamp.0, clamp.1);
                        push(out, Sample { t: t0 + tj, v: vj, vel: velj });
                    }
                }
                p_lo = p_hi;
            }
        });
        let (end_v, end_vel) = self.active.eval_node(idx, d);
        let (end_v, end_vel) = clamp_state((end_v, if keep_vel { end_vel } else { 0.0 }), clamp.0, clamp.1);
        push(out, Sample { t: t0 + d, v: end_v, vel: end_vel });
    }

    fn crossing(&self, idx: u8, knot: f32, mut lo: f32, mut hi: f32, rising: bool) -> f32 {
        loop {
            let mid = lo + (hi - lo) * 0.5;
            if mid == lo || mid == hi {
                let error = |t| (self.active.eval_node(idx, t).0 - knot).abs();
                return if error(lo) < error(hi) { lo } else { hi };
            }
            let value = self.active.eval_node(idx, mid).0;
            if value == knot {
                return mid;
            }
            if (value < knot) == rising {
                lo = mid;
            } else {
                hi = mid;
            }
        }
    }
}
