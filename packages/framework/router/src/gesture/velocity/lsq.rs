//! Smooth O(N) Gaussian recency-weighted LSQ1 velocity estimation with
//! refresh-rate-invariant degree-(2,3) macro curvature, C^inf harmonic tail
//! calibration, and continuous window + capacity eviction tapering.

use nativeview_physics::VelocityTrackerConfig;

pub(super) const DRAG: VelocityTrackerConfig = VelocityTrackerConfig::DRAG;
pub(super) const MIN_US: u64 = DRAG.min_dt_ms.as_u64() * 1_000;
pub(super) const WINDOW_US: u64 = DRAG.pause_reset_ms.as_u64() * 1_000;
/// Age (us) at which samples begin C1 tapering toward zero weight (`WINDOW_US`).
pub(super) const WIN_LO_US: f64 = WINDOW_US as f64;
/// Hard ring-buffer eviction age (us): `16 ms` C1 taper past `WINDOW_US` preserves
/// full 6-frame 60 Hz windows (`age == 100_000`) while guaranteeing `0.00 dp/s` eviction.
pub(super) const EVICT_US: u64 = WINDOW_US + 16_000;
/// Held-frame span (one 60 Hz frame) when a lift arrives shortly after the final move.
pub(super) const RECENT_US: u64 = 16_667;
/// Power-of-two lossless ring-buffer capacity (`256` samples covers `2,200 Hz` across `116 ms`).
pub(super) const RAW_CAP: usize = 256;
pub(super) const RAW_MASK: usize = RAW_CAP - 1;
/// Stack fast-path buffer size covering `<= 240 Hz` streams without zeroing `RAW_CAP`.
const FAST_CAP: usize = 32;
/// Medium stack buffer covering `eval_causal_work` (`2 * MAX_BUCKETS = 136`) without zeroing `RAW_CAP`.
const MID_CAP: usize = 136;
/// Capacity fullness ramp start (`224..256`) so `> 2,200 Hz` streams fade `s[0]` to `0` before eviction.
const CAP_FADE_START: f64 = (RAW_CAP - 32) as f64;
const CAP_TAIL_LEN: f64 = 24.0;

/// Gaussian recency scale (us) during speed transitions, ramps, pauses, and post-pause flicks.
const TAU_SHORT_US: f64 = 12_000.0;
/// Gaussian recency scale (us) during stationary steady drags (averages out jitter and 1x DPR rounding).
const TAU_STEADY_US: f64 = 38_000.0;
/// Gaussian support (us) for refresh-rate-invariant macro degree-2+3 curvature estimation.
const TAU_CURV_US: f64 = 42_000.0;
/// Curvature F-statistic scale separating steady jitter/rounding from real ramps, steps, and S-curves.
const CURV_SCALE: f64 = 0.015;
/// Exponential decay rate bounding `d(log hb)/dt` when a sub-point widens into a full anchor.
const HARM_BASE_RATE: f64 = 34.0;
/// Convex Gaussian-to-tempered-Gaussian kernel parameters: exact Gaussian to `O(a^6)` across
/// normal frames while keeping `85..95 ms` dominance (`30x+`) and mild `95..116 ms` tails.
const KERNEL_K: f64 = 14.0;
const KERNEL_BETA: f64 = 0.25;
/// Fraction of an unobserved held-back lift interval attributed to the lift itself.
const LIFT_HOLD_BETA: f64 = 0.45;

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(super) struct Mark { pub(super) pos: f32, pub(super) us: u64 }

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(super) struct RawSample { pub(super) pos: f32, pub(super) rel_us: u32 }
impl RawSample { pub(super) const ZERO: Self = Self { pos: 0.0, rel_us: 0 }; }

/// Zero-copy view into the circular raw-sample buffer (eliminates per-sample stack flattening).
#[derive(Clone, Copy)]
pub(super) struct RingSlice<'a> {
    samples: &'a [RawSample; RAW_CAP], head: usize, len: usize, base_us: u64,
}

impl<'a> RingSlice<'a> {
    #[inline(always)]
    pub(super) const fn new(samples: &'a [RawSample; RAW_CAP], head: usize, len: usize, base_us: u64) -> Self {
        Self { samples, head, len, base_us }
    }
    #[inline(always)] pub(super) const fn len(&self) -> usize { self.len }
    #[inline(always)]
    pub(super) const fn raw_parts(&self) -> (&'a [RawSample; RAW_CAP], usize, usize, u64) {
        (self.samples, self.head, self.len, self.base_us)
    }
    #[inline(always)] fn get(&self, i: usize) -> RawSample { self.samples[(self.head + i) & RAW_MASK] }
    #[inline(always)] pub(super) fn pos(&self, i: usize) -> f32 { self.get(i).pos }
    #[inline(always)] pub(super) fn us(&self, i: usize) -> u64 { self.base_us.saturating_add(u64::from(self.get(i).rel_us)) }
    #[inline(always)]
    pub(super) fn mark(&self, i: usize) -> Mark {
        let s = self.get(i);
        Mark { pos: s.pos, us: self.base_us.saturating_add(u64::from(s.rel_us)) }
    }
    #[inline(always)]
    pub(super) const fn slice_from(&self, offset: usize) -> Self {
        Self {
            samples: self.samples,
            head: (self.head + offset) & RAW_MASK,
            len: self.len.saturating_sub(offset),
            base_us: self.base_us,
        }
    }
}

pub(super) fn clamp_velocity(speed: f64) -> f32 {
    if !speed.is_finite() { return 0.0; }
    let limit = f64::from(DRAG.max_velocity);
    speed.clamp(-limit, limit) as f32
}

pub(super) fn speed_between(from_pos: f32, from_us: u64, to_pos: f32, to_us: u64) -> f64 {
    let span = to_us.saturating_sub(from_us);
    if span == 0 { return 0.0; }
    let taper = 1.0 - smooth_drop(span as f64, 0.0, 500.0);
    (f64::from(to_pos) - f64::from(from_pos)) * 1_000_000.0 / (span.max(MIN_US) as f64) * taper
}

/// C1 cubic Hermite drop: `1.0` for `x <= lo`, `0.0` for `x >= hi`.
#[inline(always)]
pub(super) fn smooth_drop(x: f64, lo: f64, hi: f64) -> f64 {
    if x <= lo { return 1.0; }
    if x >= hi { return 0.0; }
    let u = (x - lo) / (hi - lo);
    1.0 - u * u * (3.0 - 2.0 * u)
}

/// C2 quintic Hermite drop: `1.0` for `x <= lo`, `0.0` for `x >= hi`, zero 1st & 2nd endpoint derivatives.
#[inline(always)]
fn smooth2_drop(x: f64, lo: f64, hi: f64) -> f64 {
    if x <= lo { return 1.0; }
    if x >= hi { return 0.0; }
    let u = (x - lo) / (hi - lo);
    1.0 - u * u * u * (10.0 + u * (-15.0 + 6.0 * u))
}

/// C^inf Gaussian-to-tempered recency kernel: bit-exact `exp(-a^2)` on burst-free streams
/// (`sub_env == 0`) and smoothly tempered on burst streams to prevent `1e-34` anchor underflow.
#[inline(always)]
fn recency_w(a: f64, sub_env: f64) -> f64 {
    let a2 = a * a;
    if sub_env <= 0.0 { return (-a2).exp(); }
    let t_phi = (1.0 - KERNEL_BETA) * KERNEL_K * (a2 / KERNEL_K).tanh() + KERNEL_BETA * a2;
    (-((1.0 - sub_env) * a2 + sub_env * t_phi)).exp()
}

/// C1 window-age taper: `1.0` for `age <= 100 ms`, strictly `0.0` at `age >= 116 ms`.
#[inline(always)] pub(super) fn win_w(age_us: f64) -> f64 { smooth_drop(age_us, WIN_LO_US, EVICT_US as f64) }
/// Capacity saturation factor (`0.0` for `n <= 224`, `1.0` at `n == RAW_CAP`).
#[inline(always)] pub(super) fn cap_full(n: usize) -> f64 { 1.0 - smooth_drop(n as f64, CAP_FADE_START, RAW_CAP as f64) }
/// Leading-sample capacity taper (`0.0` at `i == 0` when `full == 1.0`).
#[inline(always)]
pub(super) fn cap_w(i: usize, full: f64) -> f64 {
    if full <= 0.0 { 1.0 } else { 1.0 - full * smooth_drop(i as f64, 0.0, CAP_TAIL_LEN) }
}
#[inline(always)] fn step_w(dt_us: f64) -> f64 { 1.0 - smooth_drop(dt_us, 400.0, 900.0) }
#[inline(always)] fn pt_gap_w(dt_us: f64) -> f64 { 1.0 - smooth_drop(dt_us, 500.0, 4_450.0) }
#[inline(always)]
fn ww_at(i: usize, age: f64, apply_win_w: bool, cf: f64) -> f64 {
    (if apply_win_w { win_w(age) } else { 1.0 }) * cap_w(i, cf)
}

/// Smoothly accounts for up to one unobserved held-back frame (`hold_cap`) while
/// preserving exact velocity invariance on a steady held lift sample.
pub(super) fn held_lift(dx: f64, dt_us: u64, prior_speed: f64, hold_cap: f64) -> f64 {
    if dx == 0.0 { return 0.0; }
    let dt_eff = dt_us.max(MIN_US) as f64;
    let hold = (hold_cap - dt_eff).max(0.0);
    let prior = if dx * prior_speed > 0.0 { prior_speed.abs() } else { 0.0 };
    let mag = (dx.abs() - (1.0 - LIFT_HOLD_BETA) * prior * hold * 1e-6).max(0.0)
        * 1_000_000.0 / (dt_eff + LIFT_HOLD_BETA * hold);
    mag.copysign(dx)
}

/// Degree-0 scale-invariant weighted orthogonal degree-(2,3) curvature signal
/// `kappa * R^2^2`, computed in scalar loops with zero stack scratch arrays and
/// an exact 2-pass linear fast path.
fn poly23_signal(xs: Option<&[f64]>, ps: &[f64], cw: &[f64], dof_pts: f64) -> f64 {
    let n = ps.len();
    if n < 3 { return 0.0; }
    let (mut sw, mut sx, mut sp, mut max_w) = (0.0, 0.0, 0.0, 0.0f64);
    for i in 0..n {
        let w = cw[i];
        let x = match xs { Some(s) => s[i], None => i as f64 };
        sw += w;
        sx += w * x;
        sp += w * ps[i];
        if w > max_w { max_w = w; }
    }
    if sw <= 0.0 { return 0.0; }
    let (x_bar, p_bar) = (sx / sw, sp / sw);

    let (mut m2, mut m3_raw, mut m4_raw, mut cov_xp, mut var_p, mut p_scale) = (0.0, 0.0, 0.0, 0.0, 0.0, 0.0f64);
    for i in 0..n {
        let (w, x) = (cw[i], match xs { Some(s) => s[i], None => i as f64 });
        let (dx, dp) = (x - x_bar, ps[i] - p_bar);
        let dx2 = dx * dx;
        let w_dx2 = w * dx2;
        m2 += w_dx2;
        m3_raw += w_dx2 * dx;
        if n >= 4 { m4_raw += w_dx2 * dx2; }
        cov_xp += w * dx * dp;
        var_p += w * dp * dp;
        if w > 0.0 { let ap = dp.abs(); if ap > p_scale { p_scale = ap; } }
    }
    let var_x = m2 / sw;
    if var_x <= 1e-12 || p_scale <= 0.0 || var_p <= 0.0 { return 0.0; }
    if var_p - (cov_xp * cov_xp) / m2 <= 1e-12 * var_p { return 0.0; }

    let (inv_x, inv_p) = (1.0 / var_x.sqrt(), 1.0 / p_scale);
    let inv_x2 = inv_x * inv_x;
    let (m3, a1, c1) = ((m3_raw / sw) * (inv_x2 * inv_x), (m4_raw / sw) * (inv_x2 * inv_x2), (cov_xp / sw) * inv_x * inv_p);

    let (mut d2, mut c2_num, mut a2_num, mut rss1) = (0.0, 0.0, 0.0, 0.0);
    for i in 0..n {
        let (w, x) = (cw[i], match xs { Some(s) => s[i], None => i as f64 });
        let (u, dp) = ((x - x_bar) * inv_x, (ps[i] - p_bar) * inv_p);
        let (q, r) = (u * u - 1.0 - m3 * u, dp - c1 * u);
        rss1 += w * r * r;
        d2 += w * q * q;
        c2_num += w * q * dp;
        if n >= 4 { a2_num += w * (u * u * u) * q; }
    }
    if d2 <= 1e-12 * sw { return 0.0; }
    let c2 = c2_num / d2;
    let w2 = 1.0 - smooth_drop(d2 / sw, 1e-4, 1e-2);
    let mut e_curv = w2 * c2 * c2 * d2;

    if n >= 4 && dof_pts > 4.0 && max_w > 0.0 && sw > 2.0 * max_w {
        let (a2, mut d3, mut c3_num) = (a2_num / d2, 0.0, 0.0);
        for i in 0..n {
            let (w, x) = (cw[i], match xs { Some(s) => s[i], None => i as f64 });
            let (u, dp) = ((x - x_bar) * inv_x, (ps[i] - p_bar) * inv_p);
            let q = u * u - 1.0 - m3 * u;
            let q3 = u * u * u - m3 - a1 * u - a2 * q;
            d3 += w * q3 * q3;
            c3_num += w * q3 * dp;
        }
        if d3 > 1e-12 * sw {
            let (c3, neff) = (c3_num / d3, sw / max_w);
            let cond3 = 1.0 - smooth_drop(d3 / sw, 1e-4, 1e-2);
            let w3 = cond3 * (1.0 - smooth_drop(dof_pts, 4.0, 5.0))
                * (0.65 * (1.0 - smooth_drop(neff, 2.0, 2.65)) + 0.35 * (1.0 - smooth_drop(neff, 3.0, 4.2)));
            e_curv += w3 * c3 * c3 * d3;
        }
    }
    let r2 = if rss1 > 0.0 { (e_curv / rss1).min(1.0) } else { 0.0 };
    let amp23 = (e_curv / sw).sqrt();
    let denom = c1.abs() + amp23;
    (if denom > 0.0 { amp23 / denom } else { 0.0 }) * r2 * r2
}

/// Evaluates the C1-continuous pause, elongated-deceleration, and initial-dwell
/// stay factor (`0..=1`) in O(N) scalar passes with zero stack scratch arrays,
/// summing each step's complementary `age_next in 3..5 ms` final-step and
/// interior-pause attenuations so transitions across `4 ms` have zero V-kink.
fn compute_pause_stay(
    ps: &[f64], ts: &[f64], need_ww: bool, apply_win_w: bool, cf: f64, origin_in_window: bool,
) -> f64 {
    let n = ts.len();
    if n < 3 { return 1.0; }
    let (m, t_ref, mut pause_stay) = (n - 1, ts[n - 1], 1.0f64);
    let (mut total_sw, mut sum_r) = (0.0, 0.0);
    for k in 0..m {
        let dt_k = ts[k + 1] - ts[k];
        let sw_k = if dt_k <= 400.0 { 0.0 } else if dt_k >= 900.0 { 1.0 } else { step_w(dt_k) };
        total_sw += sw_k;
        if k >= 1 { sum_r += sw_k * dt_k; }
    }

    let (mut w_sum, mut dt_sum, mut dp_sum, mut prefix_sw) = (0.0, 0.0, 0.0, 0.0);
    let (mut prev_sw, mut prev_ww, mut prev_dp) = (0.0, 0.0, 0.0);
    for k in 0..m {
        let (dt_k, dp_k) = (ts[k + 1] - ts[k], (ps[k + 1] - ps[k]).abs());
        let sw_k = if dt_k <= 400.0 { 0.0 } else if dt_k >= 900.0 { 1.0 } else { step_w(dt_k) };
        let ww_k = if need_ww { ww_at(k, t_ref - ts[k], apply_win_w, cf) } else { 1.0 };
        prefix_sw += sw_k;
        let age_next = t_ref - ts[k + 1];

        let mut att_last = 0.0f64;
        if k >= 1 && age_next < 5_000.0 && sw_k > 0.0 && ww_k > 0.0 && w_sum > 0.0 {
            let is_last = smooth_drop(age_next, 3_000.0, 5_000.0) * sw_k * ww_k;
            let prev_ok = 1.0 - smooth_drop(w_sum, 0.5, 1.0);
            let (avg_prev, avg_dp) = ((dt_sum / w_sum).max(MIN_US as f64), dp_sum / w_sum);
            let ratio = dt_k / avg_prev;
            if ratio > 1.55 {
                let dp_min = dp_k + prev_sw * prev_ww * (prev_dp - dp_k).min(0.0);
                let mut decel_w = if avg_dp > 0.0 { smooth_drop(dp_min / avg_dp, 0.55, 0.85) } else { 1.0 };
                if dt_k > 0.0 && dt_sum > 0.0 {
                    let two_step = (ts[k + 1] - ts[k - 1]) / (2.0 * avg_prev);
                    let stretch_w = (1.0 - smooth_drop(two_step, 1.35, 1.55)) * (1.0 - smooth_drop(w_sum, 1.2, 1.8));
                    let (avg_v, v_last) = (dp_sum / dt_sum, dp_k / dt_k);
                    let v_drop = if avg_v > 0.0 { smooth_drop(v_last / avg_v, 0.38, 0.50) } else { 1.0 };
                    decel_w = decel_w.max(stretch_w * v_drop);
                }
                let eff = (1.0 - decel_w * (1.0 - smooth_drop(ratio, 1.55, 1.95))).min(smooth_drop(ratio, 2.30, 2.80));
                att_last = is_last * prev_ok * (1.0 - eff);
            }
        }

        let mut att_int = 0.0f64;
        if k + 1 < m && age_next > 3_000.0 && sw_k > 0.0 && ww_k > 0.0 {
            let n_after = total_sw - prefix_sw;
            if n_after > 0.3 {
                let denom_n = if n_after > 1.0 { n_after } else { 1.0 };
                if (k == 0 && origin_in_window) || dt_k * denom_n > 4.8 * age_next {
                    let valid = (1.0 - smooth_drop(age_next, 3_000.0, 5_000.0))
                        * sw_k * ww_k * (1.0 - smooth_drop(n_after, 0.3, 0.8));
                    if valid > 0.0 {
                        let jump = dt_k / (age_next / denom_n);
                        if jump > 4.8 {
                            att_int = att_int.max(valid * (1.0 - smooth_drop(jump, 4.8, 6.2)));
                        }
                        if k == 0 && origin_in_window && jump > 1.50 && age_next < 48_000.0 {
                            let mean_r = sum_r / n_after;
                            let unif_w = if mean_r > 0.0 {
                                let mut var_r = 0.0;
                                for j in 1..m {
                                    let dt_j = ts[j + 1] - ts[j];
                                    let sw_j = if dt_j <= 400.0 { 0.0 } else if dt_j >= 900.0 { 1.0 } else { step_w(dt_j) };
                                    let d = dt_j - mean_r;
                                    var_r += sw_j * d * d;
                                }
                                smooth_drop((var_r / n_after).max(0.0).sqrt() / mean_r, 0.12, 0.25)
                            } else { 1.0 };
                            let t_long = 1.0 - smooth_drop(age_next, 22_000.0, 32_000.0);
                            let short_w = smooth_drop(age_next, 36_000.0, 48_000.0);
                            let jump_drop = smooth_drop(jump, 1.50 + 0.85 * t_long, 1.95 + 0.85 * t_long);
                            att_int = att_int.max(valid * unif_w * short_w * (1.0 - jump_drop));
                        }
                    }
                }
            }
        }

        if att_last + att_int > 0.0 {
            pause_stay = pause_stay.min((1.0 - (att_last + att_int)).max(0.0));
        }
        if sw_k > 0.0 && ww_k > 0.0 && age_next > 500.0 {
            let wj = if age_next >= 2_000.0 { sw_k * ww_k } else { sw_k * ww_k * (1.0 - smooth_drop(age_next, 500.0, 2_000.0)) };
            w_sum += wj; dt_sum += wj * dt_k; dp_sum += wj * dp_k;
        }
        (prev_sw, prev_ww, prev_dp) = (sw_k, ww_k, dp_k);
    }
    pause_stay
}

#[inline(always)]
fn harmonic_base_frac(i: usize, n: usize, ts: &[f64], origin_in_window: bool) -> f64 {
    if i + 1 == n || (i == 0 && origin_in_window) { 1.0 }
    else {
        let gw = 1.0 - smooth2_drop(ts[i + 1] - ts[i], 1_900.0, 4_800.0);
        if gw >= 1.0 { 1.0 } else { (-HARM_BASE_RATE * (1.0 - gw)).exp() }
    }
}

/// Evaluates release velocity in O(N) using centered Gaussian recency-weighted LSQ1
/// (algebraically identical to non-negatively weighted pairwise secants).
pub(super) fn solve_lsq1(
    ps: &[f64], ts: &[f64], p_raw: Option<&[f64]>,
    check_idx_curv: bool, apply_win_w: bool, origin_in_window: bool,
) -> f64 {
    let n = ps.len();
    if n < 2 { return 0.0; }
    let t_ref = ts[n - 1];
    let span = t_ref - ts[0];
    if span <= 0.0 { return 0.0; }
    if n == 2 { return (ps[1] - ps[0]) * 1_000_000.0 / span.max(MIN_US as f64); }

    // Exact convexity fast path: if every consecutive active secant slope agrees with
    // the global line slope within 1e-7, any positive LSQ1 weight vector yields the
    // same slope within 1e-7 (exact scale/odd/translation invariance, 0 exp() calls).
    let cf = if apply_win_w { cap_full(n) } else { 0.0 };
    let need_ww = apply_win_w && (span > WIN_LO_US || cf > 0.0);
    let (mut first_a, mut last_a, mut eff_span) = (n, 0usize, 0.0f64);
    for i in 0..n {
        let age = t_ref - ts[i];
        let ww_i = if need_ww { ww_at(i, age, apply_win_w, cf) } else { 1.0 };
        let sp = ww_i * age;
        if sp > eff_span { eff_span = sp; }
        let p = match p_raw { Some(s) => s[i], None => 1.0 };
        if ww_i > 0.0 && p > 0.0 {
            if first_a == n { first_a = i; }
            last_a = i;
        }
    }
    if eff_span <= 0.0 { return 0.0; }
    if first_a < last_a && ts[last_a] > ts[first_a] {
        let v_line = (ps[last_a] - ps[first_a]) / (ts[last_a] - ts[first_a]);
        let abs_v = v_line.abs();
        let (mut prev_a, mut collinear) = (first_a, true);
        for i in (first_a + 1)..=last_a {
            let ww_i = if need_ww { ww_at(i, t_ref - ts[i], apply_win_w, cf) } else { 1.0 };
            let p = match p_raw { Some(s) => s[i], None => 1.0 };
            if ww_i <= 0.0 || p <= 0.0 { continue; }
            let dt = ts[i] - ts[prev_a];
            let dp = ps[i] - ps[prev_a];
            if (dt <= 0.0 && dp != 0.0) || (dt > 0.0 && (dp - v_line * dt).abs() > 1e-7 * abs_v * dt) {
                collinear = false;
                break;
            }
            prev_a = i;
        }
        if collinear {
            return v_line * 1_000_000.0 * (eff_span / (MIN_US as f64)).min(1.0);
        }
    }

    if n <= FAST_CAP {
        let mut w_buf = [0.0f64; FAST_CAP];
        solve_lsq1_with_buf(ps, ts, p_raw, check_idx_curv, apply_win_w, origin_in_window, eff_span, cf, need_ww, &mut w_buf[..n])
    } else if n <= MID_CAP {
        let mut w_buf = [0.0f64; MID_CAP];
        solve_lsq1_with_buf(ps, ts, p_raw, check_idx_curv, apply_win_w, origin_in_window, eff_span, cf, need_ww, &mut w_buf[..n])
    } else {
        let mut w_buf = [0.0f64; RAW_CAP];
        solve_lsq1_with_buf(ps, ts, p_raw, check_idx_curv, apply_win_w, origin_in_window, eff_span, cf, need_ww, &mut w_buf[..n])
    }
}

#[allow(clippy::too_many_arguments)]
fn solve_lsq1_with_buf(
    ps: &[f64], ts: &[f64], p_raw: Option<&[f64]>,
    check_idx_curv: bool, apply_win_w: bool, origin_in_window: bool,
    eff_span: f64, cf: f64, need_ww: bool, w_buf: &mut [f64],
) -> f64 {
    let (n, t_ref, inv_tau_curv) = (ps.len(), ts[ps.len() - 1], 1.0 / TAU_CURV_US);
    let mut dof_pts = 0.0f64;
    for i in 0..n {
        let age = t_ref - ts[i];
        let ww_i = if need_ww { ww_at(i, age, apply_win_w, cf) } else { 1.0 };
        let a = age * inv_tau_curv;
        w_buf[i] = ww_i * (-(a * a)).exp();
        dof_pts += ww_i;
    }

    let sig_t = poly23_signal(Some(ts), ps, w_buf, dof_pts);
    let sig = if check_idx_curv && sig_t > 1e-7 { sig_t.min(poly23_signal(None, ps, w_buf, dof_pts)) } else { sig_t };
    let pause_stay = compute_pause_stay(ps, ts, need_ww, apply_win_w, cf, origin_in_window);
    let s_ratio = sig / CURV_SCALE;
    let steady = (-(s_ratio * s_ratio)).exp() * pause_stay;
    let tau_lo = TAU_SHORT_US - 5_000.0 * (1.0 - smooth_drop(sig, 0.08, 0.14)) * smooth_drop(eff_span, 18_000.0, 26_000.0);
    let inv_tau = 1.0 / (tau_lo + (TAU_STEADY_US - tau_lo) * steady);

    let (mut sw, mut t_bar, mut p_bar) = (0.0, 0.0, 0.0);
    match p_raw {
        None => {
            for i in 0..n {
                let age = t_ref - ts[i];
                let a = age * inv_tau;
                let ww_i = if need_ww { ww_at(i, age, apply_win_w, cf) } else { 1.0 };
                let wi = if ww_i <= 0.0 { 0.0 } else { ww_i * (-(a * a)).exp() };
                w_buf[i] = wi;
                sw += wi;
                t_bar += wi * ts[i];
                p_bar += wi * ps[i];
            }
        }
        Some(pr) => {
            let mut max_sub = 0.0f64;
            for i in 0..n {
                let age = t_ref - ts[i];
                let ww_i = if need_ww { ww_at(i, age, apply_win_w, cf) } else { 1.0 };
                let s_i = ww_i * (1.0 - pr[i]);
                if s_i > max_sub { max_sub = s_i; }
            }
            let sub_env = 1.0 - smooth_drop(max_sub, 0.0, 0.08);
            let mut has_sub = false;
            for i in 0..n {
                let age = t_ref - ts[i];
                let a = age * inv_tau;
                let ww_i = if need_ww { ww_at(i, age, apply_win_w, cf) } else { 1.0 };
                let w_t = if ww_i <= 0.0 { 0.0 } else { ww_i * recency_w(a, sub_env) };
                w_buf[i] = w_t;
                if w_t > 0.0 && pr[i] > 0.0 && pr[i] < 1.0 { has_sub = true; }
            }
            if !has_sub {
                for i in 0..n {
                    let wi = pr[i] * w_buf[i];
                    w_buf[i] = wi;
                    sw += wi;
                    t_bar += wi * ts[i];
                    p_bar += wi * ps[i];
                }
            } else {
                // O(N) C^1 power-mean harmonic tail calibration: base membership follows
                // inter-sample gap width (`pt_gap_w`) with bounded log-derivative, preventing
                // long-span burst sub-points from overtaking Gaussian-decayed pre-pause anchors.
                let (mut swb, mut tb, mut swb_raw, mut tb_raw) = (0.0, 0.0, 0.0, 0.0);
                for i in 0..n {
                    let age = t_ref - ts[i];
                    let hb = harmonic_base_frac(i, n, ts, origin_in_window);
                    let w = pr[i] * w_buf[i] * hb;
                    swb += w;
                    tb += w * ts[i];
                    let ww_i = if need_ww { ww_at(i, age, apply_win_w, cf) } else { 1.0 };
                    let wr = pr[i] * ww_i * hb;
                    swb_raw += wr;
                    tb_raw += wr * ts[i];
                }
                let (mut vb, mut den_full, mut vb_raw, mut den_raw) = (0.0, 0.0, 0.0, 0.0);
                if swb > 0.0 {
                    tb /= swb;
                    for i in 0..n {
                        let w = pr[i] * w_buf[i] * harmonic_base_frac(i, n, ts, origin_in_window);
                        if w > 0.0 { let dt = ts[i] - tb; vb += w * dt * dt; }
                    }
                    den_full = swb * vb;
                }
                if swb_raw > 0.0 {
                    tb_raw /= swb_raw;
                    for i in 0..n {
                        let age = t_ref - ts[i];
                        let ww_i = if need_ww { ww_at(i, age, apply_win_w, cf) } else { 1.0 };
                        let wr = pr[i] * ww_i * harmonic_base_frac(i, n, ts, origin_in_window);
                        if wr > 0.0 { let dt = ts[i] - tb_raw; vb_raw += wr * dt * dt; }
                    }
                    den_raw = swb_raw * vb_raw;
                }
                let base_ready = 1.0 - smooth_drop(den_raw, 0.0, 2e6);
                for i in 0..n {
                    let (p, w_t) = (pr[i], w_buf[i]);
                    let g = smooth_drop(p, 0.35, 1.0) * base_ready;
                    let wi = if g > 0.0 && p > 0.0 && w_t > 0.0 && den_full > 0.0 {
                        let d_tb = tb - ts[i];
                        let s_i = vb + swb * d_tb * d_tb;
                        if s_i > 0.0 {
                            let c_i = (den_full / s_i).min(w_t);
                            let rb = (c_i / w_t).cbrt();
                            let u = g + (1.0 - g) * (rb * rb);
                            let d = u * u.sqrt();
                            if d > 0.0 { p * c_i / d } else { 0.0 }
                        } else { p * w_t }
                    } else { p * w_t };
                    w_buf[i] = wi;
                    sw += wi;
                    t_bar += wi * ts[i];
                    p_bar += wi * ps[i];
                }
            }
        }
    }
    if sw <= f64::MIN_POSITIVE { return 0.0; }
    t_bar /= sw;
    p_bar /= sw;

    let (mut num, mut den, mut non_dec, mut non_inc, mut prev_p) = (0.0, 0.0, true, true, None::<f64>);
    for i in 0..n {
        let (wi, dt) = (w_buf[i], ts[i] - t_bar);
        num += wi * dt * (ps[i] - p_bar);
        den += wi * dt * dt;
        if wi > 0.0 {
            if let Some(pp) = prev_p {
                if ps[i] < pp { non_dec = false; }
                if ps[i] > pp { non_inc = false; }
            }
            prev_p = Some(ps[i]);
        }
    }
    if den <= f64::MIN_POSITIVE { return 0.0; }
    let mut v = (num / den) * 1_000_000.0 * (eff_span / (MIN_US as f64)).min(1.0);
    if non_dec { v = v.max(0.0); } else if non_inc { v = v.min(0.0); }
    v
}

/// Evaluates raw lossless samples directly with C1 window/capacity tapering and
/// tight-run micro-gap prominence (preserves continuous `>= 2,000 Hz` streams across hiccups).
pub(super) fn eval_raw_samples(samples: RingSlice<'_>, origin_in_window: bool) -> f64 {
    let n = samples.len();
    if n < 2 { return 0.0; }
    if n <= FAST_CAP {
        let (mut ps, mut ts, mut p_raw, mut run_n) = ([0.0f64; FAST_CAP], [0.0f64; FAST_CAP], [1.0f64; FAST_CAP], [0.0f64; FAST_CAP]);
        eval_raw_with_bufs(samples, origin_in_window, &mut ps[..n], &mut ts[..n], &mut p_raw[..n], &mut run_n[..n])
    } else if n <= MID_CAP {
        let (mut ps, mut ts, mut p_raw, mut run_n) = ([0.0f64; MID_CAP], [0.0f64; MID_CAP], [1.0f64; MID_CAP], [0.0f64; MID_CAP]);
        eval_raw_with_bufs(samples, origin_in_window, &mut ps[..n], &mut ts[..n], &mut p_raw[..n], &mut run_n[..n])
    } else {
        let (mut ps, mut ts, mut p_raw, mut run_n) = ([0.0f64; RAW_CAP], [0.0f64; RAW_CAP], [1.0f64; RAW_CAP], [0.0f64; RAW_CAP]);
        eval_raw_with_bufs(samples, origin_in_window, &mut ps[..n], &mut ts[..n], &mut p_raw[..n], &mut run_n[..n])
    }
}

fn eval_raw_with_bufs(
    samples: RingSlice<'_>,
    origin_in_window: bool,
    ps: &mut [f64],
    ts: &mut [f64],
    p_raw: &mut [f64],
    run_n: &mut [f64],
) -> f64 {
    let (buf, head, n, _base_us) = samples.raw_parts();
    let rel0 = u64::from(buf[head & RAW_MASK].rel_us);
    let rel_last = u64::from(buf[(head + n - 1) & RAW_MASK].rel_us);
    for i in 0..n {
        let s = buf[(head + i) & RAW_MASK];
        ps[i] = f64::from(s.pos);
        ts[i] = u64::from(s.rel_us).saturating_sub(rel0) as f64;
    }
    let cf = cap_full(n);
    let orig_w = if origin_in_window {
        win_w(rel_last.saturating_sub(rel0) as f64) * cap_w(0, cf)
    } else { 0.0 };
    let (mut max_w_dt, mut pref, mut pref_n, mut prior_cont) = (0.0f64, 0.0f64, 0.0f64, 0.0f64);
    for i in 0..(n - 1) {
        let dt = (ts[i + 1] - ts[i]).max(0.0);
        let age = rel_last.saturating_sub(u64::from(buf[(head + i) & RAW_MASK].rel_us)) as f64;
        let ww = win_w(age) * cap_w(i, cf);
        let w_dt = ww * dt;
        if w_dt > max_w_dt { max_w_dt = w_dt; }
        let cw = if dt <= 1_800.0 { 1.0 } else if dt >= 4_000.0 { 0.0 } else { smooth_drop(dt, 1_800.0, 4_000.0) };
        prior_cont = prior_cont.max((1.0 - cw) * pref);
        pref = cw * (w_dt + pref);
        pref_n = cw * (ww + pref_n);
        p_raw[i] = pref;
        run_n[i] = pref_n;
    }
    let has_large_gap = 1.0 - smooth_drop(max_w_dt, 1_000.0, 4_000.0);
    if has_large_gap <= 0.0 {
        return solve_lsq1(ps, ts, None, true, true, origin_in_window);
    }
    let pp_cont = (1.0 - smooth_drop(max_w_dt, 18_000.0, 28_000.0))
        * (1.0 - smooth_drop(prior_cont, 10_000.0, 16_000.0));
    p_raw[n - 1] = 1.0;
    let (mut suff, mut suff_n, mut all_one) = (0.0f64, 0.0f64, true);
    for i in (0..(n - 1)).rev() {
        let dt = (ts[i + 1] - ts[i]).max(0.0);
        let age = rel_last.saturating_sub(u64::from(buf[(head + i) & RAW_MASK].rel_us)) as f64;
        let ww = win_w(age) * cap_w(i, cf);
        let w_dt = ww * dt;
        let cw = if dt <= 1_800.0 { 1.0 } else if dt >= 4_000.0 { 0.0 } else { smooth_drop(dt, 1_800.0, 4_000.0) };
        suff = cw * (w_dt + suff);
        suff_n = cw * (ww + suff_n);
        let run_i = p_raw[i] + suff - cw * w_dt;
        let run_n_i = run_n[i] + suff_n - cw * ww;
        let c_long = 1.0 - smooth_drop(run_i, 10_000.0, 16_000.0);
        let c_post_cont = pp_cont * (1.0 - smooth_drop(run_i, 2_500.0, 5_000.0));
        let cont_i = 1.0 - (1.0 - c_long) * (1.0 - c_post_cont);
        let eff_burst = has_large_gap * (1.0 - cont_i);
        let ex_n = (1.0 - smooth_drop(run_n_i, 8.0, 16.0)) * (run_n_i - 8.0).max(0.0);
        let log_n = (1.0 + ex_n).ln();
        let eb_g = if eff_burst <= 0.0 || dt >= 4_450.0 { 0.0 } else { eff_burst * (1.0 - pt_gap_w(dt)) };
        let g_next = if eb_g <= 0.0 { 1.0 } else { (1.0 - eb_g) * (-eb_g * log_n).exp() };
        let pi = if i == 0 {
            g_next + orig_w * (1.0 - g_next)
        } else if orig_w > 0.0 && eff_burst > 0.0 && ts[i] < 4_450.0 {
            let eb_o = orig_w * eff_burst * (1.0 - pt_gap_w(ts[i]));
            g_next * (1.0 - eb_o) * (-eb_o * log_n).exp()
        } else {
            g_next
        };
        if pi < 1.0 { all_one = false; }
        p_raw[i] = pi;
    }
    solve_lsq1(ps, ts, if all_one { None } else { Some(p_raw) }, true, true, origin_in_window)
}
