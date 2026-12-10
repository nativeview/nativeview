//! winit trackpad pinch / rotation through the core trackpad stage: unit and sign conversions,
//! phase mapping, the focal point at the cursor, modifiers, listener targeting, and refused
//! samples.

use std::f32::consts::PI;

use nativeview_abi::{ColorRgba, EventFlags, InteractionEvent, NodeId, NvTrackpadPhase, SurfaceId};
use nativeview_engine::Viewport;
use winit::event::TouchPhase;
use winit::keyboard::ModifiersState;

use super::focus_tests::PointerAndFocusApp;
use super::trackpad::{pinch_scale, rotation_rad, trackpad_phase};
use crate::DesktopSession;

fn session() -> DesktopSession<PointerAndFocusApp> {
    let vp = Viewport { width: 300.0, height: 240.0, scale_factor: 1.0 };
    let mut s = DesktopSession::new(PointerAndFocusApp::new(), SurfaceId::ROOT, vp, ColorRgba::BLACK, false);
    s.render_and_rasterize().unwrap();
    s
}

#[test]
fn winit_deltas_convert_to_scale_multipliers_and_clockwise_radians() {
    assert_eq!(pinch_scale(0.0), 1.0);
    assert_eq!(pinch_scale(0.25), 1.25);
    assert_eq!(pinch_scale(-0.5), 0.5);
    assert_eq!(pinch_scale(-1.0), 1e-4, "a full collapse stays a valid multiplier");
    assert_eq!(pinch_scale(-7.0), 1e-4);
    assert!(pinch_scale(f64::NAN).is_nan(), "NaN (winit documents it) stays refusable");
    assert_eq!(pinch_scale(f64::INFINITY), f32::INFINITY);
    // winit / AppKit: positive rotation is counter-clockwise degrees.
    assert!((rotation_rad(90.0) + PI / 2.0).abs() < 1e-6);
    assert!((rotation_rad(-30.0) - PI / 6.0).abs() < 1e-6);
    assert_eq!(rotation_rad(0.0), 0.0);
    assert_eq!(trackpad_phase(TouchPhase::Started), NvTrackpadPhase::Began);
    assert_eq!(trackpad_phase(TouchPhase::Moved), NvTrackpadPhase::Changed);
    assert_eq!(trackpad_phase(TouchPhase::Ended), NvTrackpadPhase::Ended);
    assert_eq!(trackpad_phase(TouchPhase::Cancelled), NvTrackpadPhase::Cancelled);
}

#[test]
fn samples_target_the_listener_under_the_cursor_with_modifiers() {
    let mut s = session();
    let n10 = NodeId::new(10, 0);
    let r10 = s.layout_of(n10).unwrap();
    s.handle_pointer_move_logical_with_mods(r10.x + 10.0, r10.y + 10.0, ModifiersState::CONTROL).unwrap();

    s.handle_trackpad_logical(InteractionEvent::Magnify, pinch_scale(0.0), NvTrackpadPhase::Began).unwrap();
    s.handle_trackpad_logical(InteractionEvent::Magnify, pinch_scale(0.5), NvTrackpadPhase::Changed).unwrap();
    s.handle_trackpad_logical(InteractionEvent::Rotate, rotation_rad(-45.0), NvTrackpadPhase::Began).unwrap();
    s.handle_trackpad_logical(InteractionEvent::Rotate, rotation_rad(0.0), NvTrackpadPhase::Cancelled).unwrap();
    s.handle_trackpad_logical(InteractionEvent::Magnify, pinch_scale(0.0), NvTrackpadPhase::Ended).unwrap();

    let log = &s.app().trackpad_log;
    let got: Vec<_> = log.iter().map(|&(n, k, d, p, _)| (n, k, (d * 1e4).round() / 1e4, p)).collect();
    let quarter = (PI / 4.0 * 1e4).round() / 1e4;
    assert_eq!(
        got,
        [
            (n10, InteractionEvent::Magnify, 1.0, Some(NvTrackpadPhase::Began)),
            (n10, InteractionEvent::Magnify, 1.5, Some(NvTrackpadPhase::Changed)),
            (n10, InteractionEvent::Rotate, quarter, Some(NvTrackpadPhase::Began)),
            (n10, InteractionEvent::Rotate, 0.0, Some(NvTrackpadPhase::Cancelled)),
            (n10, InteractionEvent::Magnify, 1.0, Some(NvTrackpadPhase::Ended)),
        ]
    );
    for &(_, _, _, _, flags) in log {
        assert!(flags.contains(EventFlags::MOD_CTRL), "modifiers travel with the sample: {flags:?}");
        assert!(!flags.contains(EventFlags::RAW_POINTER), "the app sees the targeted event");
    }
}

#[test]
fn samples_without_a_listener_or_refused_at_ingress_reach_nothing() {
    let mut s = session();
    // Node 12 listens for `Focus` only; the root listens for nothing.
    let r12 = s.layout_of(NodeId::new(12, 0)).unwrap();
    s.handle_pointer_move_logical(r12.x + 5.0, r12.y + 5.0).unwrap();
    s.handle_trackpad_logical(InteractionEvent::Magnify, 2.0, NvTrackpadPhase::Began).unwrap();
    s.handle_trackpad_logical(InteractionEvent::Rotate, 0.3, NvTrackpadPhase::Began).unwrap();
    assert!(s.app().trackpad_log.is_empty());

    let r10 = s.layout_of(NodeId::new(10, 0)).unwrap();
    s.handle_pointer_move_logical(r10.x + 5.0, r10.y + 5.0).unwrap();
    for (kind, delta) in [
        (InteractionEvent::Magnify, 0.0),
        (InteractionEvent::Magnify, -1.0),
        (InteractionEvent::Magnify, f32::NAN),
        (InteractionEvent::Rotate, f32::INFINITY),
        (InteractionEvent::PointerMove, 1.0),
    ] {
        assert!(!s.handle_trackpad_logical(kind, delta, NvTrackpadPhase::Changed).unwrap(), "{kind:?} {delta}");
    }
    assert!(s.app().trackpad_log.is_empty(), "{:?}", s.app().trackpad_log);
}
