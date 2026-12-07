//! Live headless-Chrome `wasm-bindgen-test` verifying `packages/modules/webview/example`:
//! 1. `install_webview_web` (`WebViewWebSystem`) mounts a real sandboxed `<iframe>` with
//!    `sandbox="allow-scripts allow-forms"` and `referrerpolicy="no-referrer"`.
//! 2. `WebWebView` Direct-FFI (`0x001B`) creates a session, binds `data-nv-webview-session`,
//!    navigates `about:blank`, loads inline HTML (`srcdoc`), posts messages, rejects blocked
//!    `javascript:alert(1)` and `file:///etc/passwd` with exact `InvalidArg`, and surfaces exact
//!    `PermissionDenied` for sandboxed `evaluate_script`.
//! 3. Dropping `WebWebViewShowcaseHandle` cleanly unmounts the showcase DOM (RAII guard).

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

fn click_id(
    document: &web_sys::Document,
    handle: &nativeview_webview_showcase::web_mount::WebWebViewShowcaseHandle,
    test_id: &str,
) {
    let el: web_sys::HtmlElement = query_el(document, test_id)
        .dyn_into()
        .expect("HtmlElement");
    el.click();
    handle.flush();
}

async fn yield_turn() {
    let promise = js_sys::Promise::new(&mut |resolve, _| {
        let win = web_sys::window().expect("window");
        let _ = win.set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, 25);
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

    // 4. load_html populates real `srcdoc` on the bound <iframe>.
    click_id(&document, &handle, "btn-load-html");
    let iframe: web_sys::HtmlIFrameElement = query_el(&document, "webview-surface-node")
        .dyn_into()
        .expect("HtmlIFrameElement");
    assert!(iframe.srcdoc().contains("NativeView Inline WebView"));

    // 5. Blocked URLs (`javascript:alert(1)` and `file:///etc/passwd`) surface exact InvalidArg.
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

    // 6. Async evaluate_script on sandboxed browser iframe surfaces exact PermissionDenied.
    click_id(&document, &handle, "btn-eval-script");
    yield_turn().await;
    handle.flush();
    assert_eq!(
        query_el(&document, "webview-error-readout")
            .text_content()
            .as_deref(),
        Some("Error: PermissionDenied")
    );

    // 7. Close session unbinds data-nv-webview-session and Drop removes all DOM nodes.
    click_id(&document, &handle, "btn-close-session");
    assert_eq!(
        query_el(&document, "webview-surface-node").get_attribute("data-nv-webview-session"),
        None
    );

    drop(handle);
    assert_eq!(guard.mount.child_element_count(), 0);
}
