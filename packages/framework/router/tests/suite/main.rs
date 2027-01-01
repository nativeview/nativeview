//! Consolidated integration test binary for `nativeview-router`.
//!
//! `tests/wasm_browser.rs` stays standalone because it uses `wasm_bindgen_test`.
#![cfg(test)]

nativeview_test_support::install_counting_allocator!();

mod cfg_and_fallback;
mod channel;
#[cfg(feature = "devtools")]
mod devtools;
mod hero;
mod hero_release;
mod history_arrival;
mod location;
mod mobile_back;
mod notification_drain;
mod parity;
mod retention;
mod routes_and_state;
mod title_sync;
mod url_state;
mod view_ui;
mod view_ui_regression;
mod walk;
mod navigation;
mod web_history;
mod zero_alloc;

#[track_caller]
fn mounted_node(surface: &nativeview_view::ReactiveSurface, name: &str) -> nativeview_store::NodeId {
    use nativeview_tables::TestIdExt;
    surface
        .store()
        .find_by_test_id(name)
        .expect("mounted test node")
}

fn page_translation(surface: &nativeview_view::ReactiveSurface, name: &str) -> f32 {
    wrapper_translation(surface, name).0
}

fn wrapper_translation(surface: &nativeview_view::ReactiveSurface, name: &str) -> (f32, f32) {
    let store = surface.store();
    let node = mounted_node(surface, name);
    let wrapper = store.parent(node).expect("retained page wrapper");
    store
        .try_row::<nativeview_tables::tables::Transform>(wrapper)
        .map_or((0., 0.), |r| (r.translate_x(), r.translate_y()))
}
