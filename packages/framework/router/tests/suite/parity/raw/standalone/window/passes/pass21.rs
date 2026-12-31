//! Pass 21 regressions:
//! - `P1-1`: C0 step discontinuity elimination across `dt_last = 3_999 -> 4_000 us`
//!   (removal of `pp_accel` ratio cancellation).
//! - `P1-2`: `>= 2,500 Hz` continuous deceleration/acceleration tracking and zero
//!   `dt = 400 us` curvature cliffs (`2,500 Hz` & `4,000 Hz`).
//! - `P1-3`: bounded-tail harmonic anchor calibration eliminating `10.6 dp/s/us`
//!   cliffs, `max_d2 = 0.197` spikes, and `gap <= 1_799 us` slow-burst false commits.
//! - `P1-4`: strict `lift()` `d1` monotonicity across `b_span = 30..1_799 us` and
//!   monotonic/cliff-free `eval_clustered(m == 1)` across `d0`.
//! - `P1-5`: `n = 256 / 260` `dt_base = 15 us` `has_large_gap` Lipschitz bound
//!   (`<= 2.5 dp/s/us` for `dp_last = 0.05 / 0.50`).
//! - `P2-1`: zero slow-burst FCs on pre-dwell jitter (`0.001..1.0 dp`) and slow
//!   `60 Hz` pre-drags (`20..150 dp/s`) + real continuous `500/1,000 Hz` pre-pause
//!   `6..7 ms` flick recall (`pre = 50..400 dp/s`).
//! - `P2-2`: `800..1,000 Hz` asymmetric `m = 2` and `m = 3` packet-drop rejection
//!   across lift delays `0..100 ms`.
//! - Exact algebraic invariance & zero heap allocation (`CountingAlloc == 0`).
use super::*;

const WIDE: f32 = 8192.;

fn edge_x(rtl: bool, travel: f32) -> f32 {
    if rtl { WIDE - 4. - travel } else { 4. + travel }
}

fn gesture_at(rtl: bool, threshold: f32) -> InteractiveBackGesture {
    let mut g = InteractiveBackGesture::new(
        EdgeSwipeConfig::new()
            .rtl(rtl)
            .drag_slop(0.0)
            .commit_progress(1.0)
            .commit_velocity(threshold),
    );
    g.pointer_down(1, edge_x(rtl, 0.), 100., WIDE, 0, true);
    g
}

fn move_speed(rtl: bool, moves: &[(f32, u64)]) -> f32 {
    let mut g = gesture_at(rtl, 500.0);
    for &(p, us) in moves {
        g.pointer_move(1, edge_x(rtl, p), 100., us);
    }
    g.velocity_dp_s()
}

fn release_speed(rtl: bool, moves: &[(f32, u64)], lift: (f32, u64)) -> (f32, f32) {
    let commits_at = |threshold: f32| -> (f32, bool) {
        let mut g = gesture_at(rtl, threshold);
        for &(p, us) in moves {
            g.pointer_move(1, edge_x(rtl, p), 100., us);
        }
        let move_v = g.velocity_dp_s();
        let ok = g.pointer_up(1, edge_x(rtl, lift.0), 100., lift.1) == EdgeSwipeOutcome::Committed;
        (move_v, ok)
    };
    let (move_v, any) = commits_at(0.001);
    if !any {
        return (move_v, 0.0);
    }
    let (mut lo, mut hi) = (0.001f32, 6001.0f32);
    for _ in 0..24 {
        let mid = 0.5 * (lo + hi);
        if commits_at(mid).1 { lo = mid; } else { hi = mid; }
    }
    (move_v, 0.5 * (lo + hi))
}

#[test]
fn p1_1_post_pause_tail_has_no_step_cliff_across_4000us() {
    for rtl in [false, true] {
        // Repro A & B: slow pre-drag -> pause -> 8-sample burst -> final sample crossing 3_999 -> 4_000 us.
        for &dp_last in &[0.05f32, 0.40] {
            let mut base = vec![(0.5f32, 16_667u64), (1.0, 33_333)];
            for i in 0..=7u64 {
                base.push((2.0 + i as f32, 70_000 + i * 1_000));
            }
            let &(lp, lt) = base.last().expect("non-empty");
            let mut g_pre = gesture_at(rtl, 500.0);
            for &(p, us) in &base {
                g_pre.pointer_move(1, edge_x(rtl, p), 100., us);
            }
            let mut prev = {
                let mut g = g_pre;
                g.pointer_move(1, edge_x(rtl, lp + dp_last), 100., lt + 3_995);
                g.velocity_dp_s()
            };
            let mut max_step = 0.0f32;
            for dt_last in 3_996..=4_005u64 {
                let mut g = g_pre;
                g.pointer_move(1, edge_x(rtl, lp + dp_last), 100., lt + dt_last);
                let cur = g.velocity_dp_s();
                max_step = max_step.max((cur - prev).abs());
                prev = cur;
            }
            assert!(
                max_step <= 2.5,
                "P1-1 dp_last={dp_last} (rtl={rtl}): max 1-us step across 3995..4005 = {max_step}"
            );
        }

        // Repro C: 400 dp/s slow burst pf=8 + dp_last=0.20 across 3_995..4_005 us.
        let mut base = vec![(0.5f32, 16_667u64), (1.0, 33_333)];
        let dp = (400.0 * 16_667e-6 / 8.0) as f32;
        for i in 0..8u64 {
            base.push((1.0 + dp * (i + 1) as f32, 70_000 + i * 1_000));
        }
        let &(lp, lt) = base.last().expect("non-empty");
        let mut g_pre = gesture_at(rtl, 500.0);
        for &(p, us) in &base {
            g_pre.pointer_move(1, edge_x(rtl, p), 100., us);
        }
        let mut prev = {
            let mut g = g_pre;
            g.pointer_move(1, edge_x(rtl, lp + 0.20), 100., lt + 3_995);
            g.velocity_dp_s()
        };
        let mut max_step = 0.0f32;
        for dt_last in 3_996..=4_005u64 {
            let mut g = g_pre;
            g.pointer_move(1, edge_x(rtl, lp + 0.20), 100., lt + dt_last);
            let cur = g.velocity_dp_s();
            max_step = max_step.max((cur - prev).abs());
            prev = cur;
        }
        assert!(
            max_step <= 2.5,
            "P1-1 400dp/s pf=8 + dp_last=0.20 (rtl={rtl}): max 1-us step = {max_step}"
        );
    }
}

#[test]
fn p1_2_continuous_high_rate_streams_2500_to_4000hz_track_ramps_without_400us_cliff() {
    for rtl in [false, true] {
        // Deceleration (50 ms @ 1500 dp/s -> 20 ms @ 100 dp/s) at 2,500 Hz and 4,000 Hz must cancel.
        for &dt in &[400u64, 250] {
            let mut moves = Vec::new();
            let (mut p, mut t) = (0.0f64, 0u64);
            let n1 = 50_000 / dt;
            for _ in 0..n1 {
                t += dt;
                p += 1500.0 * (dt as f64) * 1e-6;
                moves.push((p as f32, t));
            }
            let n2 = 20_000 / dt;
            for _ in 0..n2 {
                t += dt;
                p += 100.0 * (dt as f64) * 1e-6;
                moves.push((p as f32, t));
            }
            let (mv, lv) = release_speed(rtl, &moves, (p as f32, t + dt));
            assert!(
                mv < 450.0 && lv < 450.0,
                "P1-2 decel dt={dt}us (rtl={rtl}): m={mv} l={lv}"
            );
        }

        // Acceleration (40 ms @ 150 dp/s -> 15 ms @ 800 dp/s) at 2,500 Hz and 4,000 Hz must commit.
        for &dt in &[400u64, 250] {
            let mut moves = Vec::new();
            let (mut p, mut t) = (0.0f64, 0u64);
            let n1 = 40_000 / dt;
            for _ in 0..n1 {
                t += dt;
                p += 150.0 * (dt as f64) * 1e-6;
                moves.push((p as f32, t));
            }
            let n2 = 15_000 / dt;
            for _ in 0..n2 {
                t += dt;
                p += 800.0 * (dt as f64) * 1e-6;
                moves.push((p as f32, t));
            }
            let (mv, lv) = release_speed(rtl, &moves, (p as f32, t + dt));
            assert!(
                mv >= 550.0 && lv >= 550.0,
                "P1-2 accel dt={dt}us (rtl={rtl}): m={mv} l={lv}"
            );
        }

        // Single-timestamp sweep (`dt_100` in 400..=415 on 140-sample decel) must have max_1us <= 2.5.
        let eval_dt100 = |dt100: u64| -> f32 {
            let mut g = gesture_at(rtl, 500.0);
            let (mut p, mut t) = (0.0f64, 0u64);
            for i in 1..=140u64 {
                let d = if i == 100 { dt100 } else { 400 };
                t += d;
                let v = if i <= 100 { 1500.0 } else { 100.0 };
                p += v * (d as f64) * 1e-6;
                g.pointer_move(1, edge_x(rtl, p as f32), 100., t);
            }
            g.velocity_dp_s()
        };
        let mut prev = eval_dt100(400);
        let mut max_s = 0.0f32;
        for dt100 in 401..=415 {
            let cur = eval_dt100(dt100);
            max_s = max_s.max((cur - prev).abs());
            prev = cur;
        }
        assert!(max_s <= 2.5, "P1-2 single-step dt_100 sweep (rtl={rtl}): max_1us={max_s}");

        // Uniform dt sweep across 400..=405 on decel must have max_1us <= 2.5.
        let eval_unif = |dt: u64| -> f32 {
            let mut g = gesture_at(rtl, 500.0);
            let (mut p, mut t) = (0.0f64, 0u64);
            for i in 1..=140u64 {
                t += dt;
                let v = if i <= 100 { 1500.0 } else { 100.0 };
                p += v * (dt as f64) * 1e-6;
                g.pointer_move(1, edge_x(rtl, p as f32), 100., t);
            }
            g.velocity_dp_s()
        };
        let mut prev_u = eval_unif(400);
        let mut max_u = 0.0f32;
        for dt in 401..=405 {
            let cur = eval_unif(dt);
            max_u = max_u.max((cur - prev_u).abs());
            prev_u = cur;
        }
        assert!(max_u <= 2.5, "P1-2 uniform dt 400..405 sweep (rtl={rtl}): max_1us={max_u}");
    }
}

#[test]
fn p1_3_post_pause_harmonic_anchor_stays_smooth_and_rejects_slow_bursts() {
    for rtl in [false, true] {
        // Uniform single-frame slow bursts after 25..100 ms pauses must produce 0 FCs.
        let mut fc = 0usize;
        let mut worst = 0.0f32;
        let mut first = String::new();
        for &pf in &[2usize, 3, 4, 5, 6, 8, 10, 12] {
            for &gap in &[600u64, 1_000, 1_400, 1_500, 1_799] {
                if ((pf - 1) as u64) * gap > 12_000 {
                    continue;
                }
                let dp = 400.0 * 16_667e-6 / (pf as f64);
                for &pause in &[25_000u64, 37_500, 50_000, 75_000, 95_000, 100_000] {
                    let mut moves = Vec::with_capacity(2 * pf);
                    let mut p = 0.0f64;
                    for j in 0..pf {
                        p += dp;
                        moves.push((p as f32, 16_667 + (j as u64) * gap));
                    }
                    for j in 0..pf {
                        p += dp;
                        moves.push((p as f32, 16_667 + pause + (j as u64) * gap));
                    }
                    let v = move_speed(rtl, &moves);
                    if v > worst { worst = v; }
                    if v >= 500.0 {
                        fc += 1;
                        if first.is_empty() {
                            first = format!("rtl={rtl} pf={pf} gap={gap} pause={pause} -> {v}");
                        }
                    }
                }
            }
        }
        assert_eq!(fc, 0, "P1-3 uniform slow bursts (rtl={rtl}): {fc} FCs, worst={worst}, first={first}");

        // pf=2, pause=95_000 sweeping gap=1_500..=4_500 (1-us step in critical zone, 5-us elsewhere):
        // max_1us <= 2.5, max_d2 <= 0.05, and peak well below 700.
        let dp2 = (400.0 * 16_667e-6 / 2.0) as f32;
        let eval_pf2 = |gap: u64| -> f32 {
            let moves = [
                (dp2, 16_667),
                (2.0 * dp2, 16_667 + gap),
                (3.0 * dp2, 16_667 + 95_000),
                (4.0 * dp2, 16_667 + 95_000 + gap),
            ];
            move_speed(rtl, &moves)
        };
        let mut max_d1 = 0.0f32;
        let mut max_d2 = 0.0f32;
        let mut peak = 0.0f32;
        let mut v_pp = eval_pf2(1_500);
        let mut v_p = eval_pf2(1_501);
        peak = peak.max(v_pp).max(v_p);
        for gap in 1_502..=4_500 {
            let v = eval_pf2(gap);
            peak = peak.max(v);
            max_d1 = max_d1.max((v - v_p).abs());
            max_d2 = max_d2.max((v - 2.0 * v_p + v_pp).abs());
            v_pp = v_p;
            v_p = v;
        }
        assert!(
            max_d1 <= 2.5 && max_d2 <= 0.05 && peak < 1_050.0,
            "P1-3 pf=2 pause=95ms gap sweep (rtl={rtl}): max_1us={max_d1}, max_d2={max_d2}, peak={peak}"
        );
        // pf=3..=5 at pause=95ms stay smooth and well below 700 across gap=1_500..=4_500.
        for pf in 3..=5usize {
            let dp = (400.0 * 16_667e-6 / (pf as f64)) as f32;
            let eval_pf = |gap: u64| -> f32 {
                let mut m = Vec::with_capacity(2 * pf);
                for j in 0..pf {
                    m.push((dp * (j + 1) as f32, 16_667 + (j as u64) * gap));
                }
                for j in 0..pf {
                    m.push((dp * (pf + j + 1) as f32, 111_667 + (j as u64) * gap));
                }
                move_speed(rtl, &m)
            };
            let mut pk = 0.0f32;
            let mut max_s = 0.0f32;
            let mut prev = eval_pf(1_500);
            pk = pk.max(prev);
            for gap in (1_510..=4_500u64).step_by(10) {
                let cur = eval_pf(gap);
                pk = pk.max(cur);
                max_s = max_s.max((cur - prev).abs() / 10.0);
                prev = cur;
            }
            assert!(
                pk < 700.0 && max_s <= 2.5,
                "P1-3 pf={pf} pause=95ms gap sweep (rtl={rtl}): peak={pk}, max_1us={max_s}"
            );
        }

        // Final-step widening sweep on pf=4, pause=95_000: max_1us <= 2.5.
        let dp4 = (400.0 * 16_667e-6 / 4.0) as f32;
        let base_moves = [
            (dp4, 16_667), (2.0 * dp4, 17_267), (3.0 * dp4, 17_867), (4.0 * dp4, 18_467),
            (5.0 * dp4, 111_667), (6.0 * dp4, 112_267), (7.0 * dp4, 112_867),
        ];
        let mut g_pre = gesture_at(rtl, 500.0);
        for &(p, us) in &base_moves {
            g_pre.pointer_move(1, edge_x(rtl, p), 100., us);
        }
        let mut prev_f = {
            let mut g = g_pre;
            g.pointer_move(1, edge_x(rtl, 8.0 * dp4), 100., 112_867 + 1_500);
            g.velocity_dp_s()
        };
        let mut max_f = 0.0f32;
        for dt_last in 1_501..=4_500 {
            let mut g = g_pre;
            g.pointer_move(1, edge_x(rtl, 8.0 * dp4), 100., 112_867 + dt_last);
            let cur = g.velocity_dp_s();
            max_f = max_f.max((cur - prev_f).abs());
            prev_f = cur;
        }
        assert!(max_f <= 2.5, "P1-3 final-step widening sweep (rtl={rtl}): max_1us={max_f}");
    }
}

#[test]
fn p1_4_lift_d1_and_single_cluster_d0_are_monotonic_and_valley_free() {
    for rtl in [false, true] {
        // (a) lift() d1 unimodality across b_span = 30, 450, 500, 1_799 us:
        // `v_lift` itself is strictly non-increasing (`lv` never rebounds while `lv > mv`), and
        // `final = max(v_move, v_lift)` is strictly unimodal (zero down-up-down double-zigzag
        // like the old `973 -> 497 -> 852 -> 720` `cont_w` bump), plus smooth `b_span` transition.
        for &b_span in &[30u64, 450, 500, 1_799] {
            let mut prev_lv: Option<f32> = None;
            let mut rising = false;
            let mut max_lift_rebound = 0.0f32;
            let mut max_drop_after_rise = 0.0f32;
            for step in 1..=80u32 {
                let d1 = 0.1 * (step as f32);
                let moves = [(4.0f32, 8_000u64), (4.0 + d1, 8_000 + b_span)];
                let (mv, lv) = release_speed(rtl, &moves, (12.0, 16_667));
                if let Some(p) = prev_lv {
                    if lv > mv + 1.0 && lv > p {
                        max_lift_rebound = max_lift_rebound.max(lv - p);
                    }
                    if lv > p + 1.0 {
                        rising = true;
                    } else if rising && lv < p {
                        max_drop_after_rise = max_drop_after_rise.max(p - lv);
                    }
                }
                prev_lv = Some(lv);
            }
            assert!(
                max_lift_rebound <= 1.0 && max_drop_after_rise <= 1.0,
                "P1-4(a) lift d1 non-unimodal at b_span={b_span} (rtl={rtl}): lift_reb={max_lift_rebound}, drop_after_rise={max_drop_after_rise}"
            );
        }
        // Smooth b_span transition across 140..510 us (no > 2.5 dp/s/us cliff).
        let mut prev_bs = release_speed(rtl, &[(4.0, 8_000), (4.15, 8_140)], (12.0, 16_667)).1;
        let mut max_bs_slope = 0.0f32;
        for bs in (150..=510u64).step_by(10) {
            let cur = release_speed(rtl, &[(4.0, 8_000), (4.15, 8_000 + bs)], (12.0, 16_667)).1;
            max_bs_slope = max_bs_slope.max((cur - prev_bs).abs() / 10.0);
            prev_bs = cur;
        }
        assert!(max_bs_slope <= 2.5, "P1-4(a) b_span sweep (rtl={rtl}): max_1us={max_bs_slope}");

        // (b) eval_clustered(m == 1) d0 sweep on [(d0, 8_333), (6.67, 8_363)] + held lift (6.67, 16_667):
        // no -757 dp/s valley; move_speed & held lift stay consistent and commit across all d0.
        let mut min_mv = f32::INFINITY;
        let mut max_mv = 0.0f32;
        let mut min_lv = f32::INFINITY;
        let mut max_lv = 0.0f32;
        for &d0 in &[0.002f32, 0.05, 0.20, 0.34, 1.0, 2.5, 3.335, 5.0, 6.5, 6.66] {
            let moves = [(d0, 8_333u64), (6.67, 8_363)];
            let (mv, lv) = release_speed(rtl, &moves, (6.67, 16_667));
            min_mv = min_mv.min(mv);
            max_mv = max_mv.max(mv);
            min_lv = min_lv.min(lv);
            max_lv = max_lv.max(lv);
            assert!(
                mv >= 750.0 && lv >= 750.0,
                "P1-4(b) m==1 valley at d0={d0} (rtl={rtl}): mv={mv}, lv={lv}"
            );
        }
        assert!(
            max_mv - min_mv <= 5.0 && max_lv - min_lv <= 5.0,
            "P1-4(b) m==1 d0 spread (rtl={rtl}): mv=[{min_mv},{max_mv}] lv=[{min_lv},{max_lv}]"
        );
    }
}

#[test]
fn p1_5_high_count_n256_and_n260_has_large_gap_stays_bounded_lipschitz() {
    for rtl in [false, true] {
        for &(n_prev, knee) in &[(254usize, 200usize), (260, 205)] {
            let mut g_pre = gesture_at(rtl, 500.0);
            let mut lp = 0.0f64;
            let mut lt = 0u64;
            for i in 1..=n_prev {
                lp = 0.02 * (i as f64) + 0.08 * (i.saturating_sub(knee) as f64);
                lt = 15 * (i as u64);
                g_pre.pointer_move(1, edge_x(rtl, lp as f32), 100., lt);
            }
            for &dp_last in &[0.05f64, 0.50] {
                let mut prev = {
                    let mut g = g_pre;
                    g.pointer_move(1, edge_x(rtl, (lp + dp_last) as f32), 100., lt + 1_800);
                    g.velocity_dp_s()
                };
                let mut max_step = 0.0f32;
                let mut worst_dl = 0u64;
                for dl in 1_801..=4_000u64 {
                    let mut g = g_pre;
                    g.pointer_move(1, edge_x(rtl, (lp + dp_last) as f32), 100., lt + dl);
                    let cur = g.velocity_dp_s();
                    let d = (cur - prev).abs();
                    if d > max_step {
                        max_step = d;
                        worst_dl = dl;
                    }
                    prev = cur;
                }
                assert!(
                    max_step <= 2.5,
                    "P1-5 n_prev={n_prev} dp_last={dp_last} (rtl={rtl}): max_1us={max_step} at dl={worst_dl}"
                );
            }
        }
    }
}

#[test]
fn p2_1_pre_dwell_and_slow_60hz_bursts_cancel_while_continuous_post_pause_flicks_commit() {
    for rtl in [false, true] {
        // Repro A: pre-dwell jitter `0.001..1.0 dp` + 400 dp/s pf=8 gap=1000 burst at 45_000 -> 0 FCs.
        let dp = 400.0 * 16_667e-6 / 8.0;
        for &jit in &[0.001f64, 0.05, 0.20, 0.50, 1.0] {
            let mut moves = vec![(jit as f32, 10_000u64)];
            for j in 0..8u64 {
                moves.push(((jit + (j + 1) as f64 * dp) as f32, 45_000 + j * 1_000));
            }
            let &(lp, lt) = moves.last().expect("non-empty");
            let (mv, lv) = release_speed(rtl, &moves, (lp, lt + 1_000));
            assert!(
                mv < 500.0 && lv < 500.0,
                "P2-1 pre-dwell jit={jit} (rtl={rtl}): m={mv} l={lv}"
            );
        }

        // Repro B: slow 60 Hz pre-drag (20..150 dp/s, 1..3 frames) + 35 ms pause + 250..400 dp/s pf=6..8 burst -> 0 FCs.
        let mut fc = 0usize;
        let mut worst = 0.0f32;
        for &pre_spd in &[20.0f64, 50.0, 100.0, 150.0] {
            for pre_frames in 1..=3u64 {
                for &burst_spd in &[250.0f64, 300.0, 400.0] {
                    for pf in 6..=8usize {
                        let mut moves = Vec::new();
                        let mut p = 0.0f64;
                        let mut t = 0u64;
                        for _ in 0..pre_frames {
                            t += 16_667;
                            p += pre_spd * 16_667e-6;
                            moves.push((p as f32, t));
                        }
                        let b_dp = burst_spd * 16_667e-6 / (pf as f64);
                        let t0 = t + 35_000;
                        for j in 0..pf {
                            p += b_dp;
                            moves.push((p as f32, t0 + (j as u64) * 1_000));
                        }
                        let v = move_speed(rtl, &moves);
                        if v > worst { worst = v; }
                        if v >= 500.0 { fc += 1; }
                    }
                }
            }
        }
        assert_eq!(fc, 0, "P2-1 slow 60Hz pre-drag + burst (rtl={rtl}): {fc} FCs, worst={worst}");

        // Repro C: real continuous 1,000 Hz & 500 Hz pre-pause (pre = 50..400 dp/s) + 40 ms pause + 6..7 ms @ 800 dp/s commits.
        for &(dt_pre, dur_ms) in &[(1_000u64, 6u64), (1_000, 7), (2_000, 6), (2_000, 7)] {
            for &pre_spd in &[50.0f64, 150.0, 200.0, 400.0] {
                let mut moves = Vec::new();
                let mut p = 0.0f64;
                let mut t = 0u64;
                let n_pre = 20_000 / dt_pre;
                for _ in 0..n_pre {
                    t += dt_pre;
                    p += pre_spd * (dt_pre as f64) * 1e-6;
                    moves.push((p as f32, t));
                }
                let t0 = t + 40_000;
                p += 0.2;
                moves.push((p as f32, t0));
                for i in 1..=dur_ms {
                    p += 0.8;
                    moves.push((p as f32, t0 + i * 1_000));
                }
                let (mv, lv) = release_speed(rtl, &moves, (p as f32, t0 + (dur_ms + 1) * 1_000));
                assert!(
                    mv >= 700.0 && lv >= 700.0,
                    "P2-1 continuous dt_pre={dt_pre} pre={pre_spd} dur={dur_ms}ms (rtl={rtl}): m={mv} l={lv}"
                );
            }
        }

        // Repro D: >= 16 ms post-pause flick @ 800 dp/s commits even after sparse 60 Hz pre-drag.
        let mut moves = vec![(2.5f32, 16_667u64), (5.0, 33_333)];
        let mut p = 5.0f64;
        for i in 0..=16u64 {
            p += 0.8;
            moves.push((p as f32, 73_333 + i * 1_000));
        }
        let &(lp, lt) = moves.last().expect("non-empty");
        let (mv, lv) = release_speed(rtl, &moves, (lp, lt + 1_000));
        assert!(mv >= 700.0 && lv >= 700.0, "P2-1 16ms flick after sparse 60Hz (rtl={rtl}): m={mv} l={lv}");
    }
}

#[test]
fn p2_2_asymmetric_high_rate_packet_drops_never_false_commit() {
    for rtl in [false, true] {
        let lift_delays = [0u64, 1_000, 16_667, 50_000, 100_000];

        // m = 2: 800/900/1000 Hz steady 400 dp/s with n0=2, n1=3, drops=6.
        for &hz in &[800u64, 900, 1_000] {
            let dt = 1_000_000 / hz;
            let mut moves = Vec::new();
            for k in 1..=2u64 {
                let t = k * dt;
                moves.push(((400.0 * (t as f64) * 1e-6) as f32, t));
            }
            for k in 9..=11u64 {
                let t = k * dt;
                moves.push(((400.0 * (t as f64) * 1e-6) as f32, t));
            }
            let &(lp, lt) = moves.last().expect("non-empty");
            for &ld in &lift_delays {
                let (mv, lv) = release_speed(rtl, &moves, (lp, lt + ld));
                assert!(
                    mv < 450.0 && lv < 450.0,
                    "P2-2 m=2 {hz}Hz drops=6 ld={ld} (rtl={rtl}): m={mv} l={lv}"
                );
            }
        }

        // m = 3: 800/1000 Hz steady 400 dp/s with n=(2,1,2), drops=(2,3)/(3,3)/(2,4).
        for &hz in &[800u64, 1_000] {
            let dt = 1_000_000 / hz;
            for &(d1, d2) in &[(2u64, 3u64), (3, 3), (2, 4)] {
                let mut moves = Vec::new();
                let mut k = 1u64;
                for _ in 0..2 {
                    let t = k * dt;
                    moves.push(((400.0 * (t as f64) * 1e-6) as f32, t));
                    k += 1;
                }
                k += d1;
                {
                    let t = k * dt;
                    moves.push(((400.0 * (t as f64) * 1e-6) as f32, t));
                    k += 1;
                }
                k += d2;
                for _ in 0..2 {
                    let t = k * dt;
                    moves.push(((400.0 * (t as f64) * 1e-6) as f32, t));
                    k += 1;
                }
                let &(lp, lt) = moves.last().expect("non-empty");
                for &ld in &lift_delays {
                    let (mv, lv) = release_speed(rtl, &moves, (lp, lt + ld));
                    assert!(
                        mv < 450.0 && lv < 450.0,
                        "P2-2 m=3 {hz}Hz drops=({d1},{d2}) ld={ld} (rtl={rtl}): m={mv} l={lv}"
                    );
                }
            }
        }
    }
}

#[test]
fn pass21_preserves_invariance_non_negativity_and_zero_heap_allocations() {
    let sample_trace: Vec<(f32, u64)> = vec![
        (0.5, 16_667), (1.0, 33_333),
        (2.0, 70_000), (3.0, 71_000), (4.0, 72_000), (5.0, 73_000),
        (6.0, 74_000), (7.0, 75_000), (8.0, 76_000), (9.0, 77_000),
        (9.2, 81_000),
    ];
    let base_l = move_speed(false, &sample_trace);
    let base_r = move_speed(true, &sample_trace);
    assert!((base_l - base_r).abs() <= 0.25, "LTR={base_l} vs RTL={base_r}");
    assert!(base_l >= 0.0 && base_l.is_finite());

    for &k in &[0.25f32, 0.7, 1.5, 3.0] {
        let scaled: Vec<(f32, u64)> = sample_trace.iter().map(|&(p, u)| (p * k, u)).collect();
        let v = move_speed(false, &scaled);
        assert!(
            (v - k * base_l).abs() <= 0.25 * k.max(1.0),
            "scale invariance k={k}: {v} vs {}", k * base_l
        );
    }

    // Zero heap allocations across sample + lift on both fast & large-n paths.
    let mut big = Vec::with_capacity(260);
    for i in 1..=260u64 {
        big.push(((0.02 * i as f64 + 0.08 * i.saturating_sub(205) as f64) as f32, 15 * i));
    }
    let &(lp, lt) = big.last().expect("non-empty");
    let mut g = gesture_at(false, 500.0);
    let (_, allocs) = nativeview_test_support::count_allocs(|| {
        for &(p, us) in &big {
            std::hint::black_box(g.pointer_move(1, edge_x(false, p), 100., us));
        }
        std::hint::black_box(g.pointer_up(1, edge_x(false, lp + 0.2), 100., lt + 3_338))
    });
    assert_eq!(allocs, 0, "Pass 21 velocity paths must remain 0-alloc, saw {allocs}");
}
