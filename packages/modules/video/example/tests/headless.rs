//! Native headless verification of `VideoShowcaseApp`:
//! - Direct-FFI `DirectVideoClient` (`0x001C`) capabilities, session lifecycle, safe/blocked
//!   `set_source` (`InvalidArg`), play/pause/seek/volume/muted/looping, valid & invalid
//!   `set_playback_rate` (`0.0`/`-1.0` -> `InvalidArg`), push events, and live `nv.video_player`
//!   table mutations (`session_id`, `fit`, `controls`, `initial_src`).
//! - `install_video_web` SSR `<video>` markup (`playsinline`, `controls`, `object-fit`, safe `src`,
//!   and stripping blocked `javascript:` / `data:` URIs).
#![cfg(not(target_arch = "wasm32"))]

use std::sync::{Arc, Mutex};

use nativeview_abi::{FrameId, SurfaceId};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_headless::HeadlessBackend;
use nativeview_backend_skia_desktop::press_test_id;
use nativeview_backend_web::{SsrDocumentOptions, WebBackend};
use nativeview_engine::RuntimeApp;
use nativeview_tables::tables::TextContent;
use nativeview_tables::TestIdExt;
use nativeview_video::{
    MemoryVideo, VideoPlayer, VideoResizeMode, EVENT_READY, NV_MOD_VIDEO_SERVICE_ID,
};
use nativeview_video_showcase::app::VideoShowcaseApp;
use nativeview_video_showcase::desktop::VideoDesktopBridge;
use nativeview_video_web::install_video_web;
use nv_runtime::direct::DirectHostPump;

static HEADLESS_VIDEO_LOCK: Mutex<()> = Mutex::new(());

fn video_node_text(app: &ReactiveRuntimeApp, test_id: &str) -> String {
    let store = app.surface().store();
    let id = store
        .find_by_test_id(test_id)
        .expect("node with test_id must exist");
    let mut out = String::new();
    if let Some(row) = store.try_row::<TextContent>(id) {
        out.push_str(row.text());
    }
    for &child in store.children(id) {
        if let Some(row) = store.try_row::<TextContent>(child) {
            out.push_str(row.text());
        }
    }
    out
}

#[test]
fn headless_direct_ffi_exercises_video_controls_validation_events_and_table() {
    let _guard = HEADLESS_VIDEO_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let memory = Arc::new(MemoryVideo::new());
    let bridge = VideoDesktopBridge::try_with_backend(Arc::clone(&memory))
        .expect("register video Direct-FFI ops");
    let mut pump = DirectHostPump::new();

    let mut app = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, VideoShowcaseApp::new);
    let _ = app.bind_direct_host_sync(Some(pump.env()));

    let mut headless = HeadlessBackend::new();
    let mut frame = 1u64;
    let mut flush = |app: &mut ReactiveRuntimeApp, pump: &mut DirectHostPump| {
        let _ = pump.drain(app);
        app.surface_mut()
            .commit_to(FrameId(frame), &mut headless)
            .expect("commit frame");
        frame += 1;
    };
    flush(&mut app, &mut pump);

    // 1. Capabilities auto-queried and nv.video_player initialized with defaults.
    assert!(video_node_text(&app, "video-capabilities-readout").contains("supported=true"));
    let player_node = app
        .surface()
        .store()
        .find_by_test_id("video-player-surface")
        .expect("video player surface node");
    {
        let row = app
            .surface()
            .store()
            .try_row::<VideoPlayer>(player_node)
            .expect("VideoPlayer row");
        assert_eq!(row.session_id(), 0);
        assert_eq!(row.fit(), VideoResizeMode::Contain);
        assert!(row.controls());
        assert_eq!(
            row.initial_src(),
            "https://cdn.nativeview.org/demo/intro.mp4"
        );
    }

    // 2. Create session and mutate playback controls via DirectVideoClient.
    press_test_id(app.surface_mut(), "btn-create-session").expect("create session");
    flush(&mut app, &mut pump);
    assert_eq!(video_node_text(&app, "badge-session"), "Session: #1");
    assert_eq!(
        app.surface()
            .store()
            .try_row::<VideoPlayer>(player_node)
            .expect("VideoPlayer row")
            .session_id(),
        1
    );

    press_test_id(app.surface_mut(), "btn-play").expect("play");
    press_test_id(app.surface_mut(), "btn-seek-15s").expect("seek");
    press_test_id(app.surface_mut(), "btn-volume-half").expect("volume");
    press_test_id(app.surface_mut(), "btn-toggle-muted").expect("muted");
    press_test_id(app.surface_mut(), "btn-toggle-looping").expect("looping");
    press_test_id(app.surface_mut(), "btn-rate-150").expect("rate 1.5x");
    flush(&mut app, &mut pump);

    let snap_text = video_node_text(&app, "video-snapshot-readout");
    assert!(snap_text.contains("Playing"), "{snap_text}");
    assert!(snap_text.contains("pos=15000ms"), "{snap_text}");
    assert!(snap_text.contains("vol=0.50"), "{snap_text}");
    assert!(snap_text.contains("rate=1.50x"), "{snap_text}");
    assert!(snap_text.contains("muted=false"), "{snap_text}");
    assert!(snap_text.contains("loop=true"), "{snap_text}");

    // 3. Invalid playback rates (0.0 and -1.0) surface exact InvalidArg.
    press_test_id(app.surface_mut(), "btn-rate-zero").expect("rate 0.0");
    flush(&mut app, &mut pump);
    assert_eq!(
        video_node_text(&app, "video-error-readout"),
        "Error: InvalidArg"
    );

    press_test_id(app.surface_mut(), "btn-rate-neg").expect("rate -1.0");
    flush(&mut app, &mut pump);
    assert_eq!(
        video_node_text(&app, "video-error-readout"),
        "Error: InvalidArg"
    );

    // 4. Safe set_source succeeds, blocked javascript: and data: surface exact InvalidArg,
    //    and failed create_session leaves active session #1 intact.
    press_test_id(app.surface_mut(), "preset-hls").expect("select hls");
    flush(&mut app, &mut pump);
    assert_eq!(
        video_node_text(&app, "video-error-readout"),
        "Error: none",
        "local preset selection must clear stale error readout"
    );
    press_test_id(app.surface_mut(), "btn-set-source").expect("set hls source");
    flush(&mut app, &mut pump);
    assert_eq!(video_node_text(&app, "video-error-readout"), "Error: none");
    assert!(video_node_text(&app, "video-table-readout").contains("live.m3u8"));

    press_test_id(app.surface_mut(), "preset-js").expect("select js");
    press_test_id(app.surface_mut(), "btn-set-source").expect("set blocked js");
    flush(&mut app, &mut pump);
    assert_eq!(
        video_node_text(&app, "video-error-readout"),
        "Error: InvalidArg"
    );

    press_test_id(app.surface_mut(), "preset-data").expect("select data");
    press_test_id(app.surface_mut(), "btn-set-source").expect("set blocked data");
    flush(&mut app, &mut pump);
    assert_eq!(
        video_node_text(&app, "video-error-readout"),
        "Error: InvalidArg"
    );

    press_test_id(app.surface_mut(), "btn-create-session").expect("failed create_session");
    flush(&mut app, &mut pump);
    assert_eq!(
        video_node_text(&app, "video-error-readout"),
        "Error: InvalidArg"
    );
    assert_eq!(
        video_node_text(&app, "badge-session"),
        "Session: #1",
        "failed create_session must leave active session intact"
    );
    assert_eq!(memory.session_count(), 1);

    // 5. Simulate ready & progress push events + live table fit/controls mutations.
    memory
        .simulate_ready(1, 60_000, 1920, 1080)
        .expect("simulate ready");
    press_test_id(app.surface_mut(), "btn-refresh-state").expect("refresh state");
    press_test_id(app.surface_mut(), "fit-cover").expect("fit cover");
    press_test_id(app.surface_mut(), "btn-toggle-controls").expect("toggle controls");
    flush(&mut app, &mut pump);

    assert!(video_node_text(&app, "video-snapshot-readout").contains("dur=60000ms"));
    assert!(video_node_text(&app, "video-events-readout").contains("state(s=1, Ready)"));
    assert!(memory
        .simulate_progress(1, 18_000, 30_000)
        .expect("simulate progress"));
    flush(&mut app, &mut pump);
    assert!(video_node_text(&app, "video-events-readout")
        .contains("progress(s=1, pos=18000/60000, buf=30000)"));
    {
        let row = app
            .surface()
            .store()
            .try_row::<VideoPlayer>(player_node)
            .expect("updated VideoPlayer row");
        assert_eq!(row.fit(), VideoResizeMode::Cover);
        assert!(!row.controls());
    }

    // 6. Malformed push event surfaces decode error cleanly.
    let _ = app.dispatch_direct_event(NV_MOD_VIDEO_SERVICE_ID, EVENT_READY, 0, &[0xFF]);
    flush(&mut app, &mut pump);
    assert!(video_node_text(&app, "video-error-readout").contains("Malformed video push event"));

    // 7. Pause and close session cleanly resets table session_id back to 0.
    press_test_id(app.surface_mut(), "btn-pause").expect("pause");
    press_test_id(app.surface_mut(), "btn-close-session").expect("close session");
    flush(&mut app, &mut pump);
    assert_eq!(video_node_text(&app, "badge-session"), "Session: none");
    assert_eq!(memory.session_count(), 0);
    assert_eq!(
        app.surface()
            .store()
            .try_row::<VideoPlayer>(player_node)
            .expect("VideoPlayer row")
            .session_id(),
        0
    );

    // 8. Unbinding Direct-FFI host resets capabilities and session state.
    let _ = app.bind_direct_host_sync(None);
    flush(&mut app, &mut pump);
    assert_eq!(
        video_node_text(&app, "video-capabilities-readout"),
        "Capabilities: (not queried)"
    );
    drop(bridge);
}

#[test]
fn install_video_web_ssr_emits_video_attrs_and_strips_blocked_uris() {
    let mut app = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, VideoShowcaseApp::new);
    let mut web = WebBackend::new();
    install_video_web(&mut web);

    app.surface_mut()
        .commit_to(FrameId(1), &mut web)
        .expect("initial web commit");

    let doc_safe = web.render_ssr_document(app.surface().store(), &SsrDocumentOptions::default());
    assert!(doc_safe.contains("<video"), "expected video tag: {doc_safe}");
    assert!(doc_safe.contains("playsinline"), "{doc_safe}");
    assert!(doc_safe.contains("controls"), "{doc_safe}");
    assert!(doc_safe.contains("object-fit:contain;"), "{doc_safe}");
    assert!(
        doc_safe.contains("src=\"https://cdn.nativeview.org/demo/intro.mp4\""),
        "expected safe SSR src: {doc_safe}"
    );

    // Switch fit -> Fill, toggle controls off, select blocked javascript: URI.
    press_test_id(app.surface_mut(), "fit-fill").expect("fit fill");
    press_test_id(app.surface_mut(), "btn-toggle-controls").expect("controls off");
    press_test_id(app.surface_mut(), "preset-js").expect("select js");
    app.surface_mut()
        .commit_to(FrameId(2), &mut web)
        .expect("blocked js commit");

    let doc_js = web.render_ssr_document(app.surface().store(), &SsrDocumentOptions::default());
    assert!(doc_js.contains("object-fit:fill;"), "{doc_js}");
    assert!(
        !doc_js.contains("src=\"javascript:"),
        "javascript: src must never appear in SSR: {doc_js}"
    );

    press_test_id(app.surface_mut(), "preset-data").expect("select data");
    app.surface_mut()
        .commit_to(FrameId(3), &mut web)
        .expect("blocked data commit");
    let doc_data = web.render_ssr_document(app.surface().store(), &SsrDocumentOptions::default());
    assert!(
        !doc_data.contains("src=\"data:"),
        "data: src must never appear in SSR: {doc_data}"
    );
}

#[test]
fn unbound_video_host_reports_error_gracefully() {
    let mut app = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, VideoShowcaseApp::new);
    let mut headless = HeadlessBackend::new();
    app.surface_mut()
        .commit_to(FrameId(1), &mut headless)
        .expect("commit");
    press_test_id(app.surface_mut(), "btn-create-session").expect("press create");
    app.surface_mut()
        .commit_to(FrameId(2), &mut headless)
        .expect("commit");
    assert_eq!(
        video_node_text(&app, "video-error-readout"),
        "Error: Video Direct-FFI host not bound"
    );
}
