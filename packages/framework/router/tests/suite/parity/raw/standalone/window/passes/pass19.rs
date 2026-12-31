//! Pass 19 regressions: `65..95 ms` paused slow-burst stability without `h_blend`
//! cliff (`P1-1`), log-space geometric harmonic transition at `RAW_CAP = 256` across
//! `dt_last = 2_400..4_600` & `gap@15` (`P1-2`), `1,000 Hz` `6–7 ms` post-pause flick
//! recall and `7.0..8.4 ms` 1-frame slow-burst cancellation (`P2-1`), `62..68 Hz @ 400`
//! coarse-clock false-commit bound (`P2-2`), and infinitesimal trailing sub-sample
//! `lift()` continuity + single `0..500 us` taper on 0-move `lift()` (`P3-1`).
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

fn move_speed(rtl: bool, moves: &[(f32, u64)]) -> f32 {
    let mut g = gesture_at(rtl, 500.0);
    for &(p, us) in moves {
        g.pointer_move(1, edge_x(rtl, p), 100., us);
    }
    g.velocity_dp_s()
}

fn two_frame_paused_burst(spd: f64, pf: usize, gap: u64, pause: u64) -> Vec<(f32, u64)> {
    let dp = spd * 16_667e-6 / (pf as f64);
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
    moves
}

#[test]
fn pause_65_to_95ms_slow_bursts_have_no_cliff_or_false_commits() {
    for rtl in [false, true] {
        // P1-1 Repros A/B/C: 2-frame slow bursts across `pause = 64_650..=64_750` (1-us cliff)
        // and `pause = 70_000..=95_000` (must stay calm `< 200 dp/s`, never spike to `2,700..4,167`).
        for &(spd, pf) in &[(300.0f64, 2usize), (300.0, 3), (400.0, 4)] {
            let mut prev = move_speed(rtl, &two_frame_paused_burst(spd, pf, 600, 64_650));
            let mut max_1us = 0.0f32;
            for pause in 64_651..=64_750 {
                let cur = move_speed(rtl, &two_frame_paused_burst(spd, pf, 600, pause));
                max_1us = max_1us.max((cur - prev).abs());
                prev = cur;
            }
            assert!(
                max_1us <= 2.0,
                "P1-1 64.7ms cliff spd={spd} pf={pf} (rtl={rtl}): max_1us={max_1us}"
            );
            for &pause in &[65_000u64, 70_000, 80_000, 90_000, 95_000] {
                let moves = two_frame_paused_burst(spd, pf, 600, pause);
                let &(lp, lt) = moves.last().expect("non-empty");
                let (mv, lv) = release_speed(rtl, &moves, (lp, lt + 1_000));
                assert!(
                    mv < 200.0 && lv < 200.0,
                    "P1-1 2-frame paused slow burst spd={spd} pf={pf} pause={pause} (rtl={rtl}): m={mv} l={lv}"
                );
            }
        }
    }

    // P1-1 Repro D: 4-frame `60 Hz` slow-burst sweep across `65..95 ms` pauses (`span <= 4 ms`).
    let mut fc = 0usize;
    let mut worst = 0.0f32;
    let mut first = String::new();
    for &spd in &[200.0f64, 300.0, 400.0] {
        for pf in 3..=6usize {
            for &gap in &[300u64, 600, 1_000, 1_400] {
                if ((pf - 1) as u64) * gap > 4_000 { continue; }
                let dp = spd * 16_667e-6 / (pf as f64);
                for &pause in &[65_000u64, 70_000, 75_000, 80_000, 85_000, 90_000, 95_000] {
                    let mut moves = Vec::with_capacity(4 * pf);
                    let mut p = 0.0f64;
                    for f in 1..=3u64 {
                        for j in 0..pf {
                            p += dp;
                            moves.push((p as f32, f * 16_667 + (j as u64) * gap));
                        }
                    }
                    for j in 0..pf {
                        p += dp;
                        moves.push((p as f32, 3 * 16_667 + pause + (j as u64) * gap));
                    }
                    let &(lp, lt) = moves.last().expect("non-empty");
                    let (mv, lv) = release_speed(false, &moves, (lp, lt + 1_000));
                    let v = mv.max(lv);
                    worst = worst.max(v);
                    if v >= 500.0 {
                        fc += 1;
                        if first.is_empty() {
                            first = format!("spd={spd} pf={pf} gap={gap} pause={pause} m={mv} l={lv}");
                        }
                    }
                }
            }
        }
    }
    assert_eq!(fc, 0, "P1-1 4-frame 65..95ms slow burst false commits={fc}, worst={worst} ({first})");
}

#[test]
fn ring_capacity_256_harmonic_onset_and_large_gap_transitions_are_smooth() {
    for rtl in [false, true] {
        // P1-2 Repro A: `n = 256` (`origin_in_window = true`) sweeping across `has_large_gap`
        // onset (`tl = 5_200..=6_900`, catching Pass 19's `+26.0 dp/s/us` cliff at `6_310..6_314`).
        let make_n = |n_prev: u64, tl: u64| -> Vec<(f32, u64)> {
            let mut m = Vec::with_capacity((n_prev + 1) as usize);
            for i in 1..=n_prev {
                let extra = i.saturating_sub(200) as f64 * 0.08;
                m.push(((0.02 * (i as f64) + extra) as f32, 15 * i));
            }
            m.push((15.0, tl));
            m
        };
        let mut max_a = 0.0f32;
        let mut prev_a = move_speed(rtl, &make_n(254, 4_950));
        for tl in (4_958..=7_050).step_by(8) {
            let cur = move_speed(rtl, &make_n(254, tl));
            max_a = max_a.max((cur - prev_a).abs() / 8.0);
            prev_a = cur;
        }
        assert!(max_a <= 2.5, "P1-2 n=256 origin_in_window onset (rtl={rtl}): max_1us={max_a}");

        // Exact 1-us check over the old Pass 19 cliff window `6_305..=6_325` and new `1_200..3_200` onset.
        for &(lo, hi) in &[(5_000u64, 5_030), (6_305, 6_325), (6_505, 6_535)] {
            let mut prev_c = move_speed(rtl, &make_n(254, lo));
            for tl in (lo + 1)..=hi {
                let cur = move_speed(rtl, &make_n(254, tl));
                assert!(
                    (cur - prev_c).abs() <= 2.5,
                    "P1-2 1-us cliff at tl={tl} (rtl={rtl}): {prev_c} -> {cur}"
                );
                prev_c = cur;
            }
        }

        // P1-2 Repro B: `259` prior moves (`origin_in_window = false`) across `5_025..=7_125`.
        let mut max_b = 0.0f32;
        let mut prev_b = move_speed(rtl, &make_n(259, 5_025));
        for tl in (5_033..=7_125).step_by(8) {
            let cur = move_speed(rtl, &make_n(259, tl));
            max_b = max_b.max((cur - prev_b).abs() / 8.0);
            prev_b = cur;
        }
        assert!(max_b <= 2.5, "P1-2 n=256 evicted origin onset (rtl={rtl}): max_1us={max_b}");

        // P1-2 Repro C: `n = 256` with `5_000 us` gap at `i = 15` (where `cap_w > 0`) sweeping
        // `dt_last = 2_400..=4_600` (catching Pass 19's `+16.12 dp/s/us` cliff at `4_497..4_499`).
        let make_g15 = |dt_last: u64| -> Vec<(f32, u64)> {
            let mut m = Vec::with_capacity(255);
            let mut t = 0u64;
            for i in 1..=254u64 {
                t += if i == 15 { 5_000 } else { 15 };
                let extra = i.saturating_sub(200) as f64 * 0.08;
                m.push(((0.02 * (i as f64) + extra) as f32, t));
            }
            m.push((15.0, t + dt_last));
            m
        };
        let mut max_g = 0.0f32;
        let mut prev_g = move_speed(rtl, &make_g15(2_400));
        for dl in (2_410..=4_600).step_by(10) {
            let cur = move_speed(rtl, &make_g15(dl));
            max_g = max_g.max((cur - prev_g).abs() * 0.1);
            prev_g = cur;
        }
        assert!(max_g <= 2.5, "P1-2 gap@15 dt_last sweep (rtl={rtl}): max_1us={max_g}");
        let mut prev_g1 = move_speed(rtl, &make_g15(4_490));
        for dl in 4_491..=4_505 {
            let cur = move_speed(rtl, &make_g15(dl));
            assert!(
                (cur - prev_g1).abs() <= 2.5,
                "P1-2 gap@15 1-us cliff at dl={dl} (rtl={rtl}): {prev_g1} -> {cur}"
            );
            prev_g1 = cur;
        }
    }
}

#[test]
fn post_pause_1000hz_6_to_7ms_flicks_commit_and_1frame_slow_bursts_cancel() {
    for rtl in [false, true] {
        // P2-1 Repro A: `1,000 Hz` `6 ms` & `7 ms` post-pause flicks @ `800 dp/s` must commit.
        // A genuine `1,000 Hz` sensor emits continuous pre-pause samples (sparse 100 Hz / 60 Hz
        // pre-pause samples + a 6..7 ms tail are point-for-point scale-dual to slow 60 Hz bursts
        // under exact linear scale invariance).
        for &dur_ms in &[6u64, 7] {
            let mut moves: Vec<(f32, u64)> = (1..=20u64).map(|i| (0.05 * i as f32, 1_000 * i)).collect();
            moves.push((1.5, 60_000));
            for i in 1..=dur_ms {
                moves.push((1.5 + 0.8 * (i as f32), 60_000 + 1_000 * i));
            }
            let &(lp, lt) = moves.last().expect("non-empty");
            let (mv, lv) = release_speed(rtl, &moves, (lp, lt + 1_000));
            assert!(
                mv >= 700.0 && lv >= 700.0,
                "P2-1 1000Hz {dur_ms}ms post-pause flick (rtl={rtl}): m={mv} l={lv}"
            );
        }

        // P2-1 Repro B: 1-frame slow bursts with `span = 7.0..8.4 ms` must stay cancelled (`< 500`).
        for &(n_sub, gap, spd) in &[(6usize, 1_400u64, 350.0f64), (7, 1_200, 400.0), (8, 1_000, 400.0)] {
            let dp = spd * 16_667e-6 / (n_sub as f64);
            let moves: Vec<(f32, u64)> = (0..n_sub)
                .map(|j| (((j + 1) as f64 * dp) as f32, 16_667 + (j as u64) * gap))
                .collect();
            let &(lp, lt) = moves.last().expect("non-empty");
            let (mv, lv) = release_speed(rtl, &moves, (lp, lt + 1_000));
            assert!(
                mv < 500.0 && lv < 500.0,
                "P2-1 1-frame slow burst n={n_sub} gap={gap} @{spd} (rtl={rtl}): m={mv} l={lv}"
            );
        }
    }
}

#[test]
fn coarse_clock_62_to_68hz_slow_drags_stay_bounded_while_fast_flicks_commit() {
    let run_sweep = |hzs: &[u64], spd: f64| -> (usize, usize) {
        let (mut err, mut tot) = (0usize, 0usize);
        for &hz in hzs {
            let step = 1_000_000.0 / (hz as f64);
            for &tick in &[15_625u64, 16_000, 16_667] {
                for phase in 0..16u64 {
                    let off = (phase as f64) * (tick as f64) / 16.0;
                    for &dur in &[45_000u64, 55_000, 65_000, 80_000, 95_000] {
                        let count = ((dur as f64) / step) as u64;
                        let mut moves = Vec::with_capacity(count as usize);
                        let (mut distinct, mut prev_t) = (0usize, u64::MAX);
                        for i in 1..=count {
                            let t = (i as f64) * step;
                            let stamp = (((t + off) / (tick as f64)).floor() as u64) * tick;
                            if stamp != prev_t { distinct += 1; prev_t = stamp; }
                            moves.push(((spd * t * 1e-6) as f32, stamp));
                        }
                        let Some(&(lp, lt)) = moves.last() else { continue; };
                        if distinct < 3 || moves[0].1 == 0 || distinct == moves.len() { continue; }
                        tot += 1;
                        let mut g = gesture_at(false, 500.0);
                        for &(p, us) in &moves { g.pointer_move(1, edge_x(false, p), 100., us); }
                        let committed = g.pointer_up(1, edge_x(false, lp), 100., lt + 1_000) == EdgeSwipeOutcome::Committed;
                        if committed != (spd >= 500.0) { err += 1; }
                    }
                }
            }
        }
        (err, tot)
    };

    // P2-2: `62..68 Hz @ 400` false commits drop from `33` back to `<= 18`, while `70..100 Hz @ 400`
    // stays `0` FC and `85..144 Hz @ 700` stays `0` misses.
    let (fc_62, tot_62) = run_sweep(&[62, 64, 65, 66, 68], 400.0);
    assert!(tot_62 > 0 && fc_62 <= 18, "P2-2 62..68Hz @400 FC={fc_62}/{tot_62}");
    let (fc_70, tot_70) = run_sweep(&[70, 75, 80, 90, 100], 400.0);
    assert!(tot_70 > 0 && fc_70 == 0, "P2-2 70..100Hz @400 FC={fc_70}/{tot_70}");
    let (miss_700, tot_700) = run_sweep(&[85, 90, 95, 100, 115, 120, 144], 700.0);
    assert!(tot_700 > 0 && miss_700 == 0, "P2-2 85..144Hz @700 misses={miss_700}/{tot_700}");
}

#[test]
fn single_frame_lift_infinitesimal_subsample_continuity_and_zero_move_single_taper() {
    for rtl in [false, true] {
        // P3-1 Repro A: infinitesimal trailing sub-sample (`d1 -> 0+`) must agree with 1-move lift
        // without the `-102.3 dp/s` discontinuity.
        let (_, v_one) = release_speed(rtl, &[(6.67, 16_667)], (13.33, 25_000));
        let (_, v_eps) = release_speed(rtl, &[(6.67, 16_667), (6.6701, 16_697)], (13.33, 25_000));
        assert!(
            (v_eps - v_one).abs() <= 2.0,
            "P3-1 d1->0+ lift cliff (rtl={rtl}): 1-move={v_one} vs eps={v_eps}"
        );
        // Same at a short frame (`b0.first_us = 3_000 < 3_200`).
        let (_, v_one_s) = release_speed(rtl, &[(4.0, 3_000)], (10.0, 10_000));
        let (_, v_eps_s) = release_speed(rtl, &[(4.0, 3_000), (4.0001, 3_030)], (10.0, 10_000));
        assert!(
            (v_eps_s - v_one_s).abs() <= 2.0,
            "P3-1 short-frame d1->0+ lift cliff (rtl={rtl}): 1-move={v_one_s} vs eps={v_eps_s}"
        );

        // Held 60 Hz slow-lift cancellation (`robustness.rs:277`) must remain `< 450 dp/s`.
        let (_, v_held) = release_speed(rtl, &[(6.47, 16_167), (6.67, 16_667)], (13.33, 20_667));
        assert!(v_held < 450.0, "P3-1 held 60Hz slow lift (rtl={rtl}): {v_held}");

        // P3-1 Repro B: after a `> 100 ms` hold resets `DragVelocity` to `len == 1` while staying
        // in `Dragging`, a 0-move `lift()` `250 us` later (`u = 0.5`) applies `0..500 us` taper ONCE
        // (`8.0 dp / 8_000 us * 0.5 = 500.0 dp/s`), not twice (`250.0 dp/s`).
        let (_, v_zero_move) = release_speed(rtl, &[(2.0, 0), (2.5, 100_005)], (10.5, 100_255));
        assert!(
            (v_zero_move - 500.0).abs() <= 2.0,
            "P3-1 0-move lift single taper at 250us (rtl={rtl}): {v_zero_move} (expected ~500.0)"
        );
    }
}

#[test]
fn pass19_invariance_monotonicity_and_zero_alloc() {
    let paused = two_frame_paused_burst(300.0, 3, 600, 70_000);
    let (_, allocs) = nativeview_test_support::count_allocs(|| {
        let mut g = gesture_at(false, 500.0);
        for &(p, us) in &paused {
            std::hint::black_box(g.pointer_move(1, edge_x(false, p), 100., us));
        }
        std::hint::black_box(g.pointer_up(1, edge_x(false, 10.0), 100., 88_867))
    });
    assert_eq!(allocs, 0);

    // Exact linear-scale & RTL invariance + non-negativity across P1-1, P2-1, and P3-1 traces.
    let post_1k: Vec<(f32, u64)> = [
        (0.5, 10_000), (1.0, 20_000), (1.5, 60_000),
        (2.3, 61_000), (3.1, 62_000), (3.9, 63_000),
        (4.7, 64_000), (5.5, 65_000), (6.3, 66_000),
    ].to_vec();
    let eps_sub = vec![(6.67f32, 16_667u64), (6.6701, 16_697)];
    for &(moves, lift) in &[
        (paused.as_slice(), (paused[paused.len() - 1].0, paused[paused.len() - 1].1 + 1_000)),
        (post_1k.as_slice(), (6.3f32, 67_000u64)),
        (eps_sub.as_slice(), (13.33f32, 25_000u64)),
    ] {
        let (bm, bl) = release_speed(false, moves, lift);
        assert!(bm >= 0.0 && bl >= 0.0);
        for &k in &[0.3f32, 0.7, 1.37, 2.0] {
            let scaled: Vec<(f32, u64)> = moves.iter().map(|&(p, u)| (p * k, u)).collect();
            let (sm, sl) = release_speed(false, &scaled, (lift.0 * k, lift.1));
            let tol = 0.2 * k.max(1.0);
            assert!(
                (sm - k * bm).abs() <= tol && (sl - k * bl).abs() <= tol,
                "scale k={k}: ({sm},{sl}) vs ({},{})", k * bm, k * bl
            );
            let (rm, rl) = release_speed(true, &scaled, (lift.0 * k, lift.1));
            assert!((rm - sm).abs() <= tol && (rl - sl).abs() <= tol, "RTL k={k}");
        }
    }
}
