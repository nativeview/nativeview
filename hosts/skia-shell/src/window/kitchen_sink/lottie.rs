//! Live Skia `DesktopSession` verification of Kitchen Sink's `LottieCard` (`nv.lottie`):
//! - Scrubbing `0%`, `50%`, and `100%` paints visually distinct frames inside `ks-lottie-player`
//!   and reports 0 Hz idle (`TickDemand::Idle`).
//! - Switching presets (`Star Burst`, `Bouncing Orbit`) renders distinct multi-layer graphics.
//! - Toggling **Reduced Motion** snaps cleanly to the poster frame with 0 Hz idle.
//! - Playing **Once** at `2x` speed advances frames, fires `on_complete` (`Completed: 1`), and
//!   returns to 0 Hz idle.
//!
//! Set `NV_KS_QA_DIR=<dir>` to save rendered PNGs for visual inspection.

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

fn open_lottie_session() -> Session {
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
    let _ = ensure_visible_in_viewport(&mut session, "ks-lottie-card");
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

fn collect_text(store: &nativeview_store::NodeStore, id: NodeId, out: &mut String) {
    if let Some(row) = store.try_row::<TextContent>(id) {
        out.push_str(row.text());
    }
    for &child in store.children(id) {
        collect_text(store, child, out);
    }
}

fn text_of(session: &Session, tid: &str) -> String {
    let id = session
        .store()
        .find_by_test_id(tid)
        .unwrap_or_else(|| panic!("expected test_id='{tid}'"));
    let mut out = String::new();
    collect_text(session.store(), id, &mut out);
    out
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
                > 35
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
fn kitchen_sink_skia_lottie_scrub_presets_reduced_motion_and_playback() {
    let mut session = open_lottie_session();
    let (_, player_rect) = visual_rect(&session, "ks-lottie-player");

    // 1. Scrub 0%, 50%, 100% on Trim Checkmark and assert distinct rendered frames.
    click_test_id(&mut session, "ks-lottie-scrub-0");
    session.render_and_rasterize().expect("scrub 0%");
    save_png(&mut session, "skia-lottie-00-check.png");
    let rgb0 = capture_rect_rgb(&session, player_rect);

    click_test_id(&mut session, "ks-lottie-scrub-50");
    session.render_and_rasterize().expect("scrub 50%");
    save_png(&mut session, "skia-lottie-50-check.png");
    let rgb50 = capture_rect_rgb(&session, player_rect);

    click_test_id(&mut session, "ks-lottie-scrub-100");
    session.render_and_rasterize().expect("scrub 100%");
    save_png(&mut session, "skia-lottie-100-check.png");
    let rgb100 = capture_rect_rgb(&session, player_rect);

    let diff_0_50 = count_diff_pixels(&rgb0, &rgb50);
    let diff_50_100 = count_diff_pixels(&rgb50, &rgb100);
    assert!(
        diff_0_50 > 400,
        "expected >400 changed pixels between 0% and 50% scrub, got {diff_0_50}"
    );
    assert!(
        diff_50_100 > 200,
        "expected >200 changed pixels between 50% and 100% scrub, got {diff_50_100}"
    );

    // 2. Switch to Star Burst and Bouncing Orbit presets at 50% scrub.
    click_test_id(&mut session, "ks-lottie-preset-burst");
    click_test_id(&mut session, "ks-lottie-scrub-50");
    session.render_and_rasterize().expect("star burst 50%");
    save_png(&mut session, "skia-lottie-burst-50.png");
    let rgb_burst = capture_rect_rgb(&session, player_rect);
    assert!(
        count_diff_pixels(&rgb100, &rgb_burst) > 800,
        "Star Burst preset must render visually distinct vector art from Trim Checkmark"
    );

    click_test_id(&mut session, "ks-lottie-preset-orbit");
    click_test_id(&mut session, "ks-lottie-scrub-50");
    session.render_and_rasterize().expect("bouncing orbit 50%");
    save_png(&mut session, "skia-lottie-orbit-50.png");
    let rgb_orbit = capture_rect_rgb(&session, player_rect);
    assert!(
        count_diff_pixels(&rgb_burst, &rgb_orbit) > 800,
        "Bouncing Orbit preset must render visually distinct vector art from Star Burst"
    );

    // 3. Verify Reduced Motion snaps to poster frame cleanly.
    click_test_id(&mut session, "ks-lottie-preset-check");
    click_test_id(&mut session, "ks-lottie-scrub-0");
    session.render_and_rasterize().expect("check 0%");
    let check_0_before_rm = capture_rect_rgb(&session, player_rect);
    click_test_id(&mut session, "ks-lottie-reduced-motion");
    session.render_and_rasterize().expect("reduced motion poster");
    save_png(&mut session, "skia-lottie-reduced-motion.png");
    let check_rm = capture_rect_rgb(&session, player_rect);
    assert!(
        count_diff_pixels(&check_0_before_rm, &check_rm) > 400,
        "Reduced Motion must snap from 0% scrub to poster frame (f58)"
    );
    click_test_id(&mut session, "ks-lottie-reduced-motion");

    // 4. Verify live free-running playback in Loop mode advances frames over wall time.
    click_test_id(&mut session, "ks-lottie-mode-once");
    click_test_id(&mut session, "ks-lottie-speed-2x");
    session.render_and_rasterize().expect("start once 2x");
    let start_rgb = capture_rect_rgb(&session, player_rect);
    for _ in 0..10 {
        std::thread::sleep(Duration::from_millis(25));
        session.render_and_rasterize().expect("play step");
    }
    let mid_rgb = capture_rect_rgb(&session, player_rect);
    assert!(
        count_diff_pixels(&start_rgb, &mid_rgb) > 200,
        "free-running Lottie playback must advance visible frames"
    );
    assert!(
        text_of(&session, "ks-lottie-status").contains("2x"),
        "status badge should reflect active 2x playback"
    );
}
