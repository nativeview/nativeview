//! Strict `CountingAlloc` zero-allocation guards (`[INV:bench-and-alloc-guards]`) proving all
//! `nativeview-physics` solvers perform zero heap allocations.

use std::hint::black_box;
use std::sync::Mutex;

use nativeview_physics::{
    alpha_compensated_crossfade, compensated_border_radius, evaluate_keyframes,
    inverse_child_scale, pressure_to_stroke_width, sample_decay_waapi_stops,
    sample_spring_waapi_stops, FlipFlight4D, WaapiStop, tilt_to_azimuth_altitude, CubicBezier, DecaySpec,
    DecayState, EasingCurve, FlipTransform, HeroRect, KeyframeStop, LinearCurve, LinearStop,
    PalmRejectionConfig, PalmRejectionFilter, PredictedStylusSample, PredictedTouchSample,
    RubberBandSpec, ScrollTimeline, SmoothWheelSpec, SpringSpec, SpringState, StepPosition,
    StylusPredictorConfig, StylusSample, StylusStrokePredictor, TouchInputPredictor,
    TouchInputPredictorConfig, VelocityTracker, VelocityTrackerConfig, ViewTimeline,
    ViewTimelineRange, VrrFramePacer, VrrFramePacerConfig, VrrFrameRateRange, VrrTier,
};
use nativeview_test_support::{assert_counts_only_this_thread, count_allocs};

nativeview_test_support::install_counting_allocator!();

static TEST_LOCK: Mutex<()> = Mutex::new(());

const fn assert_copy<T: Copy>() {}

const _: () = {
    assert_copy::<CubicBezier>();
    assert_copy::<DecaySpec>();
    assert_copy::<DecayState>();
    assert_copy::<EasingCurve>();
    assert_copy::<LinearStop>();
    assert_copy::<LinearCurve>();
    assert_copy::<RubberBandSpec>();
    assert_copy::<SmoothWheelSpec>();
    assert_copy::<SpringSpec>();
    assert_copy::<SpringState>();
    assert_copy::<StepPosition>();
    assert_copy::<VelocityTracker>();
    assert_copy::<VelocityTrackerConfig>();
    assert_copy::<ScrollTimeline>();
    assert_copy::<ViewTimeline>();
    assert_copy::<ViewTimelineRange>();
    assert_copy::<KeyframeStop>();
    assert_copy::<HeroRect>();
    assert_copy::<FlipTransform>();
    assert_copy::<FlipFlight4D>();
    assert_copy::<WaapiStop>();
    assert_copy::<StylusSample>();
    assert_copy::<PredictedStylusSample>();
    assert_copy::<StylusPredictorConfig>();
    assert_copy::<StylusStrokePredictor>();
    assert_copy::<PalmRejectionConfig>();
    assert_copy::<PalmRejectionFilter>();
    assert_copy::<VrrTier>();
    assert_copy::<VrrFrameRateRange>();
    assert_copy::<VrrFramePacerConfig>();
    assert_copy::<VrrFramePacer>();
    assert_copy::<PredictedTouchSample>();
    assert_copy::<TouchInputPredictorConfig>();
    assert_copy::<TouchInputPredictor>();
};

#[test]
fn counting_alloc_positive_probe_and_thread_isolation() {
    let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let (buf, allocs) = count_allocs(|| black_box(vec![1u8; 64]));
    drop(buf);
    assert!(allocs >= 1, "CountingAlloc positive probe failed (got {allocs})");
    assert_counts_only_this_thread();
}

#[test]
fn all_physics_solvers_are_strictly_zero_alloc() {
    let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());

    // Pre-warm an interned LinearCurve and its wire bytes outside `count_allocs` so steady-state
    // evaluate + repeat intern / wire-decode prove strictly 0 heap allocations.
    static STATIC_LINEAR: [LinearStop; 4] = [
        LinearStop::new(0.0, 0.0),
        LinearStop::new(0.25, 0.5),
        LinearStop::new(0.75, 0.5),
        LinearStop::new(1.0, 1.0),
    ];
    let warm_stops = [
        LinearStop::new(0.0, 0.0),
        LinearStop::new(0.2, -0.1),
        LinearStop::new(0.8, 1.2),
        LinearStop::new(1.0, 1.0),
    ];
    let warm_linear = LinearCurve::intern(&warm_stops);
    let warm_words: [u32; 8] = [
        0.0f32.to_bits(), 0.0f32.to_bits(),
        0.2f32.to_bits(), (-0.1f32).to_bits(),
        0.8f32.to_bits(), 1.2f32.to_bits(),
        1.0f32.to_bits(), 1.0f32.to_bits(),
    ];
    let mut warm_bytes = [0u8; 32];
    for (i, w) in warm_words.iter().enumerate() {
        warm_bytes[i * 4..(i + 1) * 4].copy_from_slice(&w.to_ne_bytes());
    }

    let (checksum, allocs) = count_allocs(|| {
        let mut acc = 0.0_f32;

        // 1. Springs across all three damping regimes + retargeting.
        for spec in [
            SpringSpec::bouncy(),
            SpringSpec::from_omega(18.0),
            SpringSpec::from_damping_ratio(1.8, 0.35),
            SpringSpec::from_duration_bounce(0.35, 0.25),
            SpringSpec::snappy(),
            SpringSpec::gentle(),
            SpringSpec::stiff(),
        ] {
            let mut st = SpringState::new(0.0, 100.0);
            for i in 0..120 {
                if i == 20 {
                    st.retarget(25.0);
                }
                if st.step(black_box(&spec), black_box(1.0 / 120.0)) {
                    break;
                }
            }
            acc += st.value + spec.settle_duration_s();
        }

        // 2. Exponential decay stepping, boundary hit-time, and projection inversion.
        for decay in [DecaySpec::apple(), DecaySpec::android(), DecaySpec::desktop()] {
            let dist = decay.projected_distance(black_box(1800.0));
            let v0 = decay.initial_velocity_for_distance(black_box(dist));
            let hit = decay.time_to_reach(0.0, v0, dist * 0.5).unwrap_or(0.0);
            let mut st = DecayState::new(0.0, v0);
            for _ in 0..120 {
                if st.step(black_box(&decay), black_box(1.0 / 120.0)) {
                    break;
                }
            }
            acc += st.value + hit + decay.stop_time_s(v0);
        }

        // 3. Rubber-band forward + inverse.
        let rb = RubberBandSpec::APPLE;
        for raw in [-300.0_f32, -45.0, 45.0, 300.0] {
            let vis = rb.forward(black_box(raw), black_box(400.0));
            acc += rb.inverse(black_box(vis), black_box(400.0));
        }

        // 4. Smooth wheel stepping.
        let wheel = SmoothWheelSpec::apple();
        let mut wpos = 0.0_f32;
        for _ in 0..120 {
            let (next, settled) = wheel.step(wpos, black_box(200.0), black_box(1.0 / 120.0));
            wpos = next;
            if settled {
                break;
            }
        }
        acc += wpos;

        // 5. Velocity tracker (both record_dt and record_at).
        let mut scroll_vt = VelocityTracker::new(VelocityTrackerConfig::SCROLL);
        let mut drag_vt = VelocityTracker::new(VelocityTrackerConfig::DRAG);
        drag_vt.start(1000);
        for i in 1..=64u64 {
            scroll_vt.record_dt(black_box(10.0), 8);
            drag_vt.record_at(black_box(-12.0), 1000 + i * 8);
        }
        acc += scroll_vt.velocity() + drag_vt.velocity_at(1520);

        // 6. CubicBezier & EasingCurve (including Step & Spring).
        for curve in [
            EasingCurve::Linear,
            EasingCurve::Ease,
            EasingCurve::EaseIn,
            EasingCurve::EaseOut,
            EasingCurve::EaseInOut,
            EasingCurve::from_bezier(CubicBezier::new(0.34, 1.56, 0.64, 1.0)),
            EasingCurve::steps(6, StepPosition::JumpEnd),
            EasingCurve::steps(6, StepPosition::JumpStart),
            EasingCurve::steps(6, StepPosition::JumpNone),
            EasingCurve::steps(6, StepPosition::JumpBoth),
            EasingCurve::Spring(SpringSpec::bouncy()),
            EasingCurve::linear_stops_static(&STATIC_LINEAR),
            EasingCurve::LinearStops(warm_linear),
        ] {
            for i in 0..=10 {
                acc += curve.evaluate(black_box(i as f32 * 0.1));
            }
        }
        // Repeat interning & flat-word/byte decode on warm LinearPool must also be 0-alloc.
        let r1 = LinearCurve::intern(black_box(&warm_stops));
        let r2 = LinearCurve::intern_words(black_box(&warm_words)).unwrap_or(LinearCurve::IDENTITY);
        let r3 = LinearCurve::intern_ne_bytes(black_box(&warm_bytes)).unwrap_or(LinearCurve::IDENTITY);
        acc += r1.evaluate(0.5) + r2.evaluate(0.5) + r3.evaluate(0.5);
        acc += CubicBezier::EASE_IN_OUT.evaluate(black_box(0.5));

        // 7. ScrollTimeline, ViewTimeline (all 4 named ranges), and KeyframeStop evaluation.
        let st = ScrollTimeline::new(0.1, 0.9);
        let stops = [
            KeyframeStop::eased(0.0, 0.0, EasingCurve::EaseOut),
            KeyframeStop::linear(0.5, 1.0),
            KeyframeStop::linear(1.0, 0.25),
        ];
        for off in [0.0_f32, 250.0, 500.0, 1000.0] {
            let p = st.progress(black_box(off), 1500.0, 500.0);
            acc += evaluate_keyframes(&stops, p);
        }
        for range in [
            ViewTimelineRange::Cover,
            ViewTimelineRange::Contain,
            ViewTimelineRange::Entry,
            ViewTimelineRange::Exit,
        ] {
            let vt = ViewTimeline::new(range).with_insets(20.0, 20.0);
            acc += vt.progress(black_box(400.0), 120.0, 350.0, 500.0);
        }

        // 8. 4-axis FlipFlight4D: step, 3-way retarget, scroll shift, scrub + finger/progress
        // release, reverse, analytical eval_at, and distortion-correction helpers.
        let from = HeroRect::new(16.0, 40.0, 80.0, 80.0, 12.0);
        let to = HeroRect::new(0.0, 0.0, 390.0, 260.0, 0.0);
        let c = HeroRect::new(220.0, 520.0, 120.0, 120.0, 60.0);
        let mut flight4 = FlipFlight4D::new(from, to, SpringSpec::bouncy());
        for i in 0..240 {
            match i {
                10 => flight4.retarget_to(black_box(c)),
                20 => flight4.shift_by(black_box(-12.0), black_box(40.0)),
                30 => {
                    let _ = flight4.scrub(0.6, (black_box(18.0), -6.0));
                    flight4.release(black_box(900.0), black_box(-300.0), true);
                }
                45 => flight4.reverse(),
                60 => {
                    let _ = flight4.scrub(0.3, (0.0, 0.0));
                    flight4.release_with_progress_velocity(black_box(-2.5), false);
                }
                _ => {}
            }
            let tf = flight4.step(black_box(1.0 / 120.0));
            let (eval_tf, vel) = flight4.eval_at(black_box(0.05));
            let (ix, iy) = inverse_child_scale(tf.scale_x, tf.scale_y);
            let (rx, ry) = compensated_border_radius(tf.border_radius, tf.scale_x, tf.scale_y);
            let (src, dst) = alpha_compensated_crossfade(tf.progress);
            acc += eval_tf.translate_x + vel[0] + ix + iy + rx + ry + src + dst;
            if flight4.is_settled() {
                break;
            }
        }
        acc += flight4.settle_duration_s();

        // 8b. Analytical eval_at / settle durations and WAAPI keyframe sampling into stack buffers.
        let mut stops = [WaapiStop::default(); 64];
        for spec in [SpringSpec::bouncy(), SpringSpec::from_omega(18.0), SpringSpec::stiff()] {
            let st = SpringState::with_velocity(0.0, black_box(600.0), 100.0);
            let (x, v) = st.eval_at(&spec, black_box(0.137));
            let (n, d) = sample_spring_waapi_stops(&st, &spec, &mut stops);
            acc += x + v + st.settle_duration_s(&spec) + d + stops[n / 2].value;
        }
        let fling = DecayState::new(0.0, black_box(2400.0));
        let decay = DecaySpec::apple();
        let (x, v) = fling.eval_at(&decay, black_box(0.3));
        let (xc, _) = fling.eval_at_clamped(&decay, black_box(0.3), -200.0, 200.0);
        let (n, d) = sample_decay_waapi_stops(&fling, &decay, Some((-200.0, 200.0)), &mut stops);
        acc += x + v + xc + d + stops[n - 1].value + fling.settle_duration_s(&decay);

        // 9. 240 Hz stylus stroke prediction, W3C tilt geometry, pressure shaping & palm rejection.
        let mut predictor = StylusStrokePredictor::default();
        let mut palm = PalmRejectionFilter::default();
        for i in 0..64u64 {
            let t = i * 4_167;
            let x = i as f32 * 3.5;
            let y = (i as f32 * 0.1).sin() * 20.0;
            predictor.push(StylusSample::new(t, x, y, 0.4 + (i as f32) * 0.005, 15.0, -25.0));
            palm.note_pen_active(t, x, y);
            if let Some(pred) = predictor.predict(black_box(8_333)) {
                acc += pred.x + pred.y + pred.pressure + pred.confidence;
            }
            let (az, alt) = tilt_to_azimuth_altitude(black_box(15.0), black_box(-25.0));
            acc += az + alt + pressure_to_stroke_width(black_box(0.6), 1.0, 12.0, 1.2);
            if palm.should_reject_touch(t + 1_000, x + 20.0, y + 10.0, 12.0, 12.0) {
                acc += 1.0;
            }
        }
        palm.note_pen_inactive(64 * 4_167);
        if !palm.should_reject_touch(64 * 4_167 + 500_000, 10.0, 10.0, 10.0, 10.0) {
            acc += 1.0;
        }

        // 10. 120 Hz ProMotion VRR frame pacer & touch input predictor.
        let mut pacer = VrrFramePacer::default();
        let mut touch_pred = TouchInputPredictor::default();
        for i in 0..32u64 {
            let t = i * 8_333;
            let range = pacer.update(t, black_box(if i < 16 { 600.0 } else { 0.0 }), i < 8, i < 16);
            acc += range.preferred_hz;
            touch_pred.push(t, i as f32 * 5.0, 0.0);
            if let Some(tp) = touch_pred.predict_for_refresh_hz(black_box(120.0), 1.0) {
                acc += tp.x + tp.confidence;
            }
        }

        acc
    });

    assert_eq!(allocs, 0, "nativeview-physics solvers must perform 0 heap allocs, saw {allocs}");
    assert!(checksum.is_finite());
}
