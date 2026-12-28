//! Comprehensive edge-case tests for [`VrrFramePacer`] and [`TouchInputPredictor`].

use nativeview_physics::{
    Micros, TouchInputPredictor, TouchInputPredictorConfig, VrrFramePacer, VrrFramePacerConfig,
    VrrTier,
};

#[test]
fn vrr_pacer_covers_all_tiers_bounds_monotonic_clocks_and_intermediate_velocity() {
    // 1. Ultra240Hz steps down one tier per cooldown all the way to Idle24Hz.
    let mut p240 = VrrFramePacer::new(VrrFramePacerConfig::ULTRA_240HZ);
    let r240 = p240.update(10_000_000, 1000.0, true, false);
    assert_eq!(p240.current_tier(), VrrTier::Ultra240Hz);
    assert_eq!(r240.preferred_hz, 240.0);

    let expected = [
        (VrrTier::ProMotion120Hz, 120.0),
        (VrrTier::Smooth90Hz, 90.0),
        (VrrTier::Standard60Hz, 60.0),
        (VrrTier::LowPower30Hz, 30.0),
        (VrrTier::Idle24Hz, 24.0),
    ];
    for (i, &(tier, hz)) in expected.iter().enumerate() {
        let t = 10_000_000 + (i as u64 + 1) * 200_000;
        let r = p240.update(t, 0.0, false, false);
        assert_eq!(p240.current_tier(), tier, "step {i}");
        assert_eq!(r.preferred_hz, hz, "step {i}");
    }

    // 2. Smooth90Hz and LowPower30Hz are directly reachable by velocity.
    let mut p120 = VrrFramePacer::new(VrrFramePacerConfig::PROMOTION_120HZ);
    p120.reset_idle(1_000_000);
    assert_eq!(p120.current_tier(), VrrTier::Idle24Hz);
    let r_low = p120.update(1_010_000, 5.0, false, false);
    assert_eq!(p120.current_tier(), VrrTier::LowPower30Hz);
    assert_eq!(r_low.preferred_hz, 30.0);
    let r_90 = p120.update(1_020_000, 150.0, false, false);
    assert_eq!(p120.current_tier(), VrrTier::Smooth90Hz);
    assert_eq!(r_90.preferred_hz, 90.0);

    // 3. Sustained intermediate velocity (Smooth90Hz) refreshes hysteresis anchor so stopping does
    // not cause an immediate cliff drop.
    let _ = p120.update(1_500_000, 150.0, false, false);
    assert_eq!(p120.current_tier(), VrrTier::Smooth90Hz);
    let r_still = p120.update(1_550_000, 0.0, false, false);
    assert_eq!(p120.current_tier(), VrrTier::Smooth90Hz);
    assert_eq!(r_still.preferred_hz, 90.0);

    // 4. First update on a large real monotonic clock behaves identically to t = 0 (no instant drop).
    let mut p_real_clock = VrrFramePacer::new(VrrFramePacerConfig::PROMOTION_120HZ);
    let mut p_zero_clock = VrrFramePacer::new(VrrFramePacerConfig::PROMOTION_120HZ);
    let r_real = p_real_clock.update(50_000_000, 0.0, false, false);
    let r_zero = p_zero_clock.update(0, 0.0, false, false);
    assert_eq!(p_real_clock.current_tier(), p_zero_clock.current_tier());
    assert_eq!(r_real, r_zero);
    assert_eq!(p_real_clock.current_tier(), VrrTier::Standard60Hz);

    // 5. Bogus min_hz > max_hz never inflates a 60 Hz panel to 120 Hz.
    let mut p_bad = VrrFramePacer::new(VrrFramePacerConfig {
        min_display_hz: 120.0,
        max_display_hz: 60.0,
        ..VrrFramePacerConfig::PROMOTION_120HZ
    });
    let r_bad = p_bad.update(10_000, 2000.0, true, true);
    assert_eq!(p_bad.current_tier(), VrrTier::Standard60Hz);
    assert_eq!(r_bad.preferred_hz, 60.0);
    assert_eq!(r_bad.max_hz, 60.0);

    p_bad.set_display_hz_bounds(240.0, 60.0);
    let r_bad2 = p_bad.update(20_000, 2000.0, true, true);
    assert_eq!(p_bad.current_tier(), VrrTier::Standard60Hz);
    assert_eq!(r_bad2.preferred_hz, 60.0);
}

#[test]
fn touch_predictor_handles_micro_dt_inf_pause_reset_negative_lead_horizon_zero_and_stationary() {
    // 1. Micro-dt (`dt_us = 1`) and extreme coordinates never produce Inf or NaN.
    let mut tp = TouchInputPredictor::default();
    assert!(tp.push(100, 0.0, 0.0));
    assert!(tp.push(101, 1e35, -1e35));
    let p_extreme = tp.predict_us(8_333).expect("finite prediction");
    assert!(p_extreme.x.is_finite());
    assert!(p_extreme.y.is_finite());
    assert!(p_extreme.vx_dp_per_s.is_finite());
    assert!(p_extreme.vy_dp_per_s.is_finite());
    assert!(p_extreme.confidence.is_finite());

    // 2. Stationary samples decay velocity cleanly toward 0.
    tp.reset();
    for i in 0..4u64 {
        assert!(tp.push(i * 8_000, i as f32 * 8.0, 0.0)); // 1000 dp/s
    }
    let moving = tp.predict_us(8_000).expect("moving");
    assert!(moving.vx_dp_per_s > 500.0);
    assert!(tp.push(4 * 8_000, 24.0, 0.0));
    let slow1 = tp.predict_us(8_000).expect("stationary 1");
    assert!(slow1.vx_dp_per_s < moving.vx_dp_per_s * 0.4);
    for k in 5..12u64 {
        assert!(tp.push(k * 8_000, 24.0, 0.0));
    }
    let stopped = tp.predict_us(8_000).expect("stopped");
    assert_eq!(stopped.confidence, 0.0);
    assert_eq!(stopped.x, 24.0);

    // 3. Reversal reports confidence == 0.0 immediately, then recovers on continued reverse motion.
    tp.reset();
    for i in 0..4u64 {
        assert!(tp.push(i * 8_000, i as f32 * 8.0, 0.0));
    }
    assert!(tp.push(4 * 8_000, 16.0, 0.0)); // sharp reversal
    let rev = tp.predict_us(8_000).expect("rev");
    assert_eq!(rev.confidence, 0.0);
    assert_eq!(rev.x, 16.0);
    assert!(tp.push(5 * 8_000, 8.0, 0.0)); // second reverse sample builds confidence
    let rev2 = tp.predict_us(8_000).expect("rev2");
    assert!(rev2.confidence > 0.0);
    assert!(rev2.x < 8.0);

    // 4. Negative `lead_frames` clamps to 0.0 (zero forward displacement), while NaN defaults to 1.0.
    let neg_lead = tp.predict_for_refresh_hz(120.0, -2.0).expect("neg lead");
    assert_eq!(neg_lead.x, 8.0);
    let nan_lead = tp.predict_for_refresh_hz(120.0, f32::NAN).expect("nan lead");
    assert!(nan_lead.x < 8.0);

    // 5. `predict_us(0)` and `max_horizon_us == 0` produce identical results (no confidence jump).
    let p_zero_h = tp.predict_us(0).expect("horizon 0");
    let mut tp_zero_max = TouchInputPredictor::new(TouchInputPredictorConfig {
        max_horizon_us: Micros::ZERO,
        ..TouchInputPredictorConfig::TOUCH_120HZ
    });
    for i in 0..4u64 {
        assert!(tp_zero_max.push(i * 8_000, i as f32 * 8.0, 0.0));
    }
    let p_zero_cfg = tp_zero_max.predict_us(8_000).expect("max_horizon 0");
    let p_zero_call = tp_zero_max.predict_us(0).expect("call 0");
    assert_eq!(p_zero_cfg, p_zero_call);
    assert_eq!(p_zero_h.x, 8.0);
    assert!((p_zero_h.confidence - rev2.confidence).abs() < 1e-6);

    // 6. `pause_reset_us` timeout resets velocity, whereas `pause_reset_us == 0` disables timeout.
    tp.reset();
    assert!(tp.push(0, 0.0, 0.0));
    assert!(tp.push(8_000, 8.0, 0.0));
    assert!(tp.predict_us(8_000).unwrap().confidence > 0.5);
    assert!(tp.push(200_000, 16.0, 0.0)); // > 50 ms pause -> resets velocity
    let after_pause = tp.predict_us(8_000).unwrap();
    assert_eq!(after_pause.confidence, 0.0);
    assert_eq!(after_pause.vx_dp_per_s, 0.0);

    let mut tp_no_pause = TouchInputPredictor::new(TouchInputPredictorConfig {
        pause_reset_us: Micros::ZERO,
        ..TouchInputPredictorConfig::TOUCH_120HZ
    });
    assert!(tp_no_pause.push(0, 0.0, 0.0));
    assert!(tp_no_pause.push(200_000, 200.0, 0.0)); // 1000 dp/s over 200 ms -> NOT reset!
    let p_no_pause = tp_no_pause.predict_us(8_000).unwrap();
    assert!(p_no_pause.vx_dp_per_s > 900.0);
    assert!(p_no_pause.confidence > 0.5);
}
