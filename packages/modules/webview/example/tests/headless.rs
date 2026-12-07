//! Native headless verification of `WebViewShowcaseApp`:
//! - Direct-FFI `DirectWebViewClient` (`0x001B`) lifecycle, navigation, URL blocking (`InvalidArg`),
//!   `load_html`, history navigation + `set_allows_back_forward` (`PermissionDenied`), `post_message`,
//!   async `evaluate_script` (exact `NvModStatus` preservation), push events, and `nv.web_view` table.
//! - `install_webview_web` SSR `<iframe>` markup and unsafe `javascript:` / `file://` stripping.
#![cfg(not(target_arch = "wasm32"))]

use std::sync::{Arc, Mutex};

use nativeview_abi::{FrameId, NvModStatus, SurfaceId};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_headless::HeadlessBackend;
use nativeview_backend_skia_desktop::press_test_id;
use nativeview_backend_web::{SsrDocumentOptions, WebBackend};
use nativeview_engine::RuntimeApp;
use nativeview_tables::tables::TextContent;
use nativeview_tables::TestIdExt;
use nativeview_webview::{
    MemoryWebView, WebView, EVENT_MESSAGE, NV_MOD_WEB_VIEW_SERVICE_ID,
};
use nativeview_webview_showcase::app::WebViewShowcaseApp;
use nativeview_webview_showcase::desktop::WebViewDesktopBridge;
use nativeview_webview_web::install_webview_web;
use nv_runtime::direct::DirectHostPump;

static HEADLESS_WEBVIEW_LOCK: Mutex<()> = Mutex::new(());

fn node_text(app: &ReactiveRuntimeApp, test_id: &str) -> String {
    let store = app.surface().store();
    let id = store
        .get_by_test_id(test_id)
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
fn headless_direct_ffi_exercises_all_webview_ops_push_events_and_table_mutations() {
    let _guard = HEADLESS_WEBVIEW_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let memory = Arc::new(MemoryWebView::new());
    memory.set_script_evaluator(Some(Arc::new(|sid, script| {
        if script.contains("fail") {
            Err(NvModStatus::PermissionDenied)
        } else {
            Ok(format!("eval#{sid}:{script}"))
        }
    })));
    let bridge = WebViewDesktopBridge::try_with_backend(Arc::clone(&memory))
        .expect("register webview Direct-FFI ops");
    let mut pump = DirectHostPump::new();

    let mut app = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, WebViewShowcaseApp::new);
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

    // 1. Capabilities auto-queried on host bind and nv.web_view starts in SSR bootstrap mode.
    assert!(node_text(&app, "webview-capabilities-readout").contains("supported=true"));
    let surface_node = app
        .surface()
        .store()
        .get_by_test_id("webview-surface-node")
        .expect("webview surface node");
    {
        let row = app
            .surface()
            .store()
            .try_row::<WebView>(surface_node)
            .expect("WebView table row");
        assert_eq!(row.session_id(), 0);
        assert!(row.scrollable());
        assert_eq!(row.initial_url(), "https://nativeview.org/docs");
    }

    // 2. Create session -> nv.web_view table updates session_id and receives load_start/load_end.
    press_test_id(app.surface_mut(), "btn-create-session").expect("create session");
    flush(&mut app, &mut pump);
    assert_eq!(node_text(&app, "badge-session"), "Session: #1");
    assert_eq!(
        node_text(&app, "webview-current-url-readout"),
        "Current URL: https://nativeview.org/docs"
    );
    assert_eq!(
        app.surface()
            .store()
            .try_row::<WebView>(surface_node)
            .expect("WebView row")
            .session_id(),
        1
    );

    // 3. Navigate to about:blank, load_html, go_back, go_forward.
    press_test_id(app.surface_mut(), "preset-about").expect("select about:blank");
    press_test_id(app.surface_mut(), "btn-navigate").expect("navigate about:blank");
    flush(&mut app, &mut pump);
    assert_eq!(
        node_text(&app, "webview-current-url-readout"),
        "Current URL: about:blank"
    );
    assert!(node_text(&app, "webview-nav-readout").contains("back=true"));

    press_test_id(app.surface_mut(), "btn-load-html").expect("load html");
    flush(&mut app, &mut pump);
    assert_eq!(
        node_text(&app, "webview-current-url-readout"),
        "Current URL: https://nativeview.org/sandbox"
    );

    press_test_id(app.surface_mut(), "btn-go-back").expect("go back");
    flush(&mut app, &mut pump);
    assert_eq!(
        node_text(&app, "webview-current-url-readout"),
        "Current URL: about:blank"
    );
    assert!(node_text(&app, "webview-nav-readout").contains("fwd=true"));

    press_test_id(app.surface_mut(), "btn-go-forward").expect("go forward");
    flush(&mut app, &mut pump);
    assert_eq!(
        node_text(&app, "webview-current-url-readout"),
        "Current URL: https://nativeview.org/sandbox"
    );

    // 4. Disable back/forward policy -> go_back surfaces exact PermissionDenied.
    press_test_id(app.surface_mut(), "btn-toggle-bf").expect("disable back/forward");
    press_test_id(app.surface_mut(), "btn-go-back").expect("blocked go back");
    flush(&mut app, &mut pump);
    assert_eq!(
        node_text(&app, "webview-error-readout"),
        "Error: PermissionDenied"
    );
    press_test_id(app.surface_mut(), "btn-toggle-bf").expect("re-enable back/forward");
    flush(&mut app, &mut pump);

    // 5. Blocked URLs (`javascript:alert(1)` and `file:///etc/passwd`) surface exact InvalidArg,
    //    and failed create_session leaves active session #1 intact.
    press_test_id(app.surface_mut(), "preset-js").expect("select javascript:");
    press_test_id(app.surface_mut(), "btn-navigate").expect("navigate blocked js");
    flush(&mut app, &mut pump);
    assert_eq!(node_text(&app, "webview-error-readout"), "Error: InvalidArg");

    press_test_id(app.surface_mut(), "preset-file").expect("select file://");
    flush(&mut app, &mut pump);
    assert_eq!(
        node_text(&app, "webview-error-readout"),
        "Error: none",
        "local preset toggle must clear stale error readout"
    );
    press_test_id(app.surface_mut(), "btn-navigate").expect("navigate blocked file");
    flush(&mut app, &mut pump);
    assert_eq!(node_text(&app, "webview-error-readout"), "Error: InvalidArg");

    press_test_id(app.surface_mut(), "btn-create-session").expect("failed create_session");
    flush(&mut app, &mut pump);
    assert_eq!(node_text(&app, "webview-error-readout"), "Error: InvalidArg");
    assert_eq!(
        node_text(&app, "badge-session"),
        "Session: #1",
        "failed create_session must leave active session intact"
    );
    assert_eq!(memory.session_count(), 1);

    // 6. post_message, inbound page message push event, and async evaluate_script.
    press_test_id(app.surface_mut(), "btn-post-message").expect("post message");
    memory
        .emit_page_message(1, "pong:from-page")
        .expect("emit page message");
    press_test_id(app.surface_mut(), "btn-eval-script").expect("eval script");
    flush(&mut app, &mut pump);
    assert_eq!(
        node_text(&app, "webview-eval-readout"),
        "Eval Result: eval#1:document.title"
    );
    assert!(node_text(&app, "webview-events-readout").contains("Posted Messages: 1"));
    assert!(node_text(&app, "webview-events-readout").contains("pong:from-page"));

    // 7. Async evaluate_script preserves exact NvModStatus on error.
    memory.set_script_evaluator(Some(Arc::new(|_, _| Err(NvModStatus::PermissionDenied))));
    press_test_id(app.surface_mut(), "btn-eval-script").expect("eval error");
    flush(&mut app, &mut pump);
    assert_eq!(
        node_text(&app, "webview-error-readout"),
        "Error: PermissionDenied"
    );

    // 8. Toggle scrollable table property + malformed push payload error surfacing.
    press_test_id(app.surface_mut(), "btn-toggle-scrollable").expect("toggle scrollable");
    let _ = app.dispatch_direct_event(NV_MOD_WEB_VIEW_SERVICE_ID, EVENT_MESSAGE, 0, &[0xFF]);
    flush(&mut app, &mut pump);
    assert!(!app
        .surface()
        .store()
        .try_row::<WebView>(surface_node)
        .expect("WebView row")
        .scrollable());
    assert!(node_text(&app, "webview-error-readout").contains("Malformed push event"));

    // 9. Close session resets table session_id back to 0, clears last_eval_result, and closes MemoryWebView session.
    press_test_id(app.surface_mut(), "btn-close-session").expect("close session");
    flush(&mut app, &mut pump);
    assert_eq!(node_text(&app, "badge-session"), "Session: none");
    assert_eq!(node_text(&app, "webview-eval-readout"), "Eval Result: (none)");
    assert_eq!(memory.session_count(), 0);
    assert_eq!(
        app.surface()
            .store()
            .try_row::<WebView>(surface_node)
            .expect("WebView row")
            .session_id(),
        0
    );

    // 10. Unbinding Direct-FFI host resets capabilities and session state.
    let _ = app.bind_direct_host_sync(None);
    flush(&mut app, &mut pump);
    assert_eq!(
        node_text(&app, "webview-capabilities-readout"),
        "Capabilities: (not queried)"
    );
    drop(bridge);
}

#[test]
fn install_webview_web_ssr_emits_sandboxed_iframe_and_strips_blocked_urls() {
    let mut app = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, WebViewShowcaseApp::new);
    let mut web = WebBackend::new();
    install_webview_web(&mut web);

    app.surface_mut()
        .commit_to(FrameId(1), &mut web)
        .expect("initial web commit");

    let doc_safe = web.render_ssr_document(app.surface().store(), &SsrDocumentOptions::default());
    assert!(doc_safe.contains("<iframe"), "expected iframe tag: {doc_safe}");
    assert!(
        doc_safe.contains("sandbox=\"allow-scripts allow-forms\""),
        "expected sandbox attr: {doc_safe}"
    );
    assert!(
        doc_safe.contains("referrerpolicy=\"no-referrer\""),
        "expected referrerpolicy attr: {doc_safe}"
    );
    assert!(
        doc_safe.contains("src=\"https://nativeview.org/docs\""),
        "expected safe SSR src: {doc_safe}"
    );

    // Toggle scrollable off -> scrolling="no" emitted in SSR.
    press_test_id(app.surface_mut(), "btn-toggle-scrollable").expect("toggle scrollable");
    // Switch to blocked javascript: URL -> SSR must strip src completely.
    press_test_id(app.surface_mut(), "preset-js").expect("select javascript:");
    app.surface_mut()
        .commit_to(FrameId(2), &mut web)
        .expect("blocked web commit");

    let doc_js = web.render_ssr_document(app.surface().store(), &SsrDocumentOptions::default());
    assert!(doc_js.contains("scrolling=\"no\""), "{doc_js}");
    assert!(
        !doc_js.contains("src=\"javascript:"),
        "javascript: src must never appear in SSR: {doc_js}"
    );

    press_test_id(app.surface_mut(), "preset-file").expect("select file://");
    app.surface_mut()
        .commit_to(FrameId(3), &mut web)
        .expect("file blocked commit");
    let doc_file = web.render_ssr_document(app.surface().store(), &SsrDocumentOptions::default());
    assert!(
        !doc_file.contains("src=\"file:"),
        "file:// src must never appear in SSR: {doc_file}"
    );
}

#[test]
fn unbound_webview_host_reports_error_gracefully() {
    let mut app = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, WebViewShowcaseApp::new);
    let mut headless = HeadlessBackend::new();
    app.surface_mut()
        .commit_to(FrameId(1), &mut headless)
        .expect("commit");
    press_test_id(app.surface_mut(), "btn-create-session").expect("press create");
    app.surface_mut()
        .commit_to(FrameId(2), &mut headless)
        .expect("commit");
    assert_eq!(
        node_text(&app, "webview-error-readout"),
        "Error: WebView Direct-FFI host not bound"
    );
}
