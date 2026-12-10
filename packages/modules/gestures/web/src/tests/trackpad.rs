//! ctrl+wheel and Safari `gesture*` math and state machines (no engine).

use nativeview_abi::NvTrackpadPhase as T;
use nativeview_engine::ext::frame::TickDemand;

use crate::trackpad::{
    Focal, SafariGesture, WHEEL_PINCH_IDLE_MS, WheelPinch, wheel_delta_px, wheel_scale,
};

const AT: Focal = Focal::ORIGIN;

#[test]
fn wheel_scale_is_exponential_signed_and_clamped() {
    assert_eq!(wheel_scale(0.0), 1.0);
    assert!(
        (wheel_scale(-10.0) - 0.1f32.exp()).abs() < 1e-6,
        "scrolling up zooms in"
    );
    assert!(
        (wheel_scale(10.0) - (-0.1f32).exp()).abs() < 1e-6,
        "scrolling down zooms out"
    );
    // Opposite deltas cancel exactly as ratios (a pinch out and back is neutral).
    assert!((wheel_scale(37.0) * wheel_scale(-37.0) - 1.0).abs() < 1e-6);
    // Additive in log space: two samples equal one of their sum.
    assert!((wheel_scale(5.0) * wheel_scale(7.0) - wheel_scale(12.0)).abs() < 1e-6);
    assert_eq!(wheel_scale(-1e6), 1e4, "clamped high");
    assert_eq!(
        wheel_scale(1e6),
        1e-4,
        "clamped low (strictly positive, ingress-valid)"
    );
    // An overflowed delta is no zoom at all, not the clamp.
    assert_eq!(wheel_scale(f32::NEG_INFINITY), 1.0);
    assert_eq!(wheel_scale(f32::INFINITY), 1.0);
    assert_eq!(wheel_scale(f32::NAN), 1.0);
}

#[test]
fn wheel_delta_is_normalized_to_pixels() {
    assert_eq!(wheel_delta_px(-3.5, 0), -3.5);
    assert_eq!(wheel_delta_px(3.0, 1), 48.0, "Firefox line mode");
    assert_eq!(wheel_delta_px(-1.0, 2), -800.0, "page mode");
    assert_eq!(wheel_delta_px(2.0, 9), 2.0, "unknown modes are pixels");
}

#[test]
fn a_wheel_burst_begins_changes_and_ends_after_the_idle_gap() {
    let mut w = WheelPinch::default();
    assert!(!w.active());
    assert_eq!(w.demand(0), TickDemand::Idle, "an idle burst arms no timer");
    assert_eq!(w.push(1_000, AT), T::Began);
    assert_eq!(w.push(1_016, AT), T::Changed);
    assert_eq!(
        w.demand(1_016),
        TickDemand::AfterMs(WHEEL_PINCH_IDLE_MS as u32)
    );
    assert_eq!(w.demand(1_100), TickDemand::AfterMs(66));
    assert!(!w.take_due(1_016 + WHEEL_PINCH_IDLE_MS - 1), "not yet");
    // Another sample re-arms the end.
    assert_eq!(w.push(1_150, AT), T::Changed);
    assert!(!w.take_due(1_166), "re-armed by the last sample");
    assert_eq!(
        w.demand(1_300),
        TickDemand::NextFrame,
        "an overdue end asks for the next frame"
    );
    assert!(w.take_due(1_300));
    assert!(!w.active() && !w.take_due(1_400), "ends once");
    assert_eq!(w.push(2_000, AT), T::Began, "the next burst begins again");
    assert!(w.cancel() && !w.cancel());
    assert_eq!(w.demand(2_000), TickDemand::Idle);
}

#[test]
fn safari_cumulative_values_become_per_sample_ratios_and_radians() {
    let mut g = SafariGesture::default();
    assert_eq!(
        g.change(2.0, 10.0, AT),
        Default::default(),
        "ignored before gesturestart"
    );
    g.start(AT);
    assert!(g.active());
    // Rotation alone: magnify does not begin.
    let s = g.change(1.0, 10.0, AT);
    assert_eq!(s.magnify, None);
    let (phase, rad) = s.rotate.unwrap();
    assert_eq!(phase, T::Began);
    assert!(
        (rad - 10f32.to_radians()).abs() < 1e-6,
        "clockwise degrees -> radians"
    );
    let s = g.change(1.5, 4.0, AT);
    assert_eq!(
        s.magnify.map(|m| m.0),
        Some(T::Began),
        "magnify begins on its first change"
    );
    assert!((s.magnify.unwrap().1 - 1.5).abs() < 1e-6);
    let (phase, rad) = s.rotate.unwrap();
    assert_eq!(phase, T::Changed);
    assert!(
        (rad + 6f32.to_radians()).abs() < 1e-6,
        "counter-clockwise is negative"
    );
    let s = g.change(3.0, 4.0, AT);
    assert!(
        (s.magnify.unwrap().1 - 2.0).abs() < 1e-6,
        "ratio to the previous sample"
    );
    assert_eq!(s.rotate, None, "no rotation change, no sample");
    // Invalid scale values are skipped without losing the baseline.
    let s = g.change(0.0, 4.0, AT);
    assert_eq!(s.magnify, None);
    let s = g.change(f32::NAN, f32::NAN, AT);
    assert_eq!((s.magnify, s.rotate), (None, None));
    let s = g.change(1.5, 4.0, AT);
    assert!((s.magnify.unwrap().1 - 0.5).abs() < 1e-6);
    let s = g.finish(T::Ended);
    assert_eq!(s.magnify, Some((T::Ended, 1.0)));
    assert_eq!(s.rotate, Some((T::Ended, 0.0)));
    assert!(!g.active());
    // A sequence with no change ends without samples.
    g.start(AT);
    let s = g.finish(T::Cancelled);
    assert_eq!((s.magnify, s.rotate), (None, None));
}
