//! The Gesture Lab in a Skia `DesktopSession` without a host gesture engine (an app that never
//! calls `install_gestures`): the surface recognizes, and its deadlines (the double-tap window,
//! a long press) run on the session's frame clock through `DesktopApp::tick` / `tick_demand`
//! with no further pointer sample. The session stamps input with the wall clock and frames with
//! its monotonic clock, so these tests let real time pass between them.
#![cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]

use nativeview_abi::{ColorRgba, NvGestureSettings, SurfaceId};
use nativeview_app::ReactiveRuntimeApp;
use std::thread::sleep;
use std::time::Duration;

use nativeview_backend_skia_desktop::pointer::TouchPhase;
use nativeview_backend_skia_desktop::{DesktopSession, RuntimeAppDesktopBridge};
use nativeview_engine::{TickDemand, Viewport};
use nativeview_gestures_showcase::GestureShowcaseApp;
use nativeview_gestures_showcase::state::LIFT_MS;
use nativeview_tables::TestIdExt;
use nativeview_tables::tables::TextContent;

type Session = DesktopSession<RuntimeAppDesktopBridge<ReactiveRuntimeApp>>;

/// The double-tap window the surface engine uses (the platform default).
const DOUBLE_TAP_MS: u32 = NvGestureSettings::DEFAULT.double_tap_ms.0;

fn lab() -> Session {
    let app = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, GestureShowcaseApp::new);
    let mut session = DesktopSession::new(
        RuntimeAppDesktopBridge::new(app),
        SurfaceId::ROOT,
        Viewport { width: 1180.0, height: 900.0, scale_factor: 1.0 },
        ColorRgba::rgb(0, 0, 0),
        false,
    );
    session.render_and_rasterize().expect("first frame");
    let _ = frame(&mut session);
    session
}

fn text(s: &Session, test_id: &str) -> String {
    let store = s.store();
    let id = store.get_by_test_id(test_id).expect(test_id);
    store.try_row::<TextContent>(id).map(|r| r.text().to_owned()).unwrap_or_default()
}

fn center(s: &Session, test_id: &str) -> (f32, f32) {
    let id = s.store().get_by_test_id(test_id).expect(test_id);
    let r = s.layout_of(id).expect("laid out");
    (r.x + r.width / 2.0, r.y + r.height / 2.0)
}

/// One frame on the session's monotonic clock, as the window's redraw runs it.
fn frame(s: &mut Session) -> TickDemand {
    s.tick_animations_demand_for_a11y(false)
}

/// Frames every 16 ms of real time for `ms`; returns the last demand.
fn frames_for(s: &mut Session, ms: u64) -> TickDemand {
    let mut demand = frame(s);
    for _ in 0..ms / 16 {
        sleep(Duration::from_millis(16));
        demand = frame(s);
    }
    demand
}

#[test]
fn a_single_tap_fires_on_a_frame_after_the_double_tap_window() {
    for touch in [true, false] {
        let mut s = lab();
        let (x, y) = center(&s, "transform-stage");
        assert_eq!(text(&s, "transform-taps"), "taps 0 · double taps 0 · HUD shown");
        if touch {
            s.handle_touch_logical(TouchPhase::Started, 1, x, y, None).expect("down");
            s.handle_touch_logical(TouchPhase::Ended, 1, x, y, None).expect("up");
        } else {
            s.handle_click_logical(x, y).expect("click");
        }
        // The pending double tap asks for a frame by itself, then for its window's end.
        assert_eq!(s.next_tick_demand(), TickDemand::NextFrame, "touch={touch}");
        assert!(matches!(frame(&mut s), TickDemand::AfterMs(ms) if ms <= DOUBLE_TAP_MS), "touch={touch}");
        assert_eq!(text(&s, "transform-taps"), "taps 0 · double taps 0 · HUD shown", "touch={touch}");
        assert_eq!(frames_for(&mut s, u64::from(DOUBLE_TAP_MS) + 64), TickDemand::Idle, "touch={touch}");
        assert_eq!(text(&s, "transform-taps"), "taps 1 · double taps 0 · HUD hidden", "touch={touch}");
    }
}

#[test]
fn a_resting_press_lifts_a_row_on_a_frame_and_the_release_drops_it() {
    let mut s = lab();
    let (x, y) = center(&s, "reorder-row-0");
    s.handle_touch_logical(TouchPhase::Started, 1, x, y, None).expect("down");
    assert_ne!(frames_for(&mut s, u64::from(LIFT_MS) / 2), TickDemand::Idle, "the press asks for frames");
    assert_eq!(text(&s, "reorder-status"), "idle · moves 0", "not yet");
    let _ = frames_for(&mut s, u64::from(LIFT_MS));
    assert_eq!(text(&s, "reorder-status"), "lifted Inbox · moves 0", "no move: a frame lifts it");
    s.handle_touch_logical(TouchPhase::Ended, 1, x, y, None).expect("up");
    assert_eq!(frames_for(&mut s, 32), TickDemand::Idle);
    assert_eq!(text(&s, "reorder-status"), "idle · moves 0");
}
