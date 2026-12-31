//! Smooth O(N) Gaussian recency-weighted LSQ1 velocity estimation with
//! refresh-rate-invariant degree-(2,3) macro curvature and continuous window
//! eviction tapering.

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
/// Lossless ring-buffer capacity (128 raw samples covers up to 1,280 Hz across 100 ms).
pub(super) const RAW_CAP: usize = 128;

/// Gaussian recency scale (us) during speed transitions, ramps, pauses, and post-pause flicks.
const TAU_SHORT_US: f64 = 12_000.0;
/// Gaussian recency scale (us) during stationary steady drags (averages out jitter and 1x DPR rounding).
const TAU_STEADY_US: f64 = 38_000.0;
/// Gaussian support (us) for refresh-rate-invariant macro degree-2+3 curvature estimation.
const TAU_CURV_US: f64 = 42_000.0;
/// Curvature F-statistic scale separating steady jitter/rounding from real ramps, steps, and S-curves.
const CURV_SCALE: f64 = 0.015;
/// Fraction of an unobserved held-back lift interval attributed to the lift itself.
const LIFT_HOLD_BETA: f64 = 0.45;

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(super) struct Mark {
    pub(super) pos: f32,
    pub(super) us: u64,
}

pub(super) fn clamp_velocity(speed: f64) -> f32 {
    if !speed.is_finite() { return 0.0; }
    let limit = f64::from(DRAG.max_velocity);
    speed.clamp(-limit, limit) as f32
}

pub(super) fn speed_between(from_pos: f32, from_us: u64, to_pos: f32, to_us: u64) -> f64 {
    let span = to_us.saturating_sub(from_us);
    if span == 0 { return 0.0; }
    (f64::from(to_pos) - f64::from(from_pos)) * 1_000_000.0 / (span.max(MIN_US) as f64)
}

/// C1 cubic Hermite drop: `1.0` for `x <= lo`, `0.0` for `x >= hi`.
pub(super) fn smooth_drop(x: f64, lo: f64, hi: f64) -> f64 {
    if x <= lo { return 1.0; }
    if x >= hi { return 0.0; }
    let u = (x - lo) / (hi - lo);
    1.0 - u * u * (3.0 - 2.0 * u)
}

/// C1 window-age taper: `1.0` for `age <= 100 ms`, strictly `0.0` at `age >= 116 ms`.
pub(super) fn win_w(age_us: f64) -> f64 {
    smooth_drop(age_us, WIN_LO_US, EVICT_US as f64)
}

/// C1 interval activity weight (`0.0` for microsecond burst steps `<= 400 us`, `1.0` for `>= 900 us`).
fn step_w(dt_us: f64) -> f64 {
    1.0 - smooth_drop(dt_us, 400.0, 900.0)
}

/// C1 point prominence weight (`0.0` for tight burst starts `<= 500 us`, `1.0` for `>= 4_000 us`).
fn pt_gap_w(dt_us: f64) -> f64 {
    1.0 - smooth_drop(dt_us, 500.0, 4_000.0)
}

/// Smoothly accounts for up to one unobserved held-back frame (`hold_cap`) while
/// preserving exact velocity invariance on a steady held lift sample.
pub(super) fn held_lift(dx: f64, dt_us: u64, prior_speed: f64, hold_cap: u64) -> f64 {
    if dx == 0.0 { return 0.0; }
    let dt_eff = dt_us.max(MIN_US) as f64;
    let hold = ((hold_cap as f64) - dt_eff).max(0.0);
    let prior = if dx * prior_speed > 0.0 { prior_speed.abs() } else { 0.0 };
    let mag = (dx.abs() - (1.0 - LIFT_HOLD_BETA) * prior * hold * 1e-6).max(0.0)
        * 1_000_000.0 / (dt_eff + LIFT_HOLD_BETA * hold);
    mag.copysign(dx)
}

/// Degree-0 scale-invariant weighted orthogonal degree-(2,3) curvature signal `kappa * R^2^2`.
fn poly23_signal(xs: &[f64], ps: &[f64], cw: &[f64], dof_pts: f64) -> f64 {
    let n = xs.len();
    if n < 3 { return 0.0; }
    let sw: f64 = cw.iter().sum();
    if sw <= 0.0 { return 0.0; }
    let x_bar = cw.iter().zip(xs).map(|(&w, &x)| w * x).sum::<f64>() / sw;
    let var_x = cw.iter().zip(xs).map(|(&w, &x)| w * (x - x_bar).powi(2)).sum::<f64>() / sw;
    if var_x <= 1e-12 { return 0.0; }
    let x_rms = var_x.sqrt();

    let mut us = [0.0f64; RAW_CAP];
    for (u, &x) in us[..n].iter_mut().zip(xs) { *u = (x - x_bar) / x_rms; }
    let m3 = cw.iter().zip(&us[..n]).map(|(&w, &u)| w * u * u * u).sum::<f64>() / sw;

    let mut e2 = [0.0f64; RAW_CAP];
    let mut d2 = 0.0;
    for i in 0..n {
        let u = us[i];
        let q = u * u - 1.0 - m3 * u;
        e2[i] = q;
        d2 += cw[i] * q * q;
    }
    if d2 <= 1e-12 * sw { return 0.0; }

    let p_bar = cw.iter().zip(ps).map(|(&w, &p)| w * p).sum::<f64>() / sw;
    let p_scale = cw.iter().zip(ps)
        .filter(|&(&w, _)| w > 0.0)
        .map(|(_, &p)| (p - p_bar).abs())
        .fold(0.0f64, f64::max);
    if p_scale <= 0.0 { return 0.0; }

    let mut dps = [0.0f64; RAW_CAP];
    let (mut c1, mut c2_num) = (0.0, 0.0);
    for i in 0..n {
        let dp = (ps[i] - p_bar) / p_scale;
        dps[i] = dp;
        c1 += cw[i] * us[i] * dp;
        c2_num += cw[i] * e2[i] * dp;
    }
    c1 /= sw;
    let c2 = c2_num / d2;
    let rss1: f64 = (0..n).map(|i| { let r = dps[i] - c1 * us[i]; cw[i] * r * r }).sum();
    let mut e_curv = c2 * c2 * d2;

    if n >= 4 {
        let a1 = (0..n).map(|i| cw[i] * us[i].powi(4)).sum::<f64>() / sw;
        let a2 = (0..n).map(|i| cw[i] * us[i].powi(3) * e2[i]).sum::<f64>() / d2;
        let (mut d3, mut c3_num, mut max_w) = (0.0, 0.0, 0.0f64);
        for i in 0..n {
            let u = us[i];
            let q3 = u * u * u - m3 - a1 * u - a2 * e2[i];
            d3 += cw[i] * q3 * q3;
            c3_num += cw[i] * q3 * dps[i];
            max_w = max_w.max(cw[i]);
        }
        if d3 > 1e-12 * sw && max_w > 0.0 {
            let c3 = c3_num / d3;
            let neff = sw / max_w;
            let dof_w = 1.0 - smooth_drop(dof_pts, 4.0, 5.0);
            let w3 = dof_w * (0.65 * (1.0 - smooth_drop(neff, 2.0, 2.65))
                + 0.35 * (1.0 - smooth_drop(neff, 3.0, 4.2)));
            e_curv += w3 * c3 * c3 * d3;
        }
    }

    let r2 = if rss1 > 0.0 { (e_curv / rss1).min(1.0) } else { 0.0 };
    let amp23 = (e_curv / sw).sqrt();
    let denom = c1.abs() + amp23;
    let kappa = if denom > 0.0 { amp23 / denom } else { 0.0 };
    kappa * r2 * r2
}

/// Evaluates the C1-continuous pause, elongated-deceleration, and initial-dwell
/// stay factor (`0..=1`) directly over raw intervals without discrete point sets.
fn compute_pause_stay(ps: &[f64], ts: &[f64], ww: &[f64], origin_in_window: bool) -> f64 {
    let n = ts.len();
    if n < 3 { return 1.0; }
    let m = n - 1;
    let t_ref = ts[n - 1];
    let (mut dts, mut dps, mut sws) = ([0.0f64; RAW_CAP], [0.0f64; RAW_CAP], [0.0f64; RAW_CAP]);
    for k in 0..m {
        dts[k] = ts[k + 1] - ts[k];
        dps[k] = (ps[k + 1] - ps[k]).abs();
        sws[k] = step_w(dts[k]);
    }
    let mut pause_stay = 1.0f64;

    // 1. Final-step elongation & deceleration guard (exact complement of Loop 2 across 3..5 ms).
    for k in 1..m {
        let is_last = smooth_drop(t_ref - ts[k + 1], 3_000.0, 5_000.0) * sws[k] * ww[k];
        if is_last <= 0.0 { continue; }
        let (mut w_sum, mut dt_sum, mut dp_sum) = (0.0, 0.0, 0.0);
        for j in 0..k {
            let wj = sws[j] * ww[j] * (1.0 - smooth_drop(t_ref - ts[j + 1], 500.0, 2_000.0));
            w_sum += wj;
            dt_sum += wj * dts[j];
            dp_sum += wj * dps[j];
        }
        if w_sum <= 0.0 { continue; }
        let prev_ok = 1.0 - smooth_drop(w_sum, 0.5, 1.0);
        let avg_prev = (dt_sum / w_sum).max(MIN_US as f64);
        let avg_dp = dp_sum / w_sum;
        let ratio = dts[k] / avg_prev;
        let dp_min = dps[k] + sws[k - 1] * ww[k - 1] * (dps[k - 1] - dps[k]).min(0.0);
        let mut decel_w = if avg_dp > 0.0 { smooth_drop(dp_min / avg_dp, 0.55, 0.85) } else { 1.0 };
        if dts[k] > 0.0 && dt_sum > 0.0 {
            let two_step = (ts[k + 1] - ts[k - 1]) / (2.0 * avg_prev);
            let stretch_w = (1.0 - smooth_drop(two_step, 1.35, 1.55)) * (1.0 - smooth_drop(w_sum, 1.2, 1.8));
            let avg_v = dp_sum / dt_sum;
            let v_last = dps[k] / dts[k];
            let v_drop = if avg_v > 0.0 { smooth_drop(v_last / avg_v, 0.38, 0.50) } else { 1.0 };
            decel_w = decel_w.max(stretch_w * v_drop);
        }
        let soft = 1.0 - decel_w * (1.0 - smooth_drop(ratio, 1.55, 1.95));
        let eff = soft.min(smooth_drop(ratio, 2.30, 2.80));
        pause_stay = pause_stay.min(1.0 - is_last * prev_ok * (1.0 - eff));
    }

    // 2. Interior pause & initial touch-down dwell guard (O(N) via suffix sums).
    let mut suf_sw = [0.0f64; RAW_CAP];
    for k in (0..m).rev() {
        suf_sw[k] = suf_sw[k + 1] + sws[k];
    }
    for i in 0..(m - 1) {
        let gi_w = sws[i] * ww[i];
        if gi_w <= 0.0 { continue; }
        let after_dt = t_ref - ts[i + 1];
        if after_dt <= 0.0 { continue; }
        let n_after = suf_sw[i + 1];
        if n_after <= 0.0 { continue; }
        let valid = (1.0 - smooth_drop(after_dt, 3_000.0, 5_000.0))
            * gi_w
            * (1.0 - smooth_drop(n_after, 0.3, 0.8));
        if valid <= 0.0 { continue; }
        let after_rate = after_dt / n_after.max(1.0);
        let jump = dts[i] / after_rate;
        pause_stay = pause_stay.min(1.0 - valid * (1.0 - smooth_drop(jump, 4.8, 6.2)));
        if i == 0 && origin_in_window {
            let mean_r: f64 = (1..m).map(|j| sws[j] * dts[j]).sum::<f64>() / n_after;
            let unif_w = if mean_r > 0.0 {
                let var_r: f64 = (1..m).map(|j| sws[j] * (dts[j] - mean_r).powi(2)).sum::<f64>() / n_after;
                smooth_drop(var_r.max(0.0).sqrt() / mean_r, 0.12, 0.25)
            } else {
                1.0
            };
            let t_long = 1.0 - smooth_drop(after_dt, 22_000.0, 32_000.0);
            let short_w = smooth_drop(after_dt, 36_000.0, 48_000.0);
            let jump_drop = smooth_drop(jump, 1.50 + 0.85 * t_long, 1.95 + 0.85 * t_long);
            pause_stay = pause_stay.min(1.0 - valid * unif_w * short_w * (1.0 - jump_drop));
        }
    }
    pause_stay
}

/// Evaluates release velocity in O(N) using centered Gaussian recency-weighted LSQ1
/// (algebraically identical to non-negatively weighted pairwise secants).
pub(super) fn solve_lsq1(
    ps: &[f64],
    ts: &[f64],
    idxs: &[f64],
    p_raw: &[f64],
    apply_win_w: bool,
    origin_in_window: bool,
) -> f64 {
    let n = ps.len();
    if n < 2 { return 0.0; }
    let t_ref = ts[n - 1];
    let span = t_ref - ts[0];
    if span <= 0.0 { return 0.0; }
    if n == 2 {
        return (ps[1] - ps[0]) * 1_000_000.0 / span.max(MIN_US as f64);
    }

    let (mut ww, mut cw) = ([1.0f64; RAW_CAP], [0.0f64; RAW_CAP]);
    let (mut eff_span, mut dof_pts) = (0.0f64, 0.0f64);
    for i in 0..n {
        let age = t_ref - ts[i];
        let w = if apply_win_w { win_w(age) } else { 1.0 };
        ww[i] = w;
        eff_span = eff_span.max(w * age);
        let a = age / TAU_CURV_US;
        cw[i] = p_raw[i] * w * (-(a * a)).exp();
        dof_pts += p_raw[i] * w;
    }
    if eff_span <= 0.0 { return 0.0; }

    let sig = poly23_signal(ts, ps, &cw[..n], dof_pts)
        .min(poly23_signal(idxs, ps, &cw[..n], dof_pts));
    let pause_stay = compute_pause_stay(ps, ts, &ww[..n], origin_in_window);
    let steady = (-((sig / CURV_SCALE).powi(2))).exp() * pause_stay;
    let high_curv = 1.0 - smooth_drop(sig, 0.08, 0.14);
    let short_span = smooth_drop(eff_span, 18_000.0, 26_000.0);
    let tau_lo = TAU_SHORT_US - 5_000.0 * high_curv * short_span;
    let tau = tau_lo + (TAU_STEADY_US - tau_lo) * steady;

    let (mut wt, mut is_base) = ([0.0f64; RAW_CAP], [false; RAW_CAP]);
    let mut has_sub = false;
    for i in 0..n {
        let age = t_ref - ts[i];
        let a = age / tau;
        wt[i] = (-(a * a)).exp();
        let base = (p_raw[i] >= 1.0 || age >= 6_000.0) && ww[i] > 0.0;
        is_base[i] = base;
        if !base && p_raw[i] > 0.0 && ww[i] > 0.0 { has_sub = true; }
    }

    // O(N) harmonic tail calibration so sub-points fading in during the final 4 ms
    // after a pause ramp smoothly instead of spiking in 1 us.
    let (mut den_full, mut swb, mut tb, mut vb) = (0.0, 0.0, 0.0, 0.0);
    if has_sub {
        let mut wb = [0.0f64; RAW_CAP];
        for i in 0..n {
            if is_base[i] {
                let w = p_raw[i] * ww[i] * wt[i];
                wb[i] = w;
                swb += w;
                tb += w * ts[i];
            }
        }
        if swb > 0.0 {
            tb /= swb;
            for i in 0..n {
                if wb[i] > 0.0 { vb += wb[i] * (ts[i] - tb).powi(2); }
            }
            den_full = swb * vb;
        }
    }

    let mut ws = [0.0f64; RAW_CAP];
    let mut sw = 0.0;
    for i in 0..n {
        let w_t = ww[i] * wt[i];
        let p = p_raw[i];
        let wi = if !is_base[i] && p > 0.0 && p < 1.0 && den_full > 0.0 {
            let s_i = vb + swb * (tb - ts[i]).powi(2);
            if s_i > 0.0 {
                let c_i = (den_full / s_i).min(w_t);
                let denom = (1.0 - p) * w_t + p * c_i;
                let w_harm = if denom > 0.0 { w_t * p * c_i / denom } else { 0.0 };
                let fade = smooth_drop(t_ref - ts[i], 4_000.0, 6_000.0);
                p * w_t + fade * (w_harm - p * w_t)
            } else {
                p * w_t
            }
        } else {
            p * w_t
        };
        ws[i] = wi;
        sw += wi;
    }
    if sw <= f64::MIN_POSITIVE { return 0.0; }

    let (mut t_bar, mut p_bar) = (0.0, 0.0);
    for i in 0..n {
        t_bar += ws[i] * ts[i];
        p_bar += ws[i] * ps[i];
    }
    t_bar /= sw;
    p_bar /= sw;

    let (mut num, mut den) = (0.0, 0.0);
    for i in 0..n {
        let dt = ts[i] - t_bar;
        num += ws[i] * dt * (ps[i] - p_bar);
        den += ws[i] * dt * dt;
    }
    if den <= f64::MIN_POSITIVE { return 0.0; }

    let mut v = (num / den) * 1_000_000.0 * (eff_span / (MIN_US as f64)).min(1.0);
    let (mut non_dec, mut non_inc, mut prev_p) = (true, true, None::<f64>);
    for i in 0..n {
        if ws[i] > 0.0 {
            if let Some(pp) = prev_p {
                if ps[i] < pp { non_dec = false; }
                if ps[i] > pp { non_inc = false; }
            }
            prev_p = Some(ps[i]);
        }
    }
    if non_dec { v = v.max(0.0); } else if non_inc { v = v.min(0.0); }
    v
}

/// Evaluates raw lossless samples directly with C1 window tapering and micro-gap weighting.
pub(super) fn eval_raw_samples(samples: &[Mark], origin_in_window: bool) -> f64 {
    let n = samples.len();
    if n < 2 { return 0.0; }
    let t0 = samples[0].us;
    let t_ref = samples[n - 1].us;
    let (mut ps, mut ts, mut idxs, mut p_raw) = (
        [0.0f64; RAW_CAP], [0.0f64; RAW_CAP], [0.0f64; RAW_CAP], [1.0f64; RAW_CAP],
    );
    for (i, s) in samples.iter().enumerate() {
        ps[i] = f64::from(s.pos);
        ts[i] = s.us.saturating_sub(t0) as f64;
        idxs[i] = i as f64;
    }
    let mut max_w_dt = 0.0f64;
    for i in 0..(n - 1) {
        let w = win_w(t_ref.saturating_sub(samples[i].us) as f64);
        max_w_dt = max_w_dt.max(w * (ts[i + 1] - ts[i]));
    }
    let burst_env = 1.0 - smooth_drop(max_w_dt, 500.0, 900.0);
    let orig_w = if origin_in_window { win_w(t_ref.saturating_sub(t0) as f64) } else { 0.0 };
    for i in 0..(n - 1) {
        let g_next = 1.0 - burst_env * (1.0 - pt_gap_w(ts[i + 1] - ts[i]));
        p_raw[i] = if i == 0 {
            g_next + orig_w * (1.0 - g_next)
        } else {
            g_next * (1.0 - orig_w * burst_env * (1.0 - pt_gap_w(ts[i] - ts[0])))
        };
    }
    solve_lsq1(&ps[..n], &ts[..n], &idxs[..n], &p_raw[..n], true, origin_in_window)
}
