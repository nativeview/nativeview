//! Live headless-Chrome `wasm-bindgen-test` verifying `packages/modules/webview/example`:
//! 1. `install_webview_web` (`WebViewWebSystem`) mounts a real sandboxed `<iframe>` with
//!    `sandbox="allow-scripts allow-forms"` and `referrerpolicy="no-referrer"`.
//! 2. `WebWebView` Direct-FFI (`0x001B`) creates a session, binds `data-nv-webview-session`,
//!    loads inline HTML (`srcdoc`), navigates safe `about:blank` (emitting `load_start`/`load_end`
//!    push events), posts messages, rejects blocked `javascript:alert(1)` / `file:///etc/passwd`
//!    with exact `InvalidArg`, and delivers sandboxed `evaluate_script` `PermissionDenied` via
//!    `WebHostDrainGuard` without manual `handle.flush()`.
//! 3. Closing a session with an invalid `initial_url` clears stale `srcdoc` and `src`.
//! 4. Dropping `WebWebViewShowcaseHandle` while a live session is open invokes `onSurfaceTeardown`
//!    and allows a fresh mount in the same container cleanly.

#![cfg(all(target_arch = "wasm32", feature = "web"))]

use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

wasm_bindgen_test_configure!(run_in_browser);

struct WebViewBrowserGuard {
    mount: web_sys::Element,
}

impl WebViewBrowserGuard {
    fn new(document: &web_sys::Document, id: &str) -> Self {
        let body = document.body().expect("body");
        let mount = document.create_element("div").expect("create mount div");
        mount.set_id(id);
        body.append_child(&mount).expect("append mount div");
        Self { mount }
    }
}

impl Drop for WebViewBrowserGuard {
    fn drop(&mut self) {
        self.mount.remove();
    }
}

fn query_el(document: &web_sys::Document, test_id: &str) -> web_sys::Element {
    document
        .query_selector(&format!("[data-testid=\"{test_id}\"]"))
        .expect("query_selector")
        .expect("element with data-testid must exist")
}

fn click_raw(document: &web_sys::Document, test_id: &str) {
    let el: web_sys::HtmlElement = query_el(document, test_id)
        .dyn_into()
        .expect("HtmlElement");
    el.click();
}

fn click_id(
    document: &web_sys::Document,
    handle: &nativeview_webview_showcase::web_mount::WebWebViewShowcaseHandle,
    test_id: &str,
) {
    click_raw(document, test_id);
    handle.flush();
}

async fn yield_turn() {
    let promise = js_sys::Promise::new(&mut |resolve, _| {
        let win = web_sys::window().expect("window");
        let _ = win.set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, 40);
    });
    let _ = JsFuture::from(promise).await;
}

#[wasm_bindgen_test]
async fn browser_webview_iframe_mount_safe_blocked_urls_and_raii_unmount() {
    let window = web_sys::window().expect("window");
    let document = window.document().expect("document");
    let guard = WebViewBrowserGuard::new(&document, "webview-wasm-test-root");

    let handle =
        nativeview_webview_showcase::web_mount::mount_webview_showcase("webview-wasm-test-root")
            .expect("mount_webview_showcase");
    handle.flush();

    // 1. Live DOM node is a sandboxed <iframe> with initial safe URL attribute.
    let iframe_el = query_el(&document, "webview-surface-node");
    assert!(iframe_el.tag_name().eq_ignore_ascii_case("iframe"));
    assert_eq!(
        iframe_el.get_attribute("sandbox").as_deref(),
        Some("allow-scripts allow-forms")
    );
    assert_eq!(
        iframe_el.get_attribute("referrerpolicy").as_deref(),
        Some("no-referrer")
    );
    assert!(
        query_el(&document, "webview-capabilities-readout")
            .text_content()
            .unwrap_or_default()
            .contains("supported=true")
    );

    // 2. Select safe `about:blank` and create session -> iframe binds data-nv-webview-session.
    click_id(&document, &handle, "preset-about");
    click_id(&document, &handle, "btn-create-session");
    let iframe_el = query_el(&document, "webview-surface-node");
    assert_eq!(
        iframe_el.get_attribute("data-nv-webview-session").as_deref(),
        Some("1")
    );
    assert_eq!(iframe_el.get_attribute("src").as_deref(), Some("about:blank"));

    // 3. Refresh nav state confirms live iframe attachment.
    click_id(&document, &handle, "btn-refresh-nav");
    assert!(
        query_el(&document, "webview-nav-readout")
            .text_content()
            .unwrap_or_default()
            .contains("attached=true")
    );

    // 4. load_html populates real `srcdoc`, then safe navigate to `about:blank` emits load_start/load_end
    //    push events drained automatically via WebHostDrainGuard.
    click_id(&document, &handle, "btn-load-html");
    let iframe: web_sys::HtmlIFrameElement = query_el(&document, "webview-surface-node")
        .dyn_into()
        .expect("HtmlIFrameElement");
    assert!(iframe.srcdoc().contains("NativeView Inline WebView"));

    click_raw(&document, "btn-navigate");
    yield_turn().await;
    let events_text = query_el(&document, "webview-events-readout")
        .text_content()
        .unwrap_or_default();
    assert!(
        events_text.contains("Push Events:") && !events_text.contains("Push Events: 0"),
        "expected real load_start/load_end push events via WebHostDrainGuard, got: {events_text}"
    );
    assert!(
        events_text.contains("load_start") || events_text.contains("load_end"),
        "expected load_start or load_end in last_event, got: {events_text}"
    );

    // 5. post_message succeeds against bound iframe contentWindow.
    click_id(&document, &handle, "btn-post-message");
    assert!(
        query_el(&document, "webview-events-readout")
            .text_content()
            .unwrap_or_default()
            .contains("Posted Messages: 1")
    );

    // 6. Blocked URLs (`javascript:alert(1)` and `file:///etc/passwd`) surface exact InvalidArg.
    click_id(&document, &handle, "preset-js");
    click_id(&document, &handle, "btn-navigate");
    assert_eq!(
        query_el(&document, "webview-error-readout")
            .text_content()
            .as_deref(),
        Some("Error: InvalidArg")
    );
    click_id(&document, &handle, "preset-file");
    click_id(&document, &handle, "btn-navigate");
    assert_eq!(
        query_el(&document, "webview-error-readout")
            .text_content()
            .as_deref(),
        Some("Error: InvalidArg")
    );

    // 7. Async evaluate_script on sandboxed iframe delivers PermissionDenied via WebHostDrainGuard
    //    after a browser turn BEFORE calling `handle.flush()`.
    click_id(&document, &handle, "btn-refresh-nav");
    assert_eq!(
        query_el(&document, "webview-error-readout")
            .text_content()
            .as_deref(),
        Some("Error: none")
    );
    click_raw(&document, "btn-eval-script");
    yield_turn().await;
    assert_eq!(
        query_el(&document, "webview-error-readout")
            .text_content()
            .as_deref(),
        Some("Error: PermissionDenied"),
        "evaluate_script PermissionDenied must drain via WebHostDrainGuard before manual flush()"
    );

    // 8. Load HTML again, select invalid preset-file, then close session -> srcdoc & src must clear!
    click_id(&document, &handle, "btn-load-html");
    let iframe: web_sys::HtmlIFrameElement = query_el(&document, "webview-surface-node")
        .dyn_into()
        .expect("HtmlIFrameElement");
    assert!(iframe.srcdoc().contains("NativeView Inline WebView"));
    click_id(&document, &handle, "preset-file");
    click_id(&document, &handle, "btn-close-session");
    let iframe: web_sys::HtmlIFrameElement = query_el(&document, "webview-surface-node")
        .dyn_into()
        .expect("HtmlIFrameElement");
    assert_eq!(iframe.get_attribute("data-nv-webview-session"), None);
    assert_eq!(
        iframe.get_attribute("srcdoc"),
        None,
        "closing session must clear stale srcdoc"
    );
    assert_eq!(
        iframe.get_attribute("src"),
        None,
        "closing session with invalid initial_url must clear stale src"
    );

    // 9. Live-session teardown on unmount: open a live session, drop handle WITHOUT close_session,
    //    verify DOM unmount, then mount a fresh handle and verify clean session binding.
    click_id(&document, &handle, "preset-about");
    click_id(&document, &handle, "btn-create-session");
    assert!(
        query_el(&document, "webview-surface-node")
            .get_attribute("data-nv-webview-session")
            .is_some()
    );
    drop(handle);
    assert_eq!(guard.mount.child_element_count(), 0);

    let handle2 =
        nativeview_webview_showcase::web_mount::mount_webview_showcase("webview-wasm-test-root")
            .expect("remount webview showcase after live-session teardown");
    handle2.flush();
    click_id(&document, &handle2, "preset-about");
    click_id(&document, &handle2, "btn-create-session");
    click_id(&document, &handle2, "btn-refresh-nav");
    assert!(
        query_el(&document, "webview-nav-readout")
            .text_content()
            .unwrap_or_default()
            .contains("attached=true"),
        "remounted showcase must cleanly bind a new live WebView session"
    );
    drop(handle2);
    assert_eq!(guard.mount.child_element_count(), 0);
}
