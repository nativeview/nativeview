//! Skia `DesktopSession` dogfooding of the Kitchen Sink `HoverCard` through the real pointer
//! path (core hit test, enter/leave synthesis, root pointer moves): it opens on hover over an
//! open `Popover` without closing it (hint layer), stays open while the pointer crosses the gap
//! diagonally in hand-speed steps, and closes at once when the pointer moves away. Set
//! `NV_KS_QA_DIR=<dir>` to also write PNGs for visual review.

use std::time::{Duration, Instant};

use nativeview_abi::{ColorRgba, SurfaceId};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_engine::Viewport;
use nativeview_tables::tables::{OverlayFlags, OverlayLayer};
use nativeview_tables::TestIdExt;

use super::super::{write_pixel_buffer_png, DesktopSession, DesktopSessionTestExt, RuntimeAppDesktopBridge};
use super::e2e::{click_test_id, ensure_visible_in_viewport, pump_async_until};

type Session = DesktopSession<RuntimeAppDesktopBridge<ReactiveRuntimeApp>>;

fn present(s: &Session, tid: &str) -> bool {
    s.store().find_by_test_id(tid).is_some()
}

/// Pumps async work and frames for `ms` of wall-clock time (timers elapse for real).
fn pump_for(s: &mut Session, ms: u64) {
    let until = Instant::now() + Duration::from_millis(ms);
    while Instant::now() < until {
        if crate::window::DesktopApp::poll_async_work(s.app_mut()) {
            s.render_and_rasterize().expect("async frame");
        } else {
            std::thread::sleep(Duration::from_millis(4));
        }
    }
}

fn qa_png(s: &mut Session, name: &str) {
    let Some(dir) = std::env::var_os("NV_KS_QA_DIR").filter(|d| !d.is_empty()) else {
        return;
    };
    s.render_and_rasterize().expect("rasterize for QA");
    write_pixel_buffer_png(s.pixel_buffer(), &std::path::Path::new(&dir).join(name)).expect("write QA png");
}

#[test]
fn hover_card_is_a_reachable_hint_over_an_open_popover() {
    let app = nativeview_example_kitchen_sink_app::create_surface(SurfaceId::ROOT);
    let mut s = DesktopSession::new(
        RuntimeAppDesktopBridge::new(app),
        SurfaceId::ROOT,
        Viewport { width: 1280.0, height: 900.0, scale_factor: 1.0 },
        ColorRgba::BLACK,
        false,
    );
    s.render_and_rasterize().expect("initial rasterize");
    click_test_id(&mut s, "ks-nav-overlays");
    ensure_visible_in_viewport(&mut s, "ks-popover-trigger");
    click_test_id(&mut s, "ks-popover-trigger");
    assert!(present(&s, "ks-popover-content"), "Popover opens");

    let (_, trig) = ensure_visible_in_viewport(&mut s, "ks-hover-card-trigger");
    s.handle_pointer_move_logical(trig.x + trig.width * 0.5, trig.y + trig.height * 0.5)
        .expect("hover the HoverCard trigger");
    pump_async_until(&mut s, "the delayed HoverCard open", |s| present(s, "ks-hover-card-content"));
    let card_id = s.store().find_by_test_id("ks-hover-card-content").expect("card");
    let card = s
        .backend()
        .layout_tree()
        .scene()
        .resolved_overlay(card_id)
        .expect("HoverCard resolves in the top layer");
    assert_eq!(card.layer, OverlayLayer::Hint);
    let flags = s.store().row::<nativeview_tables::tables::Overlay>(card_id).options();
    assert!(flags.contains(OverlayFlags::LIGHT_DISMISS), "an outside press still closes the card");
    assert!(present(&s, "ks-popover-content"), "opening a hint HoverCard must not close the Popover");
    qa_png(&mut s, "skia-hover-card-open.png");

    // Leave the trigger's bottom edge and cross the gap to the card in 16 ms steps.
    let from = (trig.x + trig.width * 0.8, trig.y + trig.height - 1.0);
    let to = (card.origin_x + card.width * 0.15, card.origin_y + (card.height * 0.5).min(24.0));
    for i in 0..=12 {
        let t = i as f32 / 12.0;
        s.handle_pointer_move_logical(from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t)
            .expect("cross the gap");
        pump_for(&mut s, 16);
    }
    pump_for(&mut s, 400);
    assert!(present(&s, "ks-hover-card-content"), "the card stays open after crossing the gap");
    assert!(present(&s, "ks-popover-content"), "crossing to the card keeps the Popover open");
    qa_png(&mut s, "skia-hover-card-crossed.png");

    // Back over the trigger, then straight up and away: closes without waiting for the grace.
    s.handle_pointer_move_logical(trig.x + trig.width * 0.5, trig.y + trig.height * 0.5)
        .expect("back on the trigger");
    pump_for(&mut s, 16);
    let leave_at = Instant::now();
    s.handle_pointer_move_logical(trig.x + trig.width * 0.5, trig.y - 2.0).expect("leave upward");
    s.handle_pointer_move_logical(trig.x + trig.width * 0.5, trig.y - 30.0).expect("move away");
    pump_async_until(&mut s, "the HoverCard close", |s| !present(s, "ks-hover-card-content"));
    assert!(
        leave_at.elapsed() < Duration::from_millis(150),
        "moving away must close before the 160 ms grace, took {:?}",
        leave_at.elapsed()
    );
}
