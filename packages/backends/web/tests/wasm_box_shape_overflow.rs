//! Real headless-Chrome `wasm32` integration tests for `BoxShape` `overflow: visible` SVG chrome,
//! nested background isolation, per-side border rings, and RTL logical border reparenting.

#![cfg(target_arch = "wasm32")]

use nativeview_abi::NodeId;
use nativeview_backend_web::WebBackend;
use nativeview_engine::StoreBackend;
use nativeview_store::{ChangeSet, Length, NodeStore, Rgba};
use nativeview_tables::tables::{register_core_tables, Layout, Visual};
use wasm_bindgen::JsCast;
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

wasm_bindgen_test_configure!(run_in_browser);

fn make_mount_container(id: &str) -> web_sys::Element {
    register_core_tables();
    let doc = web_sys::window()
        .expect("window")
        .document()
        .expect("document");
    if let Some(existing) = doc.get_element_by_id(id) {
        existing.remove();
    }
    let root = doc.create_element("div").expect("create div");
    root.set_id(id);
    doc.body()
        .expect("body")
        .append_child(&root)
        .expect("append mount root");
    root
}

fn query_node(root: &web_sys::Element, id: NodeId) -> Option<web_sys::Element> {
    root.query_selector(&format!("[data-nv-id=\"{}\"]", id.raw()))
        .expect("querySelector")
}

#[path = "wasm_dom/box_shape_overflow.rs"]
mod box_shape_overflow;
#[path = "wasm_dom/flat_clip_stripe.rs"]
mod flat_clip_stripe;
