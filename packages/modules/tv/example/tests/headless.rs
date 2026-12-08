//! Headless reactive spatial-focus verification for `packages/modules/tv/example`.
#![cfg(not(target_arch = "wasm32"))]

use nativeview_abi::{FrameId, SurfaceId};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_headless::HeadlessBackend;
use nativeview_backend_skia_desktop::press_test_id;
use nativeview_tables::tables::TextContent;
use nativeview_tables::TestIdExt;
use nativeview_tv_showcase::app::TvShowcaseApp;

fn tv_text(app: &ReactiveRuntimeApp, test_id: &str) -> String {
    let id = app
        .surface()
        .store()
        .get_by_test_id(test_id)
        .expect("node with test_id must exist");
    app.surface()
        .store()
        .try_row::<TextContent>(id)
        .map(|r| r.text().to_owned())
        .unwrap_or_default()
}

#[test]
fn spatial_focus_group_lru_modal_trap_and_tv_remote_probes_work_end_to_end() {
    let mut app = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, TvShowcaseApp::new);
    let mut headless = HeadlessBackend::new();
    let mut frame = 1u64;
    let mut flush = |app: &mut ReactiveRuntimeApp| {
        app.surface_mut()
            .commit_to(FrameId(frame), &mut headless)
            .expect("commit frame");
        frame += 1;
    };
    flush(&mut app);

    assert!(tv_text(&app, "tv-focus-summary").contains("Alpine 4K (#101)"));
    assert!(tv_text(&app, "tv-overscan").contains("864x486"));

    // Move Right across Featured shelf (101 -> 102 -> 103), then Down to Continue shelf (203),
    // then Up restores Featured LRU memory (103).
    press_test_id(app.surface_mut(), "dpad-right").expect("right 1");
    press_test_id(app.surface_mut(), "dpad-right").expect("right 2");
    flush(&mut app);
    assert!(tv_text(&app, "tv-focus-summary").contains("Orbital Live (#103)"));

    press_test_id(app.surface_mut(), "dpad-down").expect("down");
    flush(&mut app);
    assert!(tv_text(&app, "tv-focus-summary").contains("Spatial Audio (#203)"));

    press_test_id(app.surface_mut(), "dpad-left").expect("left");
    press_test_id(app.surface_mut(), "dpad-up").expect("up restores LRU");
    flush(&mut app);
    assert!(tv_text(&app, "tv-focus-summary").contains("Orbital Live (#103)"));

    // Open modal trap: focus enters #901, Up/Down stay trapped, Right moves to #902.
    press_test_id(app.surface_mut(), "action-toggle-modal").expect("open modal");
    flush(&mut app);
    assert!(tv_text(&app, "tv-focus-summary").contains("Play Now (#901)"));
    assert!(tv_text(&app, "tv-focus-summary").contains("Trap: ACTIVE"));

    press_test_id(app.surface_mut(), "dpad-up").expect("up trapped");
    flush(&mut app);
    assert!(tv_text(&app, "tv-focus-summary").contains("Play Now (#901)"));

    press_test_id(app.surface_mut(), "probe-gamepad-right").expect("gamepad right");
    flush(&mut app);
    assert!(tv_text(&app, "tv-focus-summary").contains("Close (#902)"));

    // Tizen Back (keyCode 10009) maps to RemoteAction::Back and dismisses modal trap.
    press_test_id(app.surface_mut(), "probe-tizen-back").expect("tizen back");
    flush(&mut app);
    assert!(tv_text(&app, "tv-focus-summary").contains("Trap: OFF"));
    assert!(tv_text(&app, "tv-key-probe").contains("Some(Back)"));

    // webOS Back (keyCode 461) normalizes cleanly.
    press_test_id(app.surface_mut(), "probe-webos-back").expect("webos back");
    flush(&mut app);
    assert!(tv_text(&app, "tv-key-probe").contains("WebOs keyCode=461 -> Some(Back)"));
}
