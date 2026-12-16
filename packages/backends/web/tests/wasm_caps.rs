//! Real headless-Chrome `wasm32` checks of [`nativeview_backend_web::web_caps`]: probed once,
//! published on `document.__nvHost.caps`, and consistent with direct browser feature checks.
//!
//! `CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="node $PWD/scripts/wasm-browser-test-runner.mjs" cargo test -p nativeview-backend-web --target wasm32-unknown-unknown --test wasm_caps`

#![cfg(target_arch = "wasm32")]

use nativeview_backend_web::{web_caps, WebCap, WebCapProbe, WebCaps};
use wasm_bindgen::JsValue;
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

wasm_bindgen_test_configure!(run_in_browser);

fn published_names() -> Vec<String> {
    let doc = web_sys::window().unwrap().document().unwrap();
    let host = js_sys::Reflect::get(&doc, &JsValue::from_str("__nvHost")).unwrap();
    let caps = js_sys::Reflect::get(&host, &JsValue::from_str("caps")).unwrap();
    js_sys::Array::from(&caps).iter().filter_map(|v| v.as_string()).collect()
}

fn css_supports(cond: &str) -> bool {
    let css = js_sys::Reflect::get(&js_sys::global(), &JsValue::from_str("CSS")).unwrap();
    let supports: js_sys::Function = js_sys::Reflect::get(&css, &JsValue::from_str("supports")).unwrap().into();
    supports.call1(&css, &JsValue::from_str(cond)).unwrap().is_truthy()
}

#[wasm_bindgen_test]
fn caps_are_cached_published_and_match_direct_probes() {
    let caps = web_caps();
    assert_eq!(web_caps(), caps, "second call must return the cached set");

    let names = published_names();
    assert_eq!(names, caps.iter().map(WebCap::name).collect::<Vec<_>>());
    assert_eq!(WebCaps::from_names(names.iter().map(String::as_str)), caps);

    for cap in WebCap::ALL {
        if let WebCapProbe::Css(cond) = cap.probe() {
            assert_eq!(caps.has(cap), css_supports(cond), "{} ({cond})", cap.name());
        }
    }

    // Headless Chrome ships these; a probe regression shows up as a missing bit.
    for cap in [WebCap::Popover, WebCap::ScrollEnd, WebCap::AnchorPositioning, WebCap::SmoothScroll] {
        assert!(caps.has(cap), "{} expected in Chrome", cap.name());
    }
    let has_close_watcher = js_sys::Reflect::has(&js_sys::global(), &JsValue::from_str("CloseWatcher")).unwrap();
    assert_eq!(caps.has(WebCap::CloseWatcher), has_close_watcher);
    let nav = js_sys::Reflect::get(&js_sys::global(), &JsValue::from_str("navigator")).unwrap();
    let touch_points = js_sys::Reflect::get(&nav, &JsValue::from_str("maxTouchPoints")).unwrap();
    assert_eq!(caps.has(WebCap::Touch), touch_points.as_f64().unwrap_or(0.0) > 0.0);
    let has_vk = js_sys::Reflect::has(&nav, &JsValue::from_str("virtualKeyboard")).unwrap();
    assert_eq!(caps.has(WebCap::VirtualKeyboard), has_vk);
}
