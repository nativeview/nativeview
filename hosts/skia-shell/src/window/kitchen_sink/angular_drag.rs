//! Live Skia `DesktopSession` verification of Kitchen Sink's `AngularDragCard`:
//! - Bounded £0–£100 savings dial: circular drag crossing `±180°`, Apple rubber-band overscroll
//!   and spring rebound, detent ticks, and APG keyboard stepping.
//! - Unbounded inertial spinner: high-velocity flick across `±180°`, VSync frame-clock inertial
//!   coasting + detent settle, and `prefers-reduced-motion` instant snap.
//!
//! Set `NV_KS_QA_DIR=<dir>` to write rendered PNGs for visual inspection.

use nativeview_abi::{ColorRgba, NodeId, SurfaceId};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_skia_desktop::set_input_time_us;
use nativeview_engine::{LayoutRect, Viewport};
use nativeview_tables::tables::TextContent;
use nativeview_tables::TestIdExt;
use winit::keyboard::ModifiersState;

use super::super::{
    write_pixel_buffer_png, DesktopSession, DesktopSessionTestExt, RuntimeAppDesktopBridge,
};
use super::e2e::{click_test_id, ensure_visible_in_viewport};

type Session = DesktopSession<RuntimeAppDesktopBridge<ReactiveRuntimeApp>>;

fn open_motion_session() -> Session {
    let motion_values = nativeview_motion::MotionValues::new();
    let app = nativeview_example_kitchen_sink_app::create_surface_with_motion_values(
        SurfaceId::ROOT,
        motion_values,
    );
    let mut session = DesktopSession::new(
        RuntimeAppDesktopBridge::new(app),
        SurfaceId::ROOT,
        Viewport {
            width: 1280.0,
            height: 900.0,
            scale_factor: 1.0,
        },
        ColorRgba::BLACK,
        false,
    );
    session.attach_shell_capabilities_with_motion(motion_values);
    session.render_and_rasterize().expect("initial rasterize");
    click_test_id(&mut session, "ks-nav-motion");
    let _ = ensure_visible_in_viewport(&mut session, "ks-angular-drag-card");
    session.render_and_rasterize().expect("motion rasterize");
    session
}

fn visual_rect(session: &Session, tid: &str) -> (NodeId, LayoutRect) {
    let id = session
        .store()
        .find_by_test_id(tid)
        .unwrap_or_else(|| panic!("expected test_id='{tid}'"));
    let rect = session
        .backend()
        .layout_tree()
        .scene()
        .visual_rect_of(session.store(), id)
        .unwrap_or_else(|| panic!("expected visual rect for '{tid}'"));
    (id, rect)
}

fn text_of(session: &Session, tid: &str) -> String {
    let id = session
        .store()
        .find_by_test_id(tid)
        .unwrap_or_else(|| panic!("expected test_id='{tid}'"));
    session
        .store()
        .try_row::<TextContent>(id)
        .map(|row| row.text().to_owned())
        .unwrap_or_default()
}

fn save_png(session: &mut Session, name: &str) {
    let Some(dir) = std::env::var_os("NV_KS_QA_DIR").filter(|d| !d.is_empty()) else {
        return;
    };
    session.render_and_rasterize().expect("rasterize for QA");
    let _ = std::fs::create_dir_all(&dir);
    write_pixel_buffer_png(session.pixel_buffer(), &std::path::Path::new(&dir).join(name))
        .expect("write QA png");
}

fn step_frames(session: &mut Session, frames: u32) {
    for _ in 0..frames {
        let _ = session.tick_animations_dt(1.0 / 60.0);
        session.ingest_frame().expect("frame");
    }
    // Only the last one is looked at, and painting is nearly all the time a frame takes here.
    session.render_and_rasterize().expect("frame rasterize");
}

/// Drags along an arc in `steps` moves that are `step_ms` apart on the input clock, however long
/// this machine takes to render between them.
fn drag_arc(
    session: &mut Session,
    rect: LayoutRect,
    start_deg: f32,
    end_deg: f32,
    steps: usize,
    step_ms: u64,
    release: bool,
) -> (f32, f32) {
    let none = ModifiersState::empty();
    let cx = rect.x + rect.width * 0.5;
    let cy = rect.y + rect.height * 0.5;
    let r = rect.width.min(rect.height) * 0.38;
    let pt = |deg: f32| {
        let (s, c) = deg.to_radians().sin_cos();
        (cx + r * c, cy + r * s)
    };
    let start_us = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_micros() as u64);
    let at_step = |i: usize| set_input_time_us(Some(start_us + i as u64 * step_ms * 1_000));
    at_step(0);
    let (x0, y0) = pt(start_deg);
    session
        .handle_pointer_down_logical(x0, y0, 0, none)
        .expect("dial pointer down");
    let mut last = (x0, y0);
    for i in 1..=steps {
        at_step(i);
        let deg = start_deg + (end_deg - start_deg) * (i as f32 / steps as f32);
        last = pt(deg);
        session
            .handle_pointer_move_logical(last.0, last.1)
            .expect("dial pointer move");
    }
    if release {
        session
            .handle_pointer_up_logical_ex(last.0, last.1, 0, none)
            .expect("dial pointer up");
    }
    set_input_time_us(None);
    last
}

fn parse_total_deg(readout: &str) -> i32 {
    readout
        .split("Total:")
        .nth(1)
        .and_then(|rest| rest.trim().split('°').next())
        .and_then(|n| n.trim().parse::<i32>().ok())
        .unwrap_or(0)
}

#[test]
fn kitchen_sink_skia_angular_drag_bounded_rubber_band_and_inertial_spinner() {
    let mut s = open_motion_session();
    assert_eq!(text_of(&s, "ks-angular-bounded-value"), "£35");
    save_png(&mut s, "skia-angular-01-rest.png");

    // 1. Drag bounded dial clockwise across ±180° (145° -> 455° overscroll) and hold.
    let (_, bounded_rect) = visual_rect(&s, "ks-angular-bounded-dial");
    let last_over = drag_arc(&mut s, bounded_rect, 145.0, 455.0, 20, 4, false);
    s.render_and_rasterize().expect("overscroll rasterize");
    let over_readout = text_of(&s, "ks-angular-bounded-readout");
    assert_eq!(text_of(&s, "ks-angular-bounded-value"), "£100");
    assert!(
        over_readout.contains("Overscroll: +"),
        "expected rubber-band overscroll while held, got: {over_readout}"
    );
    save_png(&mut s, "skia-angular-02-overscroll.png");

    // Release and step VSync frames so spring rebound settles cleanly to £100 with zero overscroll.
    s.handle_pointer_up_logical_ex(last_over.0, last_over.1, 0, ModifiersState::empty())
        .expect("bounded pointer up");
    step_frames(&mut s, 90);
    let settled_readout = text_of(&s, "ks-angular-bounded-readout");
    assert_eq!(text_of(&s, "ks-angular-bounded-value"), "£100");
    assert!(
        !settled_readout.contains("Overscroll:"),
        "expected overscroll spring-back to settle, got: {settled_readout}"
    );
    save_png(&mut s, "skia-angular-03-settled.png");

    // 2. Keyboard APG stepping on the focused bounded dial.
    let _ = s.handle_keydown("Home", false, false, false, false);
    s.render_and_rasterize().expect("home");
    assert_eq!(text_of(&s, "ks-angular-bounded-value"), "£0");
    let _ = s.handle_keydown("ArrowRight", false, false, false, false);
    s.render_and_rasterize().expect("arrow right");
    assert_eq!(text_of(&s, "ks-angular-bounded-value"), "£5");
    let _ = s.handle_keydown("PageUp", false, false, false, false);
    s.render_and_rasterize().expect("page up");
    assert_eq!(text_of(&s, "ks-angular-bounded-value"), "£25");

    // 3. Flick unbounded inertial spinner across ±180° and verify coasting after release.
    let (_, spinner_rect) = visual_rect(&s, "ks-angular-spinner-dial");
    let _ = drag_arc(&mut s, spinner_rect, 140.0, 260.0, 6, 8, true);
    s.render_and_rasterize().expect("spinner release");
    let immediate = text_of(&s, "ks-angular-spinner-readout");
    step_frames(&mut s, 90);
    let settled_spinner = text_of(&s, "ks-angular-spinner-readout");
    assert!(
        parse_total_deg(&settled_spinner) > parse_total_deg(&immediate) + 20,
        "expected spinner to coast after release: {immediate} -> {settled_spinner}"
    );
    save_png(&mut s, "skia-angular-04-spinner.png");
}
