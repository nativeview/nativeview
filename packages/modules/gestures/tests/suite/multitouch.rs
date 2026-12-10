//! Multi-touch transforms: simultaneous pinch + rotation + pan with a third finger joining and
//! leaving, pinch against a pending scroll, and trackpad `Magnify` / `Rotate` streams.

use nativeview_abi::InteractionEvent::{Magnify, Rotate};
use nativeview_abi::NvTrackpadPhase as T;
use nativeview_gestures::{GestureEvent, GestureSpec, PanConfig, PinchConfig, RotateConfig};
use nativeview_tables::tables::TouchAction;

use super::fixture::{Down, Fx, Move, P, Up};

fn photo(f: &mut Fx) {
    f.one(
        f.canvas,
        GestureSpec::simultaneous([
            GestureSpec::pinch(PinchConfig::new()),
            GestureSpec::rotate(RotateConfig::new()),
            GestureSpec::pan(PanConfig::free()),
        ]),
    );
}

fn last_pinch(
    log: &[(nativeview_abi::NodeId, u16, GestureEvent)],
) -> Option<nativeview_gestures::PinchEvent> {
    log.iter().rev().find_map(|(_, _, e)| {
        if let GestureEvent::Pinch(p) = e {
            Some(*p)
        } else {
            None
        }
    })
}

#[test]
fn a_third_finger_joins_and_leaves_a_pinch_without_a_jump() {
    let mut f = Fx::new();
    photo(&mut f);
    f.touch(Down, 1, 0, 500.0, 150.0);
    f.touch(Down, 2, 5, 700.0, 150.0);
    // Spread symmetrically: scale grows, the centroid stays (no pan), no rotation.
    for (i, d) in [10.0f32, 20.0, 30.0, 40.0].into_iter().enumerate() {
        let t = 20 + i as u64 * 16;
        f.touch(Move, 1, t, 500.0 - d, 150.0);
        f.touch(Move, 2, t + 1, 700.0 + d, 150.0);
    }
    let log = f.take();
    let before = last_pinch(&log).expect("pinch events");
    assert_eq!(before.common.phase, P::Update);
    assert!((before.scale - 280.0 / 200.0).abs() < 1e-3, "{before:?}");
    let slots: Vec<_> = log
        .iter()
        .filter(|(_, _, e)| e.common().phase == P::Active)
        .map(|(_, s, _)| *s)
        .collect();
    assert_eq!(slots, [0], "only the pinch activated: {log:?}");
    // A third finger lands: the next tiny move must not jump the scale or the focal point.
    f.touch(Down, 3, 100, 600.0, 250.0);
    f.touch(Move, 3, 116, 600.0, 251.0);
    let after = last_pinch(&f.take()).expect("pinch update");
    assert!(
        (after.scale - before.scale).abs() < 0.02,
        "no jump: {} -> {}",
        before.scale,
        after.scale
    );
    assert!((after.scale_delta - 1.0).abs() < 0.02);
    assert_eq!(after.common.pointer_count, 3);
    // It lifts again: still no jump.
    f.touch(Up, 3, 130, 600.0, 251.0);
    f.touch(Move, 1, 146, 459.0, 150.0);
    let lifted = last_pinch(&f.take()).expect("pinch update");
    assert!(
        (lifted.scale - after.scale).abs() < 0.02,
        "{} -> {}",
        after.scale,
        lifted.scale
    );
    assert_eq!(lifted.common.pointer_count, 2);
    // Below two fingers the pinch ends, the never-active rotation fails, the pan carries on.
    f.touch(Up, 2, 160, 740.0, 150.0);
    let phases: Vec<_> = f
        .take()
        .iter()
        .map(|(_, s, e)| (*s, e.common().phase))
        .collect();
    assert!(
        phases.contains(&(0, P::End)) && phases.contains(&(1, P::Failed)),
        "{phases:?}"
    );
    f.touch(Move, 1, 176, 420.0, 120.0);
    f.touch(Move, 1, 192, 400.0, 100.0);
    let log = f.take();
    let pan: Vec<_> = log
        .iter()
        .filter(|(_, s, _)| *s == 2)
        .map(|(_, _, e)| e.common().phase)
        .collect();
    assert!(
        pan.contains(&P::Active) || pan.contains(&P::Update),
        "the one-finger pan keeps going: {log:?}"
    );
    f.touch(Up, 1, 200, 400.0, 100.0);
    assert!(f.phases(f.canvas).contains(&(2, P::End)));
    assert!(f.scene.gesture_demand(200).is_idle());
}

#[test]
fn a_clockwise_twist_activates_the_rotation() {
    let mut f = Fx::new();
    photo(&mut f);
    f.touch(Down, 1, 0, 500.0, 150.0);
    f.touch(Down, 2, 5, 700.0, 150.0);
    // Rotate the pair 30° clockwise (screen y points down) around the centroid.
    let a = 30f32.to_radians();
    for (i, step) in [0.25f32, 0.5, 0.75, 1.0].into_iter().enumerate() {
        let (s, c) = (a * step).sin_cos();
        let t = 20 + i as u64 * 16;
        f.touch(Move, 1, t, 600.0 - 100.0 * c, 150.0 - 100.0 * s);
        f.touch(Move, 2, t + 1, 600.0 + 100.0 * c, 150.0 + 100.0 * s);
    }
    let log = f.take();
    let rot = log
        .iter()
        .rev()
        .find_map(|(_, _, e)| {
            if let GestureEvent::Rotate(r) = e {
                Some(*r)
            } else {
                None
            }
        })
        .unwrap();
    assert!((rot.rotation_rad - a).abs() < 1e-3, "{rot:?}");
    assert!(rot.velocity_rad_s > 0.0);
    assert!(
        !log.iter()
            .any(|(_, s, e)| *s == 0 && e.common().phase == P::Active),
        "a pure twist is no pinch"
    );
}

#[test]
fn a_pinch_wins_over_a_pending_scroll() {
    let mut f = Fx::new();
    f.one(f.list, PinchConfig::new());
    f.touch_action(f.list, TouchAction::AUTO);
    f.touch(Down, 1, 0, 150.0, 200.0);
    f.touch(Down, 2, 5, 150.0, 300.0);
    // Both fingers spread vertically: the scroll drag of finger 1 would start at its slop.
    for (i, d) in [3.0f32, 6.0, 12.0, 24.0].into_iter().enumerate() {
        let t = 20 + i as u64 * 16;
        f.touch(Move, 1, t, 150.0, 200.0 - d);
        f.touch(Move, 2, t + 1, 150.0, 300.0 + d);
    }
    assert!(f.phases(f.list).contains(&(0, P::Active)));
    assert_eq!(
        f.scroll_y(),
        0.0,
        "the pinch cancelled the scroll drag before it moved"
    );
}

#[test]
fn trackpad_magnify_and_rotate_streams_drive_pinch_and_rotation() {
    let mut f = Fx::new();
    photo(&mut f);
    f.trackpad(Magnify, 0, 600.0, 150.0, 1.0, T::Began);
    assert_eq!(
        f.phases(f.canvas),
        [(0, P::Began)],
        "only the pinch takes a magnify stream"
    );
    f.trackpad(Magnify, 16, 600.0, 150.0, 1.1, T::Changed);
    f.trackpad(Magnify, 32, 600.0, 150.0, 1.1, T::Changed);
    let log = f.take();
    let p: Vec<_> = log
        .iter()
        .filter_map(|(_, _, e)| {
            if let GestureEvent::Pinch(p) = e {
                Some(*p)
            } else {
                None
            }
        })
        .collect();
    assert_eq!(
        p.iter().map(|p| p.common.phase).collect::<Vec<_>>(),
        [P::Active, P::Update]
    );
    assert!(
        (p[1].scale - 1.21).abs() < 1e-4 && (p[1].scale_delta - 1.1).abs() < 1e-4,
        "{:?}",
        p[1]
    );
    assert_eq!(
        (p[1].common.pointer_count, p[1].common.x),
        (0, 600.0),
        "trackpad events carry no contacts"
    );
    // A rotation stream runs alongside (clockwise positive, like CSS).
    f.trackpad(Rotate, 40, 600.0, 150.0, 0.1, T::Began);
    f.trackpad(Rotate, 48, 600.0, 150.0, 0.2, T::Changed);
    let log = f.take();
    let r = log
        .iter()
        .rev()
        .find_map(|(_, _, e)| {
            if let GestureEvent::Rotate(r) = e {
                Some(*r)
            } else {
                None
            }
        })
        .unwrap();
    assert!(
        (r.rotation_rad - 0.3).abs() < 1e-5 && r.common.phase == P::Active,
        "{r:?}"
    );
    f.trackpad(Magnify, 60, 600.0, 150.0, 1.0, T::Ended);
    f.trackpad(Rotate, 64, 600.0, 150.0, 0.0, T::Cancelled);
    assert_eq!(f.phases(f.canvas), [(0, P::End), (1, P::Cancelled)]);
    assert!(f.scene.gesture_demand(64).is_idle());
    // A stream that ends without a change never activated: it fails.
    f.trackpad(Magnify, 100, 600.0, 150.0, 1.0, T::Began);
    f.trackpad(Magnify, 116, 600.0, 150.0, 1.0, T::Ended);
    assert_eq!(f.phases(f.canvas), [(0, P::Began), (0, P::Failed)]);
}

#[test]
fn a_trackpad_pinch_cancels_the_scroll_and_ignores_nodes_without_pinch() {
    let mut f = Fx::new();
    f.one(
        f.canvas,
        PinchConfig {
            allow_trackpad: false,
            ..PinchConfig::new()
        },
    );
    f.trackpad(Magnify, 0, 600.0, 150.0, 1.2, T::Changed);
    f.trackpad(Magnify, 10, 600.0, 150.0, 1.0, T::Ended);
    assert!(f.phases(f.canvas).is_empty(), "allow_trackpad: false");
    f.one(f.canvas, PinchConfig::new());
    f.trackpad(Magnify, 20, 100.0, 150.0, 1.2, T::Changed);
    f.trackpad(Magnify, 30, 100.0, 150.0, 1.0, T::Ended);
    assert!(f.take().is_empty(), "the list has no pinch");
    // A stream that arrives without `Began` still recognizes.
    f.trackpad(Magnify, 40, 600.0, 150.0, 1.2, T::Changed);
    assert_eq!(f.phases(f.canvas), [(0, P::Began), (0, P::Active)]);
    f.trackpad(Magnify, 50, 600.0, 150.0, 1.0, T::Ended);
    assert_eq!(f.phases(f.canvas), [(0, P::End)]);
}

fn pinches(f: &mut Fx) -> Vec<nativeview_gestures::PinchEvent> {
    f.take()
        .iter()
        .filter_map(|(_, _, e)| match e {
            GestureEvent::Pinch(p) => Some(*p),
            _ => None,
        })
        .collect()
}

#[test]
fn a_new_trackpad_stream_cancels_one_whose_end_was_lost() {
    let mut f = Fx::new();
    photo(&mut f);
    f.trackpad(Magnify, 0, 600.0, 150.0, 1.0, T::Began);
    f.trackpad(Magnify, 16, 600.0, 150.0, 1.5, T::Changed);
    f.take();
    // The `Ended` never arrived; the next stream starts from scratch.
    f.trackpad(Magnify, 500, 600.0, 150.0, 1.0, T::Began);
    f.trackpad(Magnify, 516, 600.0, 150.0, 1.1, T::Changed);
    let p = pinches(&mut f);
    assert_eq!(
        p.iter().map(|p| p.common.phase).collect::<Vec<_>>(),
        [P::Cancelled, P::Began, P::Active]
    );
    assert!((p[2].scale - 1.1).abs() < 1e-4, "{:?}", p[2]);
    f.trackpad(Magnify, 532, 600.0, 150.0, 1.0, T::Ended);
    assert_eq!(
        pinches(&mut f)
            .iter()
            .map(|p| p.common.phase)
            .collect::<Vec<_>>(),
        [P::End]
    );
}

#[test]
fn a_trackpad_driven_pinch_takes_no_touch_contact() {
    let mut f = Fx::new();
    photo(&mut f);
    f.trackpad(Magnify, 0, 600.0, 150.0, 1.0, T::Began);
    f.trackpad(Magnify, 16, 600.0, 150.0, 1.1, T::Changed);
    f.take();
    // A finger lands on the canvas mid-stream: the other recognizers take it, the pinch does not.
    f.touch(Down, 1, 20, 500.0, 100.0);
    let began: Vec<_> = f.phases(f.canvas);
    assert!(!began.iter().any(|&(s, _)| s == 0), "{began:?}");
    f.trackpad(Magnify, 32, 600.0, 150.0, 1.1, T::Changed);
    let p = pinches(&mut f);
    assert_eq!(
        p.iter()
            .map(|p| (p.common.phase, p.common.pointer_count))
            .collect::<Vec<_>>(),
        [(P::Update, 0)]
    );
    f.touch(Up, 1, 40, 500.0, 100.0);
    f.trackpad(Magnify, 48, 600.0, 150.0, 1.0, T::Ended);
    assert_eq!(
        pinches(&mut f)
            .iter()
            .map(|p| p.common.phase)
            .collect::<Vec<_>>(),
        [P::End]
    );
}
