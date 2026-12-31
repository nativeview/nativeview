//! Pass 11 regressions: end-stamped t+0 bursts & m==2 dwell gating, degree-2+3
//! S-curve/cosine-bell curvature, initial touch-down dwells, Windows integer-ms &
//! smooth leading-gap frame beats, 1 us cliff elimination, 1x DPR slow drags &
//! vsync duplicates, and high-rate +-5 ms @800 MC stability.
use super::*;

const WIDE: f32 = 8192.;

fn edge_x(rtl: bool, travel: f32) -> f32 {
    if rtl { WIDE - 4. - travel } else { 4. + travel }
}

fn gesture_at(rtl: bool, threshold: f32) -> InteractiveBackGesture {
    let mut g = InteractiveBackGesture::new(
        EdgeSwipeConfig::new()
            .rtl(rtl)
            .commit_velocity(threshold),
    );
    g.pointer_down(1, edge_x(rtl, 0.), 100., WIDE, 0, true);
    g
}

fn release_speed(rtl: bool, moves: &[(f32, u64)], lift: (f32, u64)) -> (f32, f32) {
    let commits_at = |threshold: f32| -> (f32, bool) {
        let mut g = InteractiveBackGesture::new(
            EdgeSwipeConfig::new()
                .rtl(rtl)
                .drag_slop(0.0)
                .commit_progress(1.0)
                .commit_velocity(threshold),
        );
        g.pointer_down(1, edge_x(rtl, 0.), 100., WIDE, 0, true);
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

type BurstCase<'a> = (&'a str, &'a [(f32, u64)], f32, bool);

#[test]
fn end_stamped_simultaneous_bursts_and_two_frame_dwells_have_no_cliffs() {
    for rtl in [false, true] {
        // P1-1: End-stamped t+0 simultaneous bursts (n_first > n_last) must never inflate +33..50%.
        let cases: &[BurstCase<'_>] = &[
            ("90/60 2+1 t+0 @400", &[(4.444, 16_667), (8.889, 16_667), (13.333, 33_333)], 400., false),
            ("120/90 2+1 t+0 @400", &[(3.333, 11_111), (6.667, 11_111), (10.0, 22_222)], 400., false),
            ("180/120 2+1 t+0 @400", &[(2.222, 8_333), (4.444, 8_333), (6.667, 16_667)], 400., false),
            ("120/60 4+2 t+0 @400", &[(3.333, 33_333), (6.667, 33_333), (10.0, 33_333), (13.333, 33_333), (16.667, 50_000), (20.0, 50_000)], 400., false),
            ("180/60 6+3 t+0 @400", &[(2.222, 33_333), (4.444, 33_333), (6.667, 33_333), (8.889, 33_333), (11.111, 33_333), (13.333, 33_333), (15.556, 50_000), (17.778, 50_000), (20.0, 50_000)], 400., false),
            ("150/60 3+2 t+0 @400", &[(2.667, 16_667), (5.333, 16_667), (8.0, 16_667), (10.667, 33_333), (13.333, 33_333)], 400., false),
        ];
        for &(label, moves, target, expected) in cases {
            let &(lp, lt) = moves.last().expect("non-empty");
            let (mv, lv) = release_speed(rtl, moves, (lp, lt + 1000));
            assert!(
                (mv - target).abs() <= 60.0 && (lv >= 500.0) == expected,
                "P1-1 {label} (rtl={rtl}): move={mv}, lift={lv}"
            );
        }
        // 180/60 3+1 t+0 early flush must cancel (< 500; prefer_start previously inflated to 800).
        let (_, lv31) = release_speed(rtl, &[(2.222, 16_667), (4.444, 16_667), (6.667, 16_667), (8.889, 25_000)], (8.889, 26_000));
        assert!(lv31 < 500.0, "P1-1 180/60 3+1 t+0 @400 (rtl={rtl}): lift={lv31}");

        // P1-1: Zero 1 us intra-bucket cliff between dt = 0 and dt = 1 us.
        let (v0, _) = release_speed(rtl, &[(4.444, 16_667), (8.889, 16_667), (13.333, 33_333)], (13.333, 34_333));
        let (v1, _) = release_speed(rtl, &[(4.444, 16_667), (8.889, 16_668), (13.333, 33_333)], (13.333, 34_333));
        assert!((v1 - v0).abs() <= 2.0, "P1-1 dt=0->1us cliff (rtl={rtl}): {v0} -> {v1}");

        // P2-2: m==2 multi-frame dwell 2+1 @700 commits (90/60 f0=35k and 180/120 f0=16667).
        let m90 = [(700. / 90., 35_000), (1400. / 90., 35_030), (2100. / 90., 51_667)];
        let (mv90, lv90) = release_speed(rtl, &m90, (2100. / 90., 52_667));
        assert!((mv90 - 700.0).abs() <= 25.0 && lv90 >= 500.0, "P2-2 90/60 f0=35k (rtl={rtl}): {mv90}/{lv90}");

        let m180 = [(700. / 180., 16_667), (1400. / 180., 16_697), (2100. / 180., 25_000)];
        let (mv180, lv180) = release_speed(rtl, &m180, (2100. / 180., 26_000));
        assert!(mv180 >= 500.0 && lv180 >= 500.0, "P2-2 180/120 f0=16667 (rtl={rtl}): {mv180}/{lv180}");

        // Smooth continuity across f0 in 14..36 ms on 2+1.
        let mut prev_v: Option<f32> = None;
        for step in 0..=110u64 {
            let f0 = 14_000 + step * 200;
            let (v, _) = release_speed(rtl, &[(5.0, f0), (10.0, f0 + 30), (15.0, f0 + 16_667)], (15.0, f0 + 17_667));
            if let Some(p) = prev_v {
                assert!((v - p).abs() <= 25.0, "P2-2 2+1 f0={f0} jump (rtl={rtl}): {p} -> {v}");
            }
            prev_v = Some(v);
        }
    }
}

#[test]
fn cubic_s_curves_cosine_bells_and_initial_touch_dwells_track_true_speed() {
    // P1-3: Piecewise S-curves (200->800->200 and 800->200->800) across 60/90/120/240 Hz.
    for &(hz, max_errs) in &[(60.0f64, 6usize), (90.0, 0), (120.0, 0), (240.0, 0)] {
        let dt = 1e6 / hz;
        let mut errs = 0usize;
        for &(v1, v2, v3, expected) in &[(200.0f64, 800.0f64, 200.0f64, false), (800.0, 200.0, 800.0, true)] {
            for &d1 in &[30.0f64, 40.0, 50.0] {
                for &d2 in &[20.0f64, 30.0, 40.0] {
                    for &d3 in &[25.0f64, 30.0, 35.0, 40.0] {
                        let (u1, u2, total) = (d1 * 1000.0, (d1 + d2) * 1000.0, (d1 + d2 + d3) * 1000.0);
                        let mut moves = Vec::new();
                        let mut k = 1u32;
                        while f64::from(k) * dt <= total {
                            let u = f64::from(k) * dt;
                            let p = if u <= u1 {
                                v1 * u
                            } else if u <= u2 {
                                v1 * u1 + v2 * (u - u1)
                            } else {
                                v1 * u1 + v2 * (u2 - u1) + v3 * (u - u2)
                            } / 1e6;
                            moves.push((p as f32, u.round() as u64));
                            k += 1;
                        }
                        let &(lp, lt) = moves.last().expect("non-empty");
                        let (_, lv) = release_speed(false, &moves, (lp, lt + 1000));
                        if (lv >= 500.0) != expected { errs += 1; }
                    }
                }
            }
        }
        assert!(errs <= max_errs, "P1-3 S-curve {hz}Hz: {errs}/72 errs (max {max_errs})");
    }

    // P1-3: Smooth cosine bells ending at 200 dp/s must cancel across 60..500 Hz.
    let mut cos_errs = 0usize;
    for &hz in &[60.0f64, 90.0, 120.0, 240.0, 500.0] {
        let dt = 1e6 / hz;
        for &dur_ms in &[60.0f64, 80.0, 100.0, 120.0, 140.0] {
            let total = dur_ms * 1000.0;
            let mut moves = Vec::new();
            let mut k = 1u32;
            while f64::from(k) * dt <= total + 1.0 {
                let u = (f64::from(k) * dt).min(total);
                let p = (500.0 * u - 300.0 * total / std::f64::consts::TAU * (std::f64::consts::TAU * u / total).sin()) / 1e6;
                moves.push((p as f32, u.round() as u64));
                k += 1;
            }
            let &(lp, lt) = moves.last().expect("non-empty");
            let (_, lv) = release_speed(false, &moves, (lp, lt + 1000));
            if lv >= 500.0 { cos_errs += 1; }
        }
    }
    assert!(cos_errs <= 3, "P1-3 cosine bells: {cos_errs}/25 false commits (max 3)");

    // P1-2: Initial touch-down dwells (15..40 ms) on 60/90/120/125 Hz n=2..3 @700 must commit.
    for rtl in [false, true] {
        for &hz in &[60.0f64, 90.0, 120.0, 125.0] {
            let step = 1e6 / hz;
            let dp = (700.0 / hz) as f32;
            for n_mv in 2..=3u32 {
                for &dwell in &[15_000u64, 20_000, 30_000, 40_000] {
                    let moves: Vec<(f32, u64)> = (1..=n_mv)
                        .map(|i| (dp * i as f32, (dwell as f64 + f64::from(i - 1) * step).round() as u64))
                        .collect();
                    let &(lp, lt) = moves.last().expect("non-empty");
                    let (mv, lv) = release_speed(rtl, &moves, (lp, lt + 1000));
                    assert!(lv >= 500.0, "P1-2 dwell {hz}Hz n={n_mv} d={dwell} (rtl={rtl}): {mv}/{lv}");
                }
            }
        }
    }

    // P1-2: 120/90 @700 t+0 burst stream across 16 phases x 3..=18 samples -> 0/256 misses.
    let (fr, sa) = (1e6 / 90.0, 1e6 / 120.0);
    let mut misses = 0usize;
    for ph in 0..16u32 {
        let ph_us = f64::from(ph) * fr / 16.0;
        for cnt in 3..=18u32 {
            let mut g = gesture_at(false, 500.0);
            let mut last = (0.0f32, 0u64);
            for i in 1..=cnt {
                let t = sa * f64::from(i);
                let r = ((t + ph_us) / fr).ceil() * fr - ph_us;
                last = ((700.0 * t / 1e6) as f32, if r <= 0.0 { fr as u64 } else { r as u64 });
                g.pointer_move(1, edge_x(false, last.0), 100., last.1);
            }
            if !committed(&mut g, edge_x(false, last.0), last.1 + 1000) { misses += 1; }
        }
    }
    assert_eq!(misses, 0, "P1-2 120/90 @700 burst sim: {misses}/256 misses");
}

#[test]
fn windows_integer_ms_smooth_leading_gap_and_near_rate_550_balance() {
    // P1-4a: Windows GetMessageTime integer-ms (15/16/31/32 ms) @550 dp/s <= 3/104 misses.
    let mut win_errs = 0usize;
    for ph in 0..8u64 {
        for cnt in 4..=16u64 {
            let mut g = gesture_at(false, 500.0);
            let mut last = (0.0f32, 0u64);
            for i in 1..=cnt {
                let t = i * 16_667;
                let stamp = ((((t + ph * 15_625 / 8) / 15_625) * 15_625) / 1000) * 1000;
                last = ((550.0 * t as f64 / 1e6) as f32, stamp);
                g.pointer_move(1, edge_x(false, last.0), 100., last.1);
            }
            if !committed(&mut g, edge_x(false, last.0), last.1 + 1000) { win_errs += 1; }
        }
    }
    assert!(win_errs <= 3, "P1-4a Windows integer-ms @550: {win_errs}/104 misses");

    // P1-4b: Smooth leading-gap continuity across lg in 14..42 ms & no fake 2x skip on 40 ms dwell.
    let mut prev_v: Option<f32> = None;
    for step in 0..=280u64 {
        let lg = 14_000 + step * 100;
        let moves = [(8.0, lg), (16.0, lg + 16_667), (24.0, lg + 33_334), (32.0, lg + 66_667), (40.0, lg + 83_334)];
        let (v, _) = release_speed(false, &moves, (40.0, lg + 84_334));
        if let Some(p) = prev_v {
            assert!((v - p).abs() <= 15.0, "P1-4b lg={lg} jump: {p} -> {v}");
        }
        prev_v = Some(v);
    }
    let (mv_dwell, lv_dwell) = release_speed(false, &[(8.0, 40_000), (16.0, 56_667), (24.0, 73_334), (32.0, 81_667)], (32.0, 82_667));
    assert!((mv_dwell - 480.0).abs() <= 20.0 && lv_dwell < 500.0, "P1-4b 40ms dwell+early: {mv_dwell}/{lv_dwell}");

    // P2-4: Near-display-rate @550 (55/60, 58/60, 85/90, 110/120, 115/120) each <= 4/104 misses.
    for &(disp, sens) in &[(60.0f64, 55.0f64), (60.0, 58.0), (90.0, 85.0), (120.0, 110.0), (120.0, 115.0)] {
        let (fr, sa) = (1e6 / disp, 1e6 / sens);
        let mut errs = 0usize;
        for ph in 0..8u32 {
            let ph_us = f64::from(ph) * fr / 8.0;
            for cnt in 4..=16u32 {
                let mut g = gesture_at(false, 500.0);
                let mut last = (0.0f32, 0u64);
                for i in 1..=cnt {
                    let t = sa * f64::from(i);
                    let r = ((t + ph_us) / fr).ceil() * fr - ph_us;
                    last = ((550.0 * t / 1e6) as f32, if r <= 0.0 { fr as u64 } else { r as u64 });
                    g.pointer_move(1, edge_x(false, last.0), 100., last.1);
                }
                if !committed(&mut g, edge_x(false, last.0), last.1 + 1000) { errs += 1; }
            }
        }
        assert!(errs <= 4, "P2-4 {sens}/{disp}Hz @550: {errs}/104 misses");
    }
}

#[test]
fn all_one_us_cliffs_1x_dpr_slow_drags_vsync_dups_and_high_rate_800_mc() {
    for rtl in [false, true] {
        // P1-5 #1: len==1 lift anchor continuity across tail.us - origin_tail.us == 8_000 us.
        let (_, a0) = release_speed(rtl, &[(1.0, 7_500), (7.0, 15_499)], (7.0, 16_499));
        let (_, a1) = release_speed(rtl, &[(1.0, 7_500), (7.0, 15_500)], (7.0, 16_500));
        assert!((a1 - a0).abs() <= 2.0, "P1-5 #1a 15499->15500 (rtl={rtl}): {a0} -> {a1}");

        let (_, b0) = release_speed(rtl, &[(1.0, 4_000), (7.0, 11_999)], (7.0, 12_999));
        let (_, b1) = release_speed(rtl, &[(1.0, 4_000), (7.0, 12_000)], (7.0, 13_000));
        assert!((b1 - b0).abs() <= 2.0, "P1-5 #1b 11999->12000 (rtl={rtl}): {b0} -> {b1}");

        // P1-5 #2 & P2-3: b_span continuity across 0..7_900 us (incl. 3_999 -> 4_000 us).
        let (c0, _) = release_speed(rtl, &[(1.0, 10_000), (2.0, 35_000), (12.0, 38_999)], (12.0, 39_999));
        let (c1, _) = release_speed(rtl, &[(1.0, 10_000), (2.0, 35_000), (12.0, 39_000)], (12.0, 40_000));
        assert!((c1 - c0).abs() <= 5.0, "P1-5 #2a 38999->39000 (rtl={rtl}): {c0} -> {c1}");

        let (d0, _) = release_speed(rtl, &[(1.0, 10_000), (2.0, 20_000), (3.0, 60_000), (13.0, 63_999)], (13.0, 64_999));
        let (d1, _) = release_speed(rtl, &[(1.0, 10_000), (2.0, 20_000), (3.0, 60_000), (13.0, 64_000)], (13.0, 65_000));
        assert!((d1 - d0).abs() <= 5.0, "P1-5 #2b 63999->64000 (rtl={rtl}): {d0} -> {d1}");

        if !rtl {
            let mut prev_bs: Option<f32> = None;
            for step in 0..=158u64 {
                let bs = step * 50;
                let (v, _) = release_speed(false, &[(1.0, 10_000), (2.0, 20_000), (3.0, 60_000), (13.0, 60_000 + bs)], (13.0, 61_000 + bs));
                if let Some(p) = prev_bs {
                    assert!((v - p).abs() <= 100.0, "P1-5 #2b 50us-step cliff at bs={bs}: {p} -> {v}");
                }
                prev_bs = Some(v);
            }
        }

        // P2-1 & P1-5 #3: 1x DPR slow drags & single vsync duplicates preserve speed without cliff.
        let dpr50: Vec<(f32, u64)> = (1..=20u32)
            .map(|i| ((50.0 * f64::from(i) / 60.0).round() as f32, (f64::from(i) * 1e6 / 60.0).round() as u64))
            .collect();
        let &(lp, lt) = dpr50.last().expect("non-empty");
        let (mv50, _) = release_speed(rtl, &dpr50, (lp, lt + 1000));
        assert!((35.0..=65.0).contains(&mv50), "P2-1 1xDPR 60Hz @50 (rtl={rtl}): got {mv50}");

        for &hz in &[90.0f64, 144.0] {
            let dpr75: Vec<(f32, u64)> = (1..=24u32)
                .map(|i| ((75.0 * f64::from(i) / hz).round() as f32, (f64::from(i) * 1e6 / hz).round() as u64))
                .collect();
            let &(ep, et) = dpr75.last().expect("non-empty");
            let (mv75, _) = release_speed(rtl, &dpr75, (ep, et + 1000));
            assert!((mv75 - 75.0).abs() <= 15.0, "P2-1 1xDPR {hz}Hz @75 (rtl={rtl}): got {mv75}");
        }

        let mut dup120: Vec<(f32, u64)> = (1..=6u32)
            .map(|i| ((1200.0 * f64::from(i) / 120.0) as f32, (f64::from(i) * 1e6 / 120.0).round() as u64))
            .collect();
        let &(dp_l, dt_l) = dup120.last().expect("non-empty");
        dup120.push((dp_l, dt_l + 8_333));
        let (mv_dup, lv_dup) = release_speed(rtl, &dup120, (dp_l, dt_l + 9_333));
        assert!((mv_dup - 1200.0).abs() <= 30.0 && lv_dup >= 500.0, "P2-1 120Hz 1200+dup (rtl={rtl}): {mv_dup}/{lv_dup}");

        let (s0, _) = release_speed(rtl, &[(1.0, 10_000), (1.0, 57_999), (11.0, 66_332)], (11.0, 67_332));
        let (s1, _) = release_speed(rtl, &[(1.0, 10_000), (1.0, 58_000), (11.0, 66_333)], (11.0, 67_333));
        assert!((s1 - s0).abs() <= 2.0, "P1-5 #3 57999->58000 cliff (rtl={rtl}): {s0} -> {s1}");
    }

    // P3-2: 120/240 Hz +-5 ms @800 dp/s MC (1000 trials each) -> 0 missed commits.
    let mut rng = 0xD1B5_4A32_D192_ED03u64;
    let mut next_unit = || -> f64 {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        ((rng >> 11) as f64) * (1.0 / ((1u64 << 53) as f64))
    };
    for &hz in &[120.0f64, 240.0] {
        let step = 1e6 / hz;
        let frames = (140_000.0 / step).round() as u32;
        let mut misses = 0usize;
        for trial in 0..1000usize {
            let rtl = trial % 2 == 1;
            let mut g = gesture_at(rtl, 500.0);
            let (mut last_t, mut last_p) = (0u64, 0.0f32);
            for i in 1..=frames {
                let t_true = f64::from(i) * step;
                let p = (800.0 * t_true / 1e6) as f32;
                let t_obs = ((t_true + (next_unit() * 2.0 - 1.0) * 5_000.0).round().max((last_t + 1) as f64)) as u64;
                last_t = t_obs;
                last_p = p;
                g.pointer_move(1, edge_x(rtl, p), 100., t_obs);
            }
            if !committed(&mut g, edge_x(rtl, last_p), last_t + 1000) { misses += 1; }
        }
        assert_eq!(misses, 0, "P3-2 {hz}Hz 800 +-5ms: {misses}/1000 missed commits");
    }

    // Zero heap allocations across degree-2+3 curvature, smooth b.first, and leading-gap paths.
    let (outcome, allocs) = nativeview_test_support::count_allocs(|| {
        let mut g = gesture_at(false, 500.0);
        for &(p, us) in &[(1.0, 10_000), (2.0, 20_000), (3.0, 60_000), (13.0, 63_000)] {
            std::hint::black_box(g.pointer_move(1, edge_x(false, p), 100., us));
        }
        g.pointer_up(1, edge_x(false, 13.0), 100., 64_000)
    });
    assert_eq!((outcome, allocs), (EdgeSwipeOutcome::Committed, 0));
}
