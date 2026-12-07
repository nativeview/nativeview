//! Live headless-Chrome `wasm-bindgen-test` verifying `WebSystemEnv` (`matchMedia`,
//! `devicePixelRatio`, `navigator.language`, `Intl`) over Direct-FFI via
//! `start_surface_app_with_mode` + `OwnedHostBridge`, live `languagechange` push-event delivery
//! through `WebSystemEnvHost::subscribe` + `WebHostDrainGuard` (before `handle.flush()`), and
//! clean RAII `Drop` unmount.

#![cfg(all(target_arch = "wasm32", feature = "web"))]

use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

wasm_bindgen_test_configure!(run_in_browser);

struct SystemEnvBrowserGuard {
    mount: web_sys::Element,
}

impl SystemEnvBrowserGuard {
    fn new(document: &web_sys::Document, id: &str) -> Self {
        let body = document.body().expect("body");
        let mount = document.create_element("div").expect("create mount div");
        mount.set_id(id);
        body.append_child(&mount).expect("append mount div");
        Self { mount }
    }
}

impl Drop for SystemEnvBrowserGuard {
    fn drop(&mut self) {
        self.mount.remove();
    }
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

async fn yield_browser_turn() {
    let promise = js_sys::Promise::new(&mut |resolve, _| {
        let win = web_sys::window().expect("window");
        let _ = win.set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, 25);
    });
    let _ = JsFuture::from(promise).await;
}

#[wasm_bindgen_test]
async fn browser_web_system_env_direct_ffi_hydrates_live_theme_dpr_locale_and_unmounts_cleanly() {
    let window = web_sys::window().expect("window");
    let document = window.document().expect("document");
    let guard = SystemEnvBrowserGuard::new(&document, "system-env-test-root");

    let handle =
        nativeview_system_env_showcase::web_mount::mount_system_env_showcase("system-env-test-root")
            .expect("mount_system_env_showcase");

    // 1. Live WebSystemEnv::get_theme() color-scheme & DPR readouts.
    let scheme_badge = query_el(&document, "badge-scheme")
        .text_content()
        .unwrap_or_default();
    assert!(
        scheme_badge == "Scheme: Light" || scheme_badge == "Scheme: Dark",
        "expected Light or Dark color scheme from matchMedia, got: {scheme_badge}"
    );

    let scale_readout = query_el(&document, "env-theme-scale")
        .text_content()
        .unwrap_or_default();
    let dpr = window.device_pixel_ratio();
    let expected_dpr_x100 = (dpr * 100.0).round().clamp(1.0, f64::from(u16::MAX)) as u16;
    assert!(
        scale_readout.contains(&format!("({expected_dpr_x100})")),
        "expected DPR x100 ({expected_dpr_x100}) in scale readout, got: {scale_readout}"
    );

    // 2. Live WebSystemEnv::get_locale() BCP-47 tag & IANA timezone readouts.
    let locale_readout = query_el(&document, "env-locale-tag")
        .text_content()
        .unwrap_or_default();
    assert!(
        locale_readout.starts_with("Locale: tag=") && !locale_readout.contains("tag= |"),
        "expected non-empty BCP-47 locale tag from navigator.language, got: {locale_readout}"
    );

    let tz_readout = query_el(&document, "env-locale-tz")
        .text_content()
        .unwrap_or_default();
    let tz_val = tz_readout.strip_prefix("Timezone: ").unwrap_or("");
    assert!(
        !tz_val.is_empty() && tz_val != "(unbound)",
        "expected live IANA timezone from Intl.DateTimeFormat, got: {tz_readout}"
    );

    assert_eq!(
        query_el(&document, "env-status-readout")
            .text_content()
            .as_deref(),
        Some("Status: OK")
    );

    // 3. Dispatch real browser `languagechange` event and verify WebSystemEnvHost::subscribe +
    //    WebHostDrainGuard push & drain into the DOM BEFORE calling `handle.flush()`.
    let before_events: u32 = query_el(&document, "env-events-count")
        .text_content()
        .unwrap_or_default()
        .strip_prefix("Push Events Received: ")
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    let lang_event = web_sys::Event::new("languagechange").expect("create languagechange event");
    window
        .dispatch_event(&lang_event)
        .expect("dispatch languagechange event");
    yield_browser_turn().await;
    let after_events: u32 = query_el(&document, "env-events-count")
        .text_content()
        .unwrap_or_default()
        .strip_prefix("Push Events Received: ")
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    assert!(
        after_events > before_events,
        "expected WebSystemEnvHost::subscribe + WebHostDrainGuard to increment Push Events Received before flush() (before={before_events}, after={after_events})"
    );
    assert_eq!(
        query_el(&document, "badge-last-op")
            .text_content()
            .as_deref(),
        Some("Locale Event")
    );

    // 4. Clicking Refresh re-invokes DirectSystemEnvClient cleanly without error.
    query_el(&document, "action-refresh").click();
    handle.flush();
    assert_eq!(
        query_el(&document, "badge-last-op")
            .text_content()
            .as_deref(),
        Some("Refreshed")
    );
    assert_eq!(
        query_el(&document, "env-status-readout")
            .text_content()
            .as_deref(),
        Some("Status: OK")
    );

    // 5. Clean unmount removes all rendered DOM nodes before RAII guard drops the container.
    drop(handle);
    assert_eq!(guard.mount.child_element_count(), 0);
}
