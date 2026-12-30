//! What a browser without newer CSS shows, in headless Chrome: it is told that none of [`nativeview_backend_web::WebCap`]
//! is there, as another NV module of the page would tell it.
//!
//! `CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="node $PWD/scripts/wasm-browser-test-runner.mjs" cargo test -p nativeview-backend-web --target wasm32-unknown-unknown --test wasm_old_browser`

#![cfg(target_arch = "wasm32")]

use nativeview_abi::NodeId;
use nativeview_tables::tables::register_core_tables;
use wasm_bindgen::JsValue;
use wasm_bindgen_test::wasm_bindgen_test_configure;

wasm_bindgen_test_configure!(run_in_browser);

fn make_mount_container(id: &str) -> web_sys::Element {
    register_core_tables();
    let doc = web_sys::window().expect("window").document().expect("document");
    let host = js_sys::Reflect::get(&doc, &JsValue::from_str("__nvHost")).expect("the host object");
    let host = if host.is_object() { host } else { js_sys::Object::new().into() };
    js_sys::Reflect::set(&host, &JsValue::from_str("caps"), &js_sys::Array::new()).expect("no capabilities");
    js_sys::Reflect::set(&doc, &JsValue::from_str("__nvHost"), &host).expect("the host object");
    assert_eq!(nativeview_backend_web::web_caps(), nativeview_backend_web::WebCaps::NONE);
    let root = doc.create_element("div").expect("a mount root");
    root.set_id(id);
    doc.body().expect("body").append_child(&root).expect("a mount root");
    root
}

fn query_node(root: &web_sys::Element, id: NodeId) -> Option<web_sys::Element> {
    root.query_selector(&format!("[data-nv-id=\"{}\"]", id.raw())).expect("querySelector")
}

#[path = "wasm_dom/surface_overlay.rs"]
mod surface_overlay;
