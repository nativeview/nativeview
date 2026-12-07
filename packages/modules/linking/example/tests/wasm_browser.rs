//! Live headless-Chrome `wasm-bindgen-test` verifying `packages/modules/linking/example`:
//! 1. `LinkWebSystem` emits a real DOM `<a href target rel>` for `linking-anchor-node`, updates
//!    `target`/`rel` live, and strips unsafe `javascript:` hrefs from the DOM.
//! 2. `WebLinking` Direct-FFI (`OwnedHostBridge` + `WebDirectState`) invokes `window.open` for
//!    safe external `https://` URLs while blocking `javascript:` and non-external `nv://` schemes.
//! 3. Dropping `WebLinkingShowcaseHandle` cleanly unmounts the showcase DOM.

#![cfg(all(target_arch = "wasm32", feature = "web"))]

use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

wasm_bindgen_test_configure!(run_in_browser);

struct BrowserTestGuard {
    mount: web_sys::Element,
}

impl BrowserTestGuard {
    fn new(document: &web_sys::Document, id: &str) -> Self {
        let body = document.body().expect("body");
        let mount = document.create_element("div").expect("create mount div");
        mount.set_id(id);
        body.append_child(&mount).expect("append mount div");
        install_window_open_recorder();
        Self { mount }
    }
}

impl Drop for BrowserTestGuard {
    fn drop(&mut self) {
        self.mount.remove();
        uninstall_window_open_recorder();
    }
}

fn install_window_open_recorder() {
    let f = js_sys::Function::new_no_args(
        r#"
        globalThis.__nvOrigWindowOpen = globalThis.open;
        globalThis.__nvOpenedUrls = [];
        globalThis.open = (url, target, features) => {
          globalThis.__nvOpenedUrls.push(String(url));
          return { closed: false };
        };
        "#,
    );
    let _ = f.call0(&JsValue::UNDEFINED);
}

fn uninstall_window_open_recorder() {
    let f = js_sys::Function::new_no_args(
        r#"
        if (globalThis.__nvOrigWindowOpen) {
          globalThis.open = globalThis.__nvOrigWindowOpen;
        }
        delete globalThis.__nvOrigWindowOpen;
        delete globalThis.__nvOpenedUrls;
        "#,
    );
    let _ = f.call0(&JsValue::UNDEFINED);
}

fn take_opened_urls() -> Vec<String> {
    let f = js_sys::Function::new_no_args(
        r#"
        const out = (globalThis.__nvOpenedUrls || []).slice();
        globalThis.__nvOpenedUrls = [];
        return out;
        "#,
    );
    let raw = f.call0(&JsValue::UNDEFINED).expect("read opened urls");
    let arr = js_sys::Array::from(&raw);
    let mut out = Vec::with_capacity(arr.length() as usize);
    for entry in arr.iter() {
        out.push(entry.as_string().unwrap_or_default());
    }
    out
}

fn by_test_id(document: &web_sys::Document, test_id: &str) -> web_sys::Element {
    document
        .query_selector(&format!("[data-testid=\"{test_id}\"]"))
        .expect("query_selector")
        .expect("element with data-testid must exist")
}

fn click_test_id(
    document: &web_sys::Document,
    handle: &nativeview_linking_showcase::web_mount::WebLinkingShowcaseHandle,
    test_id: &str,
) {
    let el: web_sys::HtmlElement = by_test_id(document, test_id)
        .dyn_into()
        .expect("element must be HtmlElement");
    el.click();
    handle.flush();
}

#[wasm_bindgen_test]
fn web_linking_anchor_attrs_direct_ffi_open_and_xss_guard() {
    let window = web_sys::window().expect("window");
    let document = window.document().expect("document");
    let guard = BrowserTestGuard::new(&document, "linking-wasm-test-root");

    let handle = nativeview_linking_showcase::web_mount::mount_linking_showcase(
        "linking-wasm-test-root",
    )
    .expect("mount linking showcase");
    handle.flush();

    // 1. Anchor node rendered as `<a>` with safe href, `_blank`, and `noopener noreferrer`.
    let anchor = by_test_id(&document, "linking-anchor-node");
    assert!(anchor.tag_name().eq_ignore_ascii_case("a"));
    assert_eq!(
        anchor.get_attribute("href").as_deref(),
        Some("https://nativeview.org/docs")
    );
    assert_eq!(anchor.get_attribute("target").as_deref(), Some("_blank"));
    assert_eq!(
        anchor.get_attribute("rel").as_deref(),
        Some("noopener noreferrer")
    );

    // 2. Live target & rel updates reflect on DOM `<a>` attributes.
    click_test_id(&document, &handle, "target-parent");
    click_test_id(&document, &handle, "rel-nofollow");
    let anchor = by_test_id(&document, "linking-anchor-node");
    assert_eq!(anchor.get_attribute("target").as_deref(), Some("_parent"));
    assert_eq!(anchor.get_attribute("rel").as_deref(), Some("nofollow"));

    // 3. Direct-FFI `can_open_url` & `open_url` on HTTPS invokes real `window.open`.
    click_test_id(&document, &handle, "btn-can-open");
    assert!(by_test_id(&document, "linking-check-result")
        .text_content()
        .unwrap_or_default()
        .contains("Allowed (true)"));
    click_test_id(&document, &handle, "btn-open-url");
    assert_eq!(
        take_opened_urls(),
        vec!["https://nativeview.org/docs".to_owned()]
    );

    // 4. Switching to `javascript:alert(1)` removes `href` from DOM and blocks `window.open`.
    click_test_id(&document, &handle, "preset-blocked");
    let anchor = by_test_id(&document, "linking-anchor-node");
    assert_eq!(
        anchor.get_attribute("href"),
        None,
        "javascript: href must be stripped from live DOM <a>"
    );
    click_test_id(&document, &handle, "btn-can-open");
    assert!(by_test_id(&document, "linking-check-result")
        .text_content()
        .unwrap_or_default()
        .contains("Denied (false)"));
    click_test_id(&document, &handle, "btn-open-url");
    assert!(
        take_opened_urls().is_empty(),
        "blocked javascript: URL must never reach window.open"
    );

    // 5. Non-external `nv://` scheme is blocked by WebLinking's external-URL guard on Web.
    click_test_id(&document, &handle, "preset-deeplink");
    click_test_id(&document, &handle, "btn-can-open");
    assert!(by_test_id(&document, "linking-check-result")
        .text_content()
        .unwrap_or_default()
        .contains("Denied (false)"));
    click_test_id(&document, &handle, "btn-open-url");
    assert!(
        take_opened_urls().is_empty(),
        "non-external nv:// URL must not reach window.open on Web"
    );

    // 6. Clean Drop teardown removes all mounted DOM nodes.
    drop(handle);
    assert_eq!(guard.mount.child_element_count(), 0);
}
