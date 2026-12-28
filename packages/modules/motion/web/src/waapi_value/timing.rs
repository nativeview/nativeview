//! Piecewise timing compilation. Split the input trajectory before mapping its values, so
//! an arbitrarily narrow interpolation range can never disappear between adjacent frames.

use nativeview_motion::EasingCurve;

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
