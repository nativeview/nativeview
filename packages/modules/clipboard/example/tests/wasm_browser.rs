//! Live headless-Chrome `wasm-bindgen-test` verifying `WebClipboard` Direct-FFI
//! (`OwnedHostBridge`, `WebDirectState`, and `WebHostDrainGuard`) against stubbed
//! `navigator.clipboard` (`writeText`, `readText`, `write`, `read`) with RAII `Drop` cleanup and
//! clean DOM unmount.

#![cfg(all(target_arch = "wasm32", feature = "web"))]

use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

wasm_bindgen_test_configure!(run_in_browser);

struct ClipboardBrowserGuard {
    mount: web_sys::Element,
}

impl ClipboardBrowserGuard {
    fn new(document: &web_sys::Document, id: &str) -> Self {
        let body = document.body().expect("body");
        let mount = document.create_element("div").expect("create mount div");
        mount.set_id(id);
        body.append_child(&mount).expect("append mount div");
        install_clipboard_stub();
        Self { mount }
    }
}

impl Drop for ClipboardBrowserGuard {
    fn drop(&mut self) {
        self.mount.remove();
        uninstall_clipboard_stub();
    }
}

fn install_clipboard_stub() {
    let f = js_sys::Function::new_no_args(
        r#"
        const nav = globalThis.navigator;
        globalThis.__nvOrigClipboardDesc = Object.getOwnPropertyDescriptor(nav, 'clipboard');
        globalThis.__nvClipState = {
          plain: '',
          html: null,
          writeTextCalls: [],
          writeRichCalls: [],
          readTextCalls: 0,
          readCalls: 0,
        };
        const stub = {
          writeText: async (text) => {
            const s = String(text);
            globalThis.__nvClipState.plain = s;
            globalThis.__nvClipState.html = null;
            globalThis.__nvClipState.writeTextCalls.push(s);
          },
          readText: async () => {
            globalThis.__nvClipState.readTextCalls += 1;
            return globalThis.__nvClipState.plain;
          },
          write: async (items) => {
            const item = items && items[0];
            const entry = { plain: null, html: null };
            if (item && Array.isArray(item.types)) {
              if (item.types.includes('text/plain')) {
                entry.plain = await (await item.getType('text/plain')).text();
              }
              if (item.types.includes('text/html')) {
                entry.html = await (await item.getType('text/html')).text();
              }
            }
            globalThis.__nvClipState.plain = entry.plain ?? '';
            globalThis.__nvClipState.html = entry.html;
            globalThis.__nvClipState.writeRichCalls.push(entry);
          },
          read: async () => {
            globalThis.__nvClipState.readCalls += 1;
            const types = [];
            const map = {};
            if (globalThis.__nvClipState.plain !== null && globalThis.__nvClipState.plain !== '') {
              types.push('text/plain');
              map['text/plain'] = new Blob([globalThis.__nvClipState.plain], { type: 'text/plain' });
            }
            if (globalThis.__nvClipState.html !== null) {
              types.push('text/html');
              map['text/html'] = new Blob([globalThis.__nvClipState.html], { type: 'text/html' });
            }
            if (types.length === 0) return [];
            return [{
              types,
              getType: async (t) => map[t],
            }];
          },
        };
        Object.defineProperty(nav, 'clipboard', {
          configurable: true,
          writable: true,
          value: stub,
        });
        "#,
    );
    let _ = f.call0(&JsValue::UNDEFINED);
}

fn uninstall_clipboard_stub() {
    let f = js_sys::Function::new_no_args(
        r#"
        const nav = globalThis.navigator;
        if (globalThis.__nvOrigClipboardDesc) {
          Object.defineProperty(nav, 'clipboard', globalThis.__nvOrigClipboardDesc);
        } else {
          delete nav.clipboard;
        }
        delete globalThis.__nvOrigClipboardDesc;
        delete globalThis.__nvClipState;
        "#,
    );
    let _ = f.call0(&JsValue::UNDEFINED);
}

fn set_stub_external(plain: &str, html: Option<&str>) {
    let f = js_sys::Function::new_with_args(
        "plain, html",
        r#"
        globalThis.__nvClipState.plain = plain;
        globalThis.__nvClipState.html = html === undefined ? null : html;
        "#,
    );
    let html_val = match html {
        Some(h) => JsValue::from_str(h),
        None => JsValue::NULL,
    };
    let _ = f.call2(&JsValue::UNDEFINED, &JsValue::from_str(plain), &html_val);
}

fn read_stub_json() -> String {
    let f = js_sys::Function::new_no_args(
        "return JSON.stringify(globalThis.__nvClipState || {});",
    );
    f.call0(&JsValue::UNDEFINED)
        .expect("read stub state")
        .as_string()
        .unwrap_or_default()
}

async fn yield_browser_turn() {
    let promise = js_sys::Promise::new(&mut |resolve, _| {
        let win = web_sys::window().expect("window");
        let _ = win.set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, 15);
    });
    let _ = JsFuture::from(promise).await;
}

fn query_el(document: &web_sys::Document, test_id: &str) -> web_sys::HtmlElement {
    let sel = format!("[data-testid=\"{test_id}\"]");
    document
        .query_selector(&sel)
        .expect("query selector")
        .expect("control must exist in DOM")
        .dyn_into::<web_sys::HtmlElement>()
        .expect("HtmlElement")
}

fn click_control(document: &web_sys::Document, test_id: &str) {
    query_el(document, test_id).click();
}

#[wasm_bindgen_test]
async fn web_clipboard_direct_ffi_roundtrips_plain_rich_async_and_clear() {
    let window = web_sys::window().expect("window");
    let document = window.document().expect("document");
    let guard = ClipboardBrowserGuard::new(&document, "clipboard-test-root");

    let handle =
        nativeview_clipboard_showcase::web_mount::mount_clipboard_showcase("clipboard-test-root")
            .expect("mount_clipboard_showcase");

    assert_eq!(
        query_el(&document, "badge-has-text").text_content().as_deref(),
        Some("Empty")
    );

    // 1. Plain UTF-8 preset writes to navigator.clipboard.writeText & updates DOM.
    click_control(&document, "preset-hello");
    handle.flush();
    yield_browser_turn().await;
    assert_eq!(
        query_el(&document, "badge-has-text").text_content().as_deref(),
        Some("Has Text")
    );
    assert_eq!(
        query_el(&document, "clipboard-plain-readout")
            .text_content()
            .as_deref(),
        Some("Plain: Hello, Native View! 🚀")
    );
    assert_eq!(
        query_el(&document, "fmt-plain").text_content().as_deref(),
        Some("Plain: yes")
    );
    let snap_after_plain = read_stub_json();
    assert!(
        snap_after_plain.contains("Hello, Native View! 🚀"),
        "expected navigator.clipboard.writeText call, got: {snap_after_plain}"
    );

    // 2. Counter write increments and pushes to navigator.clipboard.writeText.
    click_control(&document, "action-write-counter");
    handle.flush();
    yield_browser_turn().await;
    assert_eq!(
        query_el(&document, "clipboard-plain-readout")
            .text_content()
            .as_deref(),
        Some("Plain: NativeView Clipboard Counter #1")
    );

    // 3. Rich multi-format write invokes navigator.clipboard.write(ClipboardItem) & sets HTML format.
    click_control(&document, "preset-rich-html");
    handle.flush();
    yield_browser_turn().await;
    assert_eq!(
        query_el(&document, "badge-formats").text_content().as_deref(),
        Some("Formats: Plain, HTML")
    );
    assert_eq!(
        query_el(&document, "clipboard-html-readout")
            .text_content()
            .as_deref(),
        Some("HTML: <strong>NativeView</strong> <em>Rich Summary</em>")
    );
    let snap_after_rich = read_stub_json();
    assert!(
        snap_after_rich.contains("<strong>NativeView</strong>"),
        "expected navigator.clipboard.write HTML blob, got: {snap_after_rich}"
    );

    // 4. Async readText() pulls external value from stubbed navigator.clipboard.readText().
    set_stub_external("From Browser Async Read", None);
    click_control(&document, "action-read-async");
    handle.flush();
    yield_browser_turn().await;
    handle.flush();
    assert_eq!(
        query_el(&document, "badge-last-op").text_content().as_deref(),
        Some("Read Async")
    );
    assert_eq!(
        query_el(&document, "clipboard-plain-readout")
            .text_content()
            .as_deref(),
        Some("Plain: From Browser Async Read")
    );

    // 5. Async read() pulls external rich item from stubbed navigator.clipboard.read().
    set_stub_external("Browser Rich Plain", Some("<em>Browser Rich HTML</em>"));
    click_control(&document, "action-read-rich-async");
    handle.flush();
    yield_browser_turn().await;
    handle.flush();
    assert_eq!(
        query_el(&document, "badge-last-op").text_content().as_deref(),
        Some("Read Rich Async")
    );
    assert_eq!(
        query_el(&document, "clipboard-plain-readout")
            .text_content()
            .as_deref(),
        Some("Plain: Browser Rich Plain")
    );
    assert_eq!(
        query_el(&document, "clipboard-html-readout")
            .text_content()
            .as_deref(),
        Some("HTML: <em>Browser Rich HTML</em>")
    );
    let snap_after_async = read_stub_json();
    assert!(
        snap_after_async.contains("\"readTextCalls\":1")
            && snap_after_async.contains("\"readCalls\":1"),
        "expected navigator.clipboard.readText and read calls, got: {snap_after_async}"
    );

    // 6. Clear empties shadow buffer, calls navigator.clipboard.writeText(''), and resets DOM.
    click_control(&document, "action-clear");
    handle.flush();
    yield_browser_turn().await;
    assert_eq!(
        query_el(&document, "badge-has-text").text_content().as_deref(),
        Some("Empty")
    );
    assert_eq!(
        query_el(&document, "badge-formats").text_content().as_deref(),
        Some("Formats: None")
    );
    assert_eq!(
        query_el(&document, "badge-last-op").text_content().as_deref(),
        Some("Cleared")
    );
    assert_eq!(
        query_el(&document, "clipboard-plain-readout")
            .text_content()
            .as_deref(),
        Some("Plain: (empty)")
    );

    // 7. Clean DOM unmount on Drop.
    drop(handle);
    assert_eq!(guard.mount.child_element_count(), 0);
}
