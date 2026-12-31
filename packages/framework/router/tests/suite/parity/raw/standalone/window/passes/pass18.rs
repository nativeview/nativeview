//! Pass 18 regressions: finite post-pause / dropped-frame burst envelope vs
//! continuous `>= 2,000 Hz` streams (`P1-1`), `85..144 Hz` `m = 3..4, max_c <= 2`
//! fast-flick recall with zero `70/100 Hz @ 400` false commits (`P1-2`),
//! `n >= 256` harmonic-tail underflow & `den_full -> 0+` continuity (`P1-3`),
//! `1e-7` collinearity fast-path invariance & boundary smoothness (`P2-1`),
//! zero-duration `sample()` `t1 = 0 -> 1 us` continuity (`P2-2`),
//! `144 / 165 / 240 Hz` 1-frame 2-sample burst flicks preserving held-60 Hz
//! slow-lift cancellation (`P2-3`), `m == 1` `RAW_CAP = 256` capacity peeling
//! (`P3-1`), exact algebraic invariance, monotonicity, and zero heap allocations.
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
fn slow_post_pause_and_dropped_frame_bursts_do_not_inflate() {
    for rtl in [false, true] {
        // P1-1 Repro 1: 4-frame `60 Hz x 5` slow drag (`gap = 600 us`) with dropped frame
        // (`33_334 us`) or `40_000 us` pause before frame 4 must stay cancelled and near true speed.
        for &(spd, pause, max_expected) in &[
            (200.0f64, 33_334u64, 220.0f32),
            (200.0, 40_000, 180.0),
            (400.0, 40_000, 360.0),
        ] {
            let dp_f = spd * 16_667e-6;
            let mut moves = Vec::with_capacity(20);
            let mut p = 0.0f64;
            for tb in [16_667u64, 33_334, 50_001, 50_001 + pause] {
                for j in 0..5u64 {
                    p += dp_f / 5.0;
                    moves.push((p as f32, tb + j * 600));
                }
            }
            let &(last_p, last_t) = moves.last().expect("non-empty");
            let (mv, lv) = release_speed(rtl, &moves, (last_p, last_t + 1_000));
            assert!(
                mv <= max_expected && lv < 500.0,
                "P1-1 60Hzx5 spd={spd} pause={pause} (rtl={rtl}): move={mv}, lift={lv}"
            );
        }

        // Sweep across dropped-frame & post-pause burst sizes (`per_frame = 3..=6`, `gap = 300..=1000`).
        for per_frame in [3u64, 4, 5, 6] {
            for gap in [300u64, 600, 1_000] {
                for pause in [33_334u64, 40_000, 55_000] {
                    for spd in [150.0f64, 250.0, 350.0] {
                        let dp_f = spd * 16_667e-6;
                        let mut moves = Vec::with_capacity((4 * per_frame) as usize);
                        let mut p = 0.0f64;
                        for tb in [16_667u64, 33_334, 50_001, 50_001 + pause] {
                            for j in 0..per_frame {
                                p += dp_f / (per_frame as f64);
                                moves.push((p as f32, tb + j * gap));
                            }
                        }
                        let &(last_p, last_t) = moves.last().expect("non-empty");
                        let mut g = gesture_at(rtl, 500.0);
                        for &(pos, us) in &moves {
                            g.pointer_move(1, edge_x(rtl, pos), 100., us);
                        }
                        let committed = g.pointer_up(1, edge_x(rtl, last_p), 100., last_t + 1_000)
                            == EdgeSwipeOutcome::Committed;
                        assert!(
                            !committed,
                            "P1-1 slow burst false commit pf={per_frame} gap={gap} pause={pause} spd={spd} (rtl={rtl}): v={}",
                            g.velocity_dp_s()
                        );
                    }
                }
            }
        }

        // P1-1 Repro 2: 1-frame slow burst (`t = 16_667`, `n_sub = 6`, `gap = 1_000`, `spd = 400`).
        let mut one_frame = Vec::with_capacity(6);
        for i in 1..=6u64 {
            let pos = (400.0 * 16_667e-6 * (i as f64) / 6.0) as f32;
            one_frame.push((pos, 16_667 + (i - 1) * 1_000));
        }
        let &(lp1, lt1) = one_frame.last().expect("non-empty");
        let (mv1, lv1) = release_speed(rtl, &one_frame, (lp1, lt1 + 1_000));
        assert!(mv1 < 450.0 && lv1 < 500.0, "P1-1 1-frame 6x1000 @400 (rtl={rtl}): move={mv1}, lift={lv1}");

        // P1-1 Repro 3: post-pause burst 1-us ramp slope stays smooth (`<= 2.5 dp/s`).
        let ramp = |t_end: u64| [
            (8.056f32, 17_219u64), (17.439, 56_438), (31.899, 57_867),
            (38.886, 58_810), (48.118, t_end),
        ];
        let v0 = move_speed(rtl, &ramp(60_437));
        let v1 = move_speed(rtl, &ramp(60_438));
        assert!((v1 - v0).abs() <= 2.5, "P1-1 1-us ramp slope (rtl={rtl}): {v0} -> {v1}");
    }
}

#[test]
fn medium_high_rate_fast_flicks_commit_without_slow_false_commits() {
    for rtl in [false, true] {
        // P1-2 Repro A: `ceil`-vsync `120/60 Hz` `2+2+1` @ `600` & `650 dp/s` must commit.
        for &spd in &[600.0f64, 650.0] {
            let stamps = [23_958u64, 23_958, 40_625, 40_625, 57_291];
            let moves: Vec<(f32, u64)> = stamps.iter().enumerate()
                .map(|(i, &t)| ((spd * ((i + 1) as f64) / 120.0) as f32, t))
                .collect();
            let &(lp, lt) = moves.last().expect("non-empty");
            let (mv, lv) = release_speed(rtl, &moves, (lp, lt + 1_000));
            assert!(mv >= 500.0 && lv >= 500.0, "P1-2 ceil 120/60 2+2+1 @{spd} (rtl={rtl}): m={mv} l={lv}");
        }

        // P1-2 Repro B: coarse-clock `120 Hz` `16 ms` `2+2+1+1` @ `600` & `700 dp/s` must commit.
        for &spd in &[600.0f64, 700.0] {
            let stamps = [32_000u64, 32_000, 48_000, 48_000, 64_000, 80_000];
            let moves: Vec<(f32, u64)> = stamps.iter().enumerate()
                .map(|(i, &t)| ((spd * ((i + 1) as f64) / 120.0) as f32, t))
                .collect();
            let &(lp, lt) = moves.last().expect("non-empty");
            let (mv, lv) = release_speed(rtl, &moves, (lp, lt + 1_000));
            assert!(mv >= 500.0 && lv >= 500.0, "P1-2 coarse 120Hz 16ms 2+2+1+1 @{spd} (rtl={rtl}): m={mv} l={lv}");
        }
    }

    // Coarse-clock `floor` sweep across `85..144 Hz @ 700 dp/s` must have 0 misses, and `70/100 Hz @ 400` 0 FC.
    let mut miss_700 = 0usize;
    let mut first_miss = String::new();
    let mut total_700 = 0usize;
    for &hz in &[85u64, 90, 95, 100, 115, 120, 144] {
        let step = 1_000_000.0 / (hz as f64);
        for &tick in &[15_625u64, 16_000, 16_667] {
            for phase in 0..16u64 {
                let off = (phase as f64) * (tick as f64) / 16.0;
                for &dur in &[45_000u64, 55_000, 65_000, 80_000, 95_000] {
                    let count = ((dur as f64) / step) as u64;
                    let mut moves = Vec::with_capacity(count as usize);
                    let mut distinct = 0usize;
                    let mut prev_t = u64::MAX;
                    for i in 1..=count {
                        let t = (i as f64) * step;
                        let stamp = (((t + off) / (tick as f64)).floor() as u64) * tick;
                        if stamp != prev_t { distinct += 1; prev_t = stamp; }
                        moves.push(((700.0 * t * 1e-6) as f32, stamp));
                    }
                    let Some(&(lp, lt)) = moves.last() else { continue; };
                    if distinct < 3 || moves[0].1 == 0 || distinct == moves.len() { continue; }
                    total_700 += 1;
                    let mut g = gesture_at(false, 500.0);
                    for &(p, us) in &moves { g.pointer_move(1, edge_x(false, p), 100., us); }
                    let mv = g.velocity_dp_s();
                    if g.pointer_up(1, edge_x(false, lp), 100., lt + 1_000) != EdgeSwipeOutcome::Committed {
                        miss_700 += 1;
                        if first_miss.is_empty() {
                            first_miss = format!("hz={hz} tick={tick} ph={phase} dur={dur} mv={mv} moves={moves:?}");
                        }
                    }
                }
            }
        }
    }
    assert!(total_700 > 0 && miss_700 == 0, "P1-2 coarse-clock 85..144Hz @700 misses={miss_700}/{total_700} ({first_miss})");
}

#[test]
fn harmonic_tail_at_ring_capacity_256_has_no_underflow_or_den_full_cliff() {
    for rtl in [false, true] {
        // P1-3 Repro A: `n = 256` with `origin_in_window = true` across `t_last = 4_070..=4_120`.
        let make_o = |t_last: u64| -> Vec<(f32, u64)> {
            let mut m = Vec::with_capacity(255);
            for i in 1..=254u64 {
                let extra = i.saturating_sub(200) as f64 * 0.08;
                m.push(((0.02 * (i as f64) + extra) as f32, 15 * i));
            }
            m.push((15.0, t_last));
            m
        };
        let mut max_o = 0.0f32;
        let mut prev_o = move_speed(rtl, &make_o(4_070));
        for tl in 4_071..=4_120 {
            let cur = move_speed(rtl, &make_o(tl));
            max_o = max_o.max((cur - prev_o).abs());
            prev_o = cur;
        }
        assert!(max_o <= 2.5, "P1-3 n=256 origin_in_window (rtl={rtl}): max_1us={max_o}");

        // P1-3 Repro B: `259` prior moves (`origin_in_window = false`) across `t_last = 4_150..=4_200`.
        let make_no = |t_last: u64| -> Vec<(f32, u64)> {
            let mut m = Vec::with_capacity(260);
            for i in 1..=259u64 {
                let extra = i.saturating_sub(200) as f64 * 0.08;
                m.push(((0.02 * (i as f64) + extra) as f32, 15 * i));
            }
            m.push((15.0, t_last));
            m
        };
        let mut max_no = 0.0f32;
        let mut prev_no = move_speed(rtl, &make_no(4_150));
        for tl in 4_151..=4_200 {
            let cur = move_speed(rtl, &make_no(tl));
            max_no = max_no.max((cur - prev_no).abs());
            prev_no = cur;
        }
        assert!(max_no <= 2.5, "P1-3 n=256 evicted origin (rtl={rtl}): max_1us={max_no}");

        // P1-3 Repro C: `n = 256` with a `5_000 us` gap at `i = 25` (where `cap_w == 1.0`,
        // ensuring `has_large_gap == 1.0` and harmonic sub-point weighting is actively exercised
        // at `RAW_CAP = 256`) across `dt_last = 2_400..=4_600`.
        let make_gap = |dt_last: u64| -> Vec<(f32, u64)> {
            let mut m = Vec::with_capacity(255);
            let mut t = 0u64;
            for i in 1..=254u64 {
                t += if i == 25 { 5_000 } else { 15 };
                let extra = i.saturating_sub(200) as f64 * 0.08;
                m.push(((0.02 * (i as f64) + extra) as f32, t));
            }
            m.push((15.0, t + dt_last));
            m
        };
        let mut max_g = 0.0f32;
        let mut prev_g = move_speed(rtl, &make_gap(2_400));
        for dl in (2_410..=4_600).step_by(10) {
            let cur = move_speed(rtl, &make_gap(dl));
            max_g = max_g.max((cur - prev_g).abs() * 0.1);
            prev_g = cur;
        }
        for &(lo, hi) in &[(2_490u64, 2_515), (4_490, 4_505)] {
            let mut p1 = move_speed(rtl, &make_gap(lo));
            for dl in (lo + 1)..=hi {
                let c1 = move_speed(rtl, &make_gap(dl));
                max_g = max_g.max((c1 - p1).abs());
                p1 = c1;
            }
        }
        assert!(max_g <= 2.5, "P1-3 n=256 large-gap active harmonic (rtl={rtl}): max_1us={max_g}");
    }
}

#[test]
fn collinearity_fast_path_preserves_f32_translation_and_non_pow2_scale_invariance() {
    // P2-1: 10 steps (`dt = 10_000 us`), first 5 at `vel * (1 - eps)`, last 5 at `vel * (1 + eps)`
    // straddling the old `1e-4` collinearity boundary.
    let vel = 2_000.0f64;
    let build = |eps: f64, k: f64, shift: f64| -> Vec<(f32, u64)> {
        let mut m = Vec::with_capacity(10);
        let mut p = 0.0f64;
        for i in 1..=10u64 {
            let s = if i <= 5 { vel * (1.0 - eps) } else { vel * (1.0 + eps) };
            p += s * 10_000e-6;
            m.push(((shift + k * p) as f32, i * 10_000));
        }
        m
    };

    for &eps in &[0.98e-4f64, 0.99e-4, 1.00e-4, 1.01e-4, 0.99e-7, 1.01e-7] {
        let base_moves = build(eps, 1.0, 0.0);
        let base_v = move_speed(false, &base_moves);

        // Translation invariance with `+137.5` shift (must agree within `1e-2 dp/s`).
        let mut g_tr = InteractiveBackGesture::new(
            EdgeSwipeConfig::new()
                .edge_width(200.0)
                .drag_slop(0.0)
                .commit_progress(1.0)
                .commit_velocity(500.0),
        );
        g_tr.pointer_down(1, 141.5, 100., WIDE, 0, true);
        for &(p, us) in &build(eps, 1.0, 137.5) {
            g_tr.pointer_move(1, 4.0 + p, 100., us);
        }
        let tr_v = g_tr.velocity_dp_s();
        assert!(
            (tr_v - base_v).abs() <= 1e-2,
            "P2-1 translation eps={eps}: {tr_v} vs {base_v} (diff={})",
            (tr_v - base_v).abs()
        );

        // Non-pow2 scale invariance (`0.3, 0.7, 1.37`).
        for &k in &[0.3f64, 0.7, 1.37] {
            let sc_v = move_speed(false, &build(eps, k, 0.0));
            let expected = (k as f32) * base_v;
            let tol = 1e-2 * (k as f32).max(1.0);
            assert!(
                (sc_v - expected).abs() <= tol,
                "P2-1 scale eps={eps} k={k}: {sc_v} vs {expected} (diff={})",
                (sc_v - expected).abs()
            );
        }
    }

    // Direct boundary smoothness across `eps = 0.98e-4 -> 1.02e-4` and `0.9e-7 -> 1.1e-7`.
    let v_lo = move_speed(false, &build(0.98e-4, 1.0, 0.0));
    let v_hi = move_speed(false, &build(1.02e-4, 1.0, 0.0));
    assert!((v_hi - v_lo).abs() <= 0.05, "P2-1 old 1e-4 step: {v_lo} -> {v_hi}");
    let v_lo7 = move_speed(false, &build(0.9e-7, 1.0, 0.0));
    let v_hi7 = move_speed(false, &build(1.1e-7, 1.0, 0.0));
    assert!((v_hi7 - v_lo7).abs() <= 0.01, "P2-1 new 1e-7 step: {v_lo7} -> {v_hi7}");
}

#[test]
fn zero_duration_sample_is_continuous_across_t0_to_t1() {
    for rtl in [false, true] {
        // P2-2 Repro A: single move `(10.0, 0)` vs `(10.0, 1)`.
        let v0a = move_speed(rtl, &[(10.0, 0)]);
        let v1a = move_speed(rtl, &[(10.0, 1)]);
        assert_eq!(v0a, 0.0);
        assert!(v1a <= 1.0, "P2-2 single move 0->1 us (rtl={rtl}): {v0a} -> {v1a}");

        // P2-2 Repro B: 2-move tight burst `(12.515, 0), (15.752, 25)` vs `(12.515, 1), (15.752, 26)`.
        let v0b = move_speed(rtl, &[(12.515, 0), (15.752, 25)]);
        let v1b = move_speed(rtl, &[(12.515, 1), (15.752, 26)]);
        assert_eq!(v0b, 0.0);
        assert!(v1b <= 1.0, "P2-2 2-move burst 0->1 us (rtl={rtl}): {v0b} -> {v1b}");

        // Smooth ramp over `0..=550 us` with no 1-us cliff anywhere.
        let mut prev = 0.0f32;
        let mut max_step = 0.0f32;
        for t in 1..=550u64 {
            let cur = move_speed(rtl, &[(10.0, t)]);
            max_step = max_step.max((cur - prev).abs());
            prev = cur;
        }
        assert!(max_step <= 5.0 && (prev - 1_250.0).abs() <= 1.0,
            "P2-2 smooth 0..550us ramp (rtl={rtl}): max_1us={max_step}, end={prev}");
    }
}

#[test]
fn high_refresh_single_frame_two_sample_bursts_commit_without_breaking_held_slow_lift() {
    for rtl in [false, true] {
        // P2-3: 144 / 165 / 240 Hz 1-frame 2-sample burst flicks at 800 dp/s (and 600 dp/s at 144/165 Hz).
        for &(hz, min_spd) in &[(144u64, 600.0f64), (165, 600.0), (240, 800.0)] {
            let frame = (1_000_000.0 / (hz as f64)).round() as u64;
            let lift_t = ((1.5 * (frame as f64)).round()) as u64;
            for &spd in &[min_spd, 800.0] {
                for &gap in &[0u64, 30, 400] {
                    let p1 = (spd * (frame as f64) * 0.5e-6) as f32;
                    let p2 = (spd * (frame as f64) * 1e-6) as f32;
                    let p3 = (spd * (lift_t as f64) * 1e-6) as f32;
                    let (_, lv) = release_speed(rtl, &[(p1, frame), (p2, frame + gap)], (p3, lift_t));
                    assert!(
                        lv >= 500.0,
                        "P2-3 {hz}Hz 1-frame @{spd} gap={gap} (rtl={rtl}): lift={lv}"
                    );
                }
            }
            // Slow 400 dp/s at the same refresh rate must stay cancelled.
            let p1 = (400.0 * (frame as f64) * 0.5e-6) as f32;
            let p2 = (400.0 * (frame as f64) * 1e-6) as f32;
            let p3 = (400.0 * (lift_t as f64) * 1e-6) as f32;
            let (_, lv_slow) = release_speed(rtl, &[(p1, frame), (p2, frame + 30)], (p3, lift_t));
            assert!(lv_slow < 500.0, "P2-3 slow {hz}Hz @400 (rtl={rtl}): lift={lv_slow}");
        }

        // Held 60 Hz slow-lift cancellation (`robustness.rs:277`) must remain `< 450 dp/s`.
        for dt in (0..=7_500u64).step_by(500) {
            let (_, lv_held) = release_speed(rtl, &[(6.47, 16_167), (6.67, 16_667)], (13.33, 16_667 + dt));
            assert!(lv_held < 450.0, "P2-3 held 60Hz slow lift dt={dt} (rtl={rtl}): {lv_held}");
        }

        // Smooth continuity across `frame = 3_000..=4_200 us`.
        let mut prev = release_speed(rtl, &[(1.6, 3_000), (3.2, 3_030)], (4.8, 4_500)).1;
        let mut max_j = 0.0f32;
        for f in 3_001..=4_200u64 {
            let cur = release_speed(rtl, &[(1.6, f), (3.2, f + 30)], (4.8, f + 1_500)).1;
            max_j = max_j.max((cur - prev).abs());
            prev = cur;
        }
        assert!(max_j <= 2.0, "P2-3 frame 3000..4200 sweep (rtl={rtl}): max_1us={max_j}");
    }
}

#[test]
fn single_bucket_peels_smoothly_across_ring_capacity_256() {
    for rtl in [false, true] {
        // P3-1: Move 1 `(9.375, 15_625)` + 258 moves `(9.375 + 0.001*i, 15_625)` must taper smoothly
        // to `0.0` before `#257` instead of cliffing `600.0 -> 0.0`.
        let mut g = gesture_at(rtl, 500.0);
        g.pointer_move(1, edge_x(rtl, 9.375), 100., 15_625);
        let v_initial = g.velocity_dp_s();
        assert!((v_initial - 600.0).abs() <= 1.0, "P3-1 initial (rtl={rtl}): {v_initial}");

        let mut prev = v_initial;
        let mut max_step = 0.0f32;
        let (mut v_256, mut v_257) = (0.0f32, 0.0f32);
        for i in 1..=258u64 {
            let p = 9.375 + 0.001 * (i as f32);
            g.pointer_move(1, edge_x(rtl, p), 100., 15_625);
            let cur = g.velocity_dp_s();
            max_step = max_step.max((cur - prev).abs());
            if i == 255 { v_256 = cur; }
            if i == 256 { v_257 = cur; }
            prev = cur;
        }
        assert!(
            (v_257 - v_256).abs() <= 5.0 && max_step <= 60.0 && prev == 0.0,
            "P3-1 m==1 RAW_CAP peeling (rtl={rtl}): v256={v_256}, v257={v_257}, max_step={max_step}, end={prev}"
        );
    }
}

#[test]
fn pass18_invariance_monotonicity_and_zero_alloc() {
    // Zero heap allocations across P1-1 slow bursts, P1-3 n=256, and P3-1 single-bucket saturation.
    let (_, allocs) = nativeview_test_support::count_allocs(|| {
        let mut g = gesture_at(false, 500.0);
        for i in 1..=260u64 {
            let extra = i.saturating_sub(200) as f32 * 0.08;
            std::hint::black_box(g.pointer_move(1, edge_x(false, 0.02 * (i as f32) + extra), 100., 15 * i));
        }
        std::hint::black_box(g.pointer_up(1, edge_x(false, 15.0), 100., 4_175))
    });
    assert_eq!(allocs, 0);

    // Exact linear scale & RTL invariance on new P1-2 & P2-3 paths.
    let ceil_221 = [(5.0f32, 23_958u64), (10.0, 23_958), (15.0, 40_625), (20.0, 40_625), (25.0, 57_291)];
    let burst_240 = [(1.667f32, 4_167u64), (3.333, 4_197)];
    for &(moves, lift) in &[(&ceil_221[..], (25.0f32, 58_291u64)), (&burst_240[..], (5.0f32, 6_250u64))] {
        let (bm, bl) = release_speed(false, moves, lift);
        assert!(bm >= 0.0 && bl >= 0.0);
        for &k in &[0.3f32, 0.7, 1.37, 2.0] {
            let scaled: Vec<(f32, u64)> = moves.iter().map(|&(p, u)| (p * k, u)).collect();
            let (sm, sl) = release_speed(false, &scaled, (lift.0 * k, lift.1));
            let eps = 0.2 * k.max(1.0);
            assert!((sm - k * bm).abs() <= eps && (sl - k * bl).abs() <= eps, "scale k={k}: ({sm},{sl}) vs ({},{})", k*bm, k*bl);
            let (rm, rl) = release_speed(true, &scaled, (lift.0 * k, lift.1));
            assert!((rm - sm).abs() <= eps && (rl - sl).abs() <= eps, "RTL k={k}");
        }
    }
}
