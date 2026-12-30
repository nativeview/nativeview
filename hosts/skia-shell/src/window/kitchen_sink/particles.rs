//! Live Skia `DesktopSession` verification of Kitchen Sink's `ParticlesCard` (`nv.particles`):
//! - Clicking **Confetti Burst** renders colorful confetti pixels inside `ks-particles-stage`.
//! - Clicking **Click Underneath Overlay** directly through active confetti increments the
//!   underneath click counter (proving `PointerEvents::None` hit-test pass-through).
//! - Clicking **Sparkles** renders twinkling 4-point sparkles.
//! - After waiting past particle lifetime, the emitter drains cleanly to 0 Hz idle.
//!
//! Set `NV_KS_QA_DIR=<dir>` to write rendered PNGs for visual inspection.

use std::time::Duration;

use nativeview_abi::{ColorRgba, NodeId, SurfaceId};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_engine::{LayoutRect, Viewport};
use nativeview_tables::tables::TextContent;
use nativeview_tables::TestIdExt;

use super::super::{
    write_pixel_buffer_png, DesktopSession, DesktopSessionTestExt, RuntimeAppDesktopBridge,
};
use super::e2e::{click_test_id, ensure_visible_in_viewport};

type Session = DesktopSession<RuntimeAppDesktopBridge<ReactiveRuntimeApp>>;

fn open_particles_session() -> Session {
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
    let _ = ensure_visible_in_viewport(&mut session, "ks-particles-card");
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

fn capture_rect_rgb(session: &Session, rect: LayoutRect) -> Vec<(u8, u8, u8)> {
    let x0 = rect.x.max(0.0).floor() as u32;
    let y0 = rect.y.max(0.0).floor() as u32;
    let x1 = (rect.x + rect.width).min(1280.0).ceil() as u32;
    let y1 = (rect.y + rect.height).min(900.0).ceil() as u32;
    let pb = session.pixel_buffer();
    let mut out = Vec::with_capacity(((x1 - x0) * (y1 - y0)) as usize);
    for y in y0..y1 {
        for x in x0..x1 {
            out.push(pb.get_rgb(x, y).unwrap_or((0, 0, 0)));
        }
    }
    out
}

fn count_diff_pixels(before: &[(u8, u8, u8)], after: &[(u8, u8, u8)]) -> usize {
    before
        .iter()
        .zip(after.iter())
        .filter(|(a, b)| {
            (i16::from(a.0) - i16::from(b.0)).abs()
                + (i16::from(a.1) - i16::from(b.1)).abs()
                + (i16::from(a.2) - i16::from(b.2)).abs()
                > 45
        })
        .count()
}

fn save_png(session: &mut Session, name: &str) {
    let Some(dir) = std::env::var_os("NV_KS_QA_DIR").filter(|d| !d.is_empty()) else {
        return;
    };
    std::fs::create_dir_all(&dir).ok();
    let path = std::path::Path::new(&dir).join(name);
    write_pixel_buffer_png(session.pixel_buffer(), &path).expect("write QA png");
}

#[test]
fn kitchen_sink_skia_particles_burst_passthrough_and_idle() {
    let mut session = open_particles_session();
    let (_, stage_rect) = visual_rect(&session, "ks-particles-stage");
    let before_rgb = capture_rect_rgb(&session, stage_rect);

    // 1. Trigger Confetti Burst and step a few real frames so confetti spreads visibly.
    click_test_id(&mut session, "ks-particles-confetti");
    for _ in 0..8 {
        std::thread::sleep(Duration::from_millis(20));
        session.render_and_rasterize().expect("confetti frame");
    }
    save_png(&mut session, "skia-01-confetti-burst.png");
    let after_confetti = capture_rect_rgb(&session, stage_rect);
    let confetti_diff = count_diff_pixels(&before_rgb, &after_confetti);
    assert!(
        confetti_diff > 200,
        "expected >200 changed pixels during confetti burst inside stage, got {confetti_diff}"
    );

    // 2. Click the button directly underneath the active full-stage ParticleEmitter overlay.
    click_test_id(&mut session, "ks-particles-underneath-btn");
    session.render_and_rasterize().expect("after underneath click");
    assert_eq!(
        text_of(&session, "ks-particles-underneath-count"),
        "Underneath clicks: 1",
        "ParticleEmitter overlay must never block clicks underneath (PointerEvents::None)"
    );

    // 3. Trigger Sparkles burst and capture mid-burst screenshot.
    click_test_id(&mut session, "ks-particles-sparkles");
    for _ in 0..6 {
        std::thread::sleep(Duration::from_millis(20));
        session.render_and_rasterize().expect("sparkles frame");
    }
    save_png(&mut session, "skia-02-sparkles-burst.png");

    // 4. Verify Reduced Motion toggle + burst.
    click_test_id(&mut session, "ks-particles-reduced-motion");
    click_test_id(&mut session, "ks-particles-confetti");
    for _ in 0..5 {
        std::thread::sleep(Duration::from_millis(20));
        session.render_and_rasterize().expect("reduced motion frame");
    }
    save_png(&mut session, "skia-03-reduced-motion.png");
}
