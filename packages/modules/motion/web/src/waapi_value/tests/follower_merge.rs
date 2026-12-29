//! Pillar 3 tests: spring followers tracking animated sources (finite, sequences, derived,
//! nested springs, infinite limit cycles, interruption, reduced motion) and merged compositor
//! transform channels (`translate`, `scale`, `rotate`, `transform`, `perspective`, authored
//! matrix merge, dual-infinite fallback).

use nativeview_motion::value::{
    with_delay, with_repeat, with_sequence, with_timing, MotionChannel, MotionValueId, Repeat,
    ScalarMapping,
};
use nativeview_motion::{EasingCurve, MotionPreference, MotionValues, SpringSpec};
use nativeview_tables::transform::Transform2D;

use super::*;

#[test]
fn spring_follower_of_animated_source_matches_native_120hz_trajectory() {
    let native = MotionValues::new();
    let nx = native.create(0.0);
    let nf = native.spring(nx, SpringSpec::gentle());

    let web = MotionValues::new();
    let wx = web.create(0.0);
    let wf = web.spring(wx, SpringSpec::gentle());

    let anim = with_timing(200.0, 400, EasingCurve::EaseInOut);
    nx.animate(anim);
    wx.animate(anim);

    let (plan, seek_ms) = web
        .with_arena_ref(|a| compile_waapi_value(a, wf.id(), &ValueChain::default()))
        .expect("follower plan");
    assert_eq!(seek_ms, 0.0);
    assert_eq!(plan.tracks.len(), 1);
    assert_eq!(plan.end, Some(WaapiValue::Scalar(200.0)));
    assert!(plan.total_ms > 450.0, "must include settle tail past 400ms source: {}", plan.total_ms);

    // At 200ms (source at 100), follower must lag well behind 100 and match 120Hz native stepping.
    let mut t_s = 0.0_f32;
    let dt = 1.0 / 120.0;
    let mut max_err = 0.0_f32;
    while t_s < (plan.total_ms as f32 / 1000.0) + 0.1 {
        let n_val = nf.get();
        let w_val = play(&plan, f64::from(t_s) * 1000.0);
        max_err = max_err.max((n_val - w_val).abs());
        if (t_s - 0.2).abs() < 0.005 {
            assert!(w_val > 10.0 && w_val < 90.0, "lagging mid-flight at 200ms: {w_val}");
        }
        native.tick(dt);
        t_s += dt;
    }
    assert!(max_err < 1.5, "compiled WAAPI follower tracks 120Hz native within 1.5px, max_err={max_err}");
}

#[test]
fn spring_follower_handles_sequence_delay_derived_and_nested_springs() {
    let native = MotionValues::new();
    let nx = native.create(0.0);
    let nd = native.derived(nx, ScalarMapping::Affine { scale: 2.0, offset: 10.0 });
    let nf1 = native.spring(nd, SpringSpec::snappy());
    let nf2 = native.spring(nf1, SpringSpec::gentle());

    let web = MotionValues::new();
    let wx = web.create(0.0);
    let wd = web.derived(wx, ScalarMapping::Affine { scale: 2.0, offset: 10.0 });
    let wf1 = web.spring(wd, SpringSpec::snappy());
    let wf2 = web.spring(wf1, SpringSpec::gentle());

    let seq = with_sequence([
        with_delay(80, with_timing(50.0, 200, EasingCurve::Linear)),
        with_timing(100.0, 200, EasingCurve::EaseOut),
    ]);
    nx.animate(seq);
    wx.animate(seq);

    let (plan, _) = web
        .with_arena_ref(|a| compile_waapi_value(a, wf2.id(), &ValueChain::default()))
        .expect("nested spring follower plan");
    assert_eq!(plan.end, Some(WaapiValue::Scalar(210.0)));

    let dt = 1.0 / 120.0;
    let mut t_s = 0.0_f32;
    let mut max_err = 0.0_f32;
    while t_s < 1.4 {
        let err = (nf2.get() - play(&plan, f64::from(t_s) * 1000.0)).abs();
        max_err = max_err.max(err);
        native.tick(dt);
        t_s += dt;
    }
    assert!(max_err < 2.0, "nested spring(spring(derived(seq))) max_err={max_err}");
}

#[test]
fn spring_follower_of_infinite_repeat_compiles_intro_plus_periodic_limit_cycle() {
    let values = MotionValues::new();
    let x = values.create(0.0);
    let f = values.spring(x, SpringSpec::snappy());
    x.animate(with_repeat(with_timing(100.0, 300, EasingCurve::EaseInOut), Repeat::Infinite, true));

    let (plan, seek_ms) = values
        .with_arena_ref(|a| compile_waapi_value(a, f.id(), &ValueChain::default()))
        .expect("infinite follower plan");
    assert_eq!(seek_ms, 0.0);
    assert_eq!(plan.end, None);
    assert_eq!(plan.total_ms, f64::INFINITY);
    let last = plan.tracks.last().expect("loop track");
    assert_eq!(last.iterations, f64::INFINITY);
    assert!((last.duration_ms - 600.0).abs() < 1e-2, "alternate 300ms has 600ms full period: {}", last.duration_ms);
    // Seamless loop seam: end keyframe matches start keyframe.
    assert_eq!(
        last.keyframes.first().map(|k| k.value),
        last.keyframes.last().map(|k| k.value),
    );

    // Compare limit cycle at t = 2.4s..3.0s against 120Hz native stepping.
    let dt = 1.0 / 120.0;
    for _ in 0..288 {
        values.tick(dt);
    }
    let mut max_err = 0.0_f32;
    for step in 0..72 {
        let t_ms = (288 + step) as f64 * (1000.0 / 120.0);
        let err = (f.get() - play(&plan, t_ms)).abs();
        max_err = max_err.max(err);
        values.tick(dt);
    }
    assert!(max_err < 2.5, "infinite follower limit cycle matches native stepping: max_err={max_err}");
}

#[test]
fn spring_follower_reduced_motion_snaps_without_overshoot() {
    let values = MotionValues::new();
    values.set_preference(MotionPreference::Reduce);
    let x = values.create(0.0);
    let f = values.spring(x, SpringSpec::bouncy());
    x.animate(with_timing(100.0, 300, EasingCurve::Linear));
    assert_eq!(x.get(), 100.0);
    assert_eq!(f.get(), 100.0);
    let plan = values.with_arena_ref(|a| compile_waapi_value(a, f.id(), &ValueChain::default()));
    assert!(plan.is_none(), "reduced-motion snap requires no active WAAPI track");
}

#[test]
fn merge_transform_group_static_and_single_channel_passthrough() {
    let r0 = MotionValueId(0);
    let r1 = MotionValueId(1);
    let static_out = merge_transform_group(
        TransformGroupKind::Translate,
        &[
            ChannelInput { channel: MotionChannel::TranslateX, root: r0, current: 12.0, active: None },
            ChannelInput { channel: MotionChannel::TranslateY, root: r1, current: -8.0, active: None },
        ],
    );
    assert_eq!(
        static_out,
        MergeOutcome::StaticHold { property: "translate", value: "12px -8px".to_owned() },
    );

    // Single infinite alternate channel + static Y preserves native `iterations: Infinity` & `Alternate`.
    let active_x = with_repeat(with_timing(40.0, 200, EasingCurve::Linear), Repeat::Infinite, true)
        .start(0.0, 0.0, FULL);
    let plan_x = compile_waapi_track(&active_x, &ValueChain::default());
    let single = merge_transform_group(
        TransformGroupKind::Translate,
        &[
            ChannelInput { channel: MotionChannel::TranslateX, root: r0, current: 0.0, active: Some((plan_x, 35.0)) },
            ChannelInput { channel: MotionChannel::TranslateY, root: r1, current: 15.0, active: None },
        ],
    );
    match single {
        MergeOutcome::Composited { property, tracks, seek_ms, .. } => {
            assert_eq!(property, "translate");
            assert_eq!(seek_ms, 35.0);
            assert_eq!(tracks.len(), 1);
            assert_eq!(tracks[0].iterations, f64::INFINITY);
            assert_eq!(tracks[0].direction, WaapiDirection::Alternate);
            assert_eq!(tracks[0].keyframes[0].1, "0px 15px");
            assert_eq!(tracks[0].keyframes.last().unwrap().1, "40px 15px");
        }
        other => panic!("expected Composited passthrough, got {other:?}"),
    }
}

#[test]
fn merge_transform_group_unifies_multi_axis_different_durations_and_authored_transforms() {
    let r0 = MotionValueId(0);
    let r1 = MotionValueId(1);
    let ax = with_timing(100.0, 200, EasingCurve::Linear).start(0.0, 0.0, FULL);
    let ay = with_delay(100, with_timing(200.0, 300, EasingCurve::Linear)).start(0.0, 0.0, FULL);
    let px = compile_waapi_track(&ax, &ValueChain::default());
    let py = compile_waapi_track(&ay, &ValueChain::default());

    let merged = merge_transform_group(
        TransformGroupKind::Translate,
        &[
            ChannelInput { channel: MotionChannel::TranslateX, root: r0, current: 0.0, active: Some((px.clone(), 0.0)) },
            ChannelInput { channel: MotionChannel::TranslateY, root: r1, current: 0.0, active: Some((py.clone(), 0.0)) },
        ],
    );
    match merged {
        MergeOutcome::Composited { property, tracks, hold_value, total_ms, seek_ms } => {
            assert_eq!(property, "translate");
            assert_eq!(seek_ms, 0.0);
            assert_eq!(tracks.len(), 1);
            assert!((total_ms - 400.0).abs() < 1e-3);
            assert_eq!(hold_value, "100px 200px");
            // Check exact intermediate keyframes at 100ms (offset 0.25) and 200ms (offset 0.5).
            assert!(tracks[0].keyframes.iter().any(|(o, v)| (*o - 0.25).abs() < 1e-4 && v == "50px 0px"));
            assert!(
                tracks[0].keyframes.iter().any(|(o, v)| (*o - 0.5).abs() < 1e-4 && v.starts_with("100px 66.66")),
                "{:?}",
                tracks[0].keyframes
            );
        }
        other => panic!("expected Composited merged track, got {other:?}"),
    }

    // Authored Transform2D (with skew + rotate) merges with bound TranslateX & ScaleY onto `transform`.
    let authored = Transform2D { rotate_deg: 15.0, skew_x: 5.0, ..Transform2D::IDENTITY };
    let asy = with_timing(2.0, 200, EasingCurve::Linear).start(1.0, 0.0, FULL);
    let psy = compile_waapi_track(&asy, &ValueChain::default());
    let authored_merged = merge_transform_group(
        TransformGroupKind::Authored(authored),
        &[
            ChannelInput { channel: MotionChannel::TranslateX, root: r0, current: 0.0, active: Some((px, 0.0)) },
            ChannelInput { channel: MotionChannel::ScaleY, root: r1, current: 1.0, active: Some((psy, 0.0)) },
        ],
    );
    match authored_merged {
        MergeOutcome::Composited { property, tracks, hold_value, .. } => {
            assert_eq!(property, "transform");
            assert_eq!(tracks.len(), 1);
            assert_eq!(tracks[0].keyframes[0].1, "translate(0px,0px) scale(1.00000,1.00000) rotate(15deg) skewX(5deg)");
            assert_eq!(hold_value, "translate(100px,0px) scale(1.00000,2.00000) rotate(15deg) skewX(5deg)");
        }
        other => panic!("expected Composited authored transform, got {other:?}"),
    }
}

#[test]
fn merge_transform_group_infinite_combinations_and_incompatible_fallback() {
    let r0 = MotionValueId(0);
    let r1 = MotionValueId(1);
    let inf_300 = compile_waapi_track(
        &with_repeat(with_timing(50.0, 300, EasingCurve::Linear), Repeat::Infinite, false).start(0.0, 0.0, FULL),
        &ValueChain::default(),
    );
    let fin_200 = compile_waapi_track(
        &with_timing(20.0, 200, EasingCurve::Linear).start(0.0, 0.0, FULL),
        &ValueChain::default(),
    );
    // 1 infinite + 1 finite -> finite intro (200ms) + infinite loop (300ms) on `translate`.
    // Verify exact sawtooth keyframes (never collapsed to 0 -> 0 and interior wrap emits step pair).
    match merge_transform_group(
        TransformGroupKind::Translate,
        &[
            ChannelInput { channel: MotionChannel::TranslateX, root: r0, current: 0.0, active: Some((inf_300.clone(), 0.0)) },
            ChannelInput { channel: MotionChannel::TranslateY, root: r1, current: 0.0, active: Some((fin_200, 0.0)) },
        ],
    ) {
        MergeOutcome::Composited { property, tracks, total_ms, .. } => {
            assert_eq!(property, "translate");
            assert_eq!(total_ms, f64::INFINITY);
            assert_eq!(tracks.len(), 2);
            assert!((tracks[0].duration_ms - 200.0).abs() < 1e-3);
            assert!((tracks[1].delay_ms - 200.0).abs() < 1e-3);
            assert_eq!(tracks[1].iterations, f64::INFINITY);
            assert!((tracks[1].duration_ms - 300.0).abs() < 1e-3);
            // Loop window is [200ms, 500ms] with sawtooth wrap at 300ms (offset 1/3):
            // must ramp 33.33 -> 50px, step instantaneously to 0px, then ramp 0 -> 33.33px!
            let kfs = &tracks[1].keyframes;
            assert!(kfs.iter().any(|(_, v)| v.starts_with("50px ")), "sawtooth peak preserved: {kfs:?}");
            assert!(kfs.iter().any(|(_, v)| v.starts_with("0px ")), "sawtooth reset preserved: {kfs:?}");
            let has_step_pair = kfs.windows(2).any(|w| {
                (w[0].0 - w[1].0).abs() < 1e-4 && w[0].1.starts_with("50px ") && w[1].1.starts_with("0px ")
            });
            assert!(has_step_pair, "interior sawtooth wrap must emit duplicate-offset step pair: {kfs:?}");
        }
        other => panic!("expected intro + infinite loop, got {other:?}"),
    }

    // Matching dual-infinite sawtooth periods (300ms + 300ms) -> single merged infinite track
    // ramping 0px 0px -> 50px 50px (NOT collapsed to 0px 0px -> 0px 0px!).
    match merge_transform_group(
        TransformGroupKind::Translate,
        &[
            ChannelInput { channel: MotionChannel::TranslateX, root: r0, current: 0.0, active: Some((inf_300.clone(), 0.0)) },
            ChannelInput { channel: MotionChannel::TranslateY, root: r1, current: 0.0, active: Some((inf_300.clone(), 0.0)) },
        ],
    ) {
        MergeOutcome::Composited { tracks, .. } => {
            assert_eq!(tracks.len(), 1);
            assert_eq!(tracks[0].iterations, f64::INFINITY);
            assert_eq!(tracks[0].keyframes.first().unwrap().1, "0px 0px");
            assert_eq!(tracks[0].keyframes.last().unwrap().1, "50px 50px");
        }
        other => panic!("expected matching dual-infinite merge, got {other:?}"),
    }

    // Incompatible dual-infinite periods (300ms vs 470ms) -> FallbackCustomProps.
    let inf_470 = compile_waapi_track(
        &with_repeat(with_timing(50.0, 470, EasingCurve::Linear), Repeat::Infinite, false).start(0.0, 0.0, FULL),
        &ValueChain::default(),
    );
    assert_eq!(
        merge_transform_group(
            TransformGroupKind::Translate,
            &[
                ChannelInput { channel: MotionChannel::TranslateX, root: r0, current: 0.0, active: Some((inf_300, 0.0)) },
                ChannelInput { channel: MotionChannel::TranslateY, root: r1, current: 0.0, active: Some((inf_470, 0.0)) },
            ],
        ),
        MergeOutcome::FallbackCustomProps,
    );
}

#[test]
fn large_dt_and_concurrent_infinite_plus_finite_sources_never_stall_or_drop_time() {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    let values = MotionValues::new();
    let inf_src = values.create(0.0);
    let _inf_f = values.spring(inf_src, SpringSpec::snappy());
    let fin_src = values.create(0.0);
    let fin_f = values.spring(fin_src, SpringSpec::snappy());
    let done = Arc::new(AtomicBool::new(false));
    let done_flag = Arc::clone(&done);
    inf_src.animate(with_repeat(with_timing(100.0, 500, EasingCurve::Linear), Repeat::Infinite, true));
    fin_src.animate_with_on_complete(with_timing(250.0, 25_000, EasingCurve::Linear), move |ok| {
        if ok {
            done_flag.store(true, Ordering::SeqCst);
        }
    });
    // 30s jump with concurrent infinite source must advance finite 25s source to completion!
    values.tick(30.0);
    assert!(done.load(Ordering::SeqCst), "finite 25s source must complete after 30s tick");
    assert!((fin_src.get() - 250.0).abs() < 1e-3);
    assert!((fin_f.get() - 250.0).abs() < 1.0);

    // Huge dt >= 2^18 (where `remaining -= 1/120` previously stalled in an f32 infinite loop).
    values.tick(300_000.0);
    assert!(inf_src.get().is_finite());
}

#[test]
fn spring_follower_large_infinite_period_and_non_converged_intro_stay_bounded_and_monotonic() {
    // 1. Period `u32::MAX` ms and `600_000` ms must terminate immediately without OOM or float stall.
    for period_ms in [600_000u32, u32::MAX] {
        let values = MotionValues::new();
        let x = values.create(0.0);
        let f = values.spring(x, SpringSpec::snappy());
        x.animate(with_repeat(with_timing(100.0, period_ms, EasingCurve::Linear), Repeat::Infinite, false));
        let (plan, _) = values
            .with_arena_ref(|a| compile_waapi_value(a, f.id(), &ValueChain::default()))
            .expect("bounded infinite follower");
        assert!(!plan.tracks.is_empty());
        for tr in &plan.tracks {
            assert!(tr.keyframes.len() <= 100);
            for w in tr.keyframes.windows(2) {
                assert!(w[0].offset <= w[1].offset && w[1].offset <= 1.0);
            }
        }
    }

    // 2. Very underdamped spring that doesn't converge within MAX_LIMIT_CYCLES must keep intro
    //    strictly monotonic with timestamps <= cycle_start_t (no clamped-to-1.0 tail corruption).
    let values = MotionValues::new();
    let x = values.create(0.0);
    let underdamped = SpringSpec {
        stiffness: 100.0,
        damping: 0.2,
        mass: 1.0,
        rest_displacement: 0.001,
        rest_velocity: 0.001,
    };
    let f = values.spring(x, underdamped);
    x.animate(with_repeat(with_timing(100.0, 200, EasingCurve::Linear), Repeat::Infinite, true));
    let (plan, _) = values
        .with_arena_ref(|a| compile_waapi_value(a, f.id(), &ValueChain::default()))
        .expect("underdamped infinite follower");
    assert_eq!(plan.tracks.len(), 2);
    let intro = &plan.tracks[0];
    let loop_tr = &plan.tracks[1];
    assert!((intro.duration_ms - loop_tr.delay_ms).abs() < 1e-2);
    let clamped_ones = intro.keyframes.iter().filter(|k| (k.offset - 1.0).abs() < 1e-9).count();
    assert_eq!(clamped_ones, 1, "intro must not append post-cycle_start_t samples clamped to offset 1.0");
}

#[test]
fn nested_spring_follower_tracks_static_set_through_upstream_spring() {
    let values = MotionValues::new();
    let x = values.create(0.0);
    let f1 = values.spring(x, SpringSpec::snappy());
    let f2 = values.spring(f1, SpringSpec::gentle());
    x.set(100.0);
    let (plan, _) = values
        .with_arena_ref(|a| compile_waapi_value(a, f2.id(), &ValueChain::default()))
        .expect("nested spring follower must compile on static upstream set");
    assert_eq!(plan.end, Some(WaapiValue::Scalar(100.0)));
    assert!(plan.total_ms > 100.0);
    assert_eq!(plan.tracks[0].keyframes.last().unwrap().value, WaapiValue::Scalar(100.0));
}

#[test]
fn merge_transform_group_does_not_freeze_past_iteration_32() {
    let r0 = MotionValueId(0);
    let r1 = MotionValueId(1);
    let rep_100 = compile_waapi_track(
        &with_repeat(with_timing(60.0, 200, EasingCurve::Linear), Repeat::Finite(100), true)
            .start(0.0, 0.0, FULL),
        &ValueChain::default(),
    );
    let fin_100 = compile_waapi_track(
        &with_timing(20.0, 100, EasingCurve::Linear).start(0.0, 0.0, FULL),
        &ValueChain::default(),
    );
    // Start merge at iteration 50 (elapsed = 10_000 ms out of 20_000 ms): must emit live keyframes!
    match merge_transform_group(
        TransformGroupKind::Translate,
        &[
            ChannelInput { channel: MotionChannel::TranslateX, root: r0, current: 0.0, active: Some((rep_100, 10_000.0)) },
            ChannelInput { channel: MotionChannel::TranslateY, root: r1, current: 0.0, active: Some((fin_100, 0.0)) },
        ],
    ) {
        MergeOutcome::Composited { tracks, .. } => {
            assert_eq!(tracks.len(), 1);
            assert!(
                tracks[0].keyframes.len() > 20,
                "must emit interior keyframes past iteration 32, got {}",
                tracks[0].keyframes.len()
            );
            assert!(
                tracks[0].keyframes.iter().any(|(_, v)| v.starts_with("60px ")),
                "must still visit 60px peaks past iteration 50"
            );
        }
        other => panic!("expected Composited track past iter 50, got {other:?}"),
    }
}
