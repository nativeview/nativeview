//! Live semantic color palettes (`:root{--nv-*}`) in real headless Chrome: a palette that
//! returns to an earlier value must win again (`Light -> Dark -> Light`), and a surface's palette
//! sheet leaves the document with the surface.
//!
//! `CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="node $PWD/scripts/wasm-browser-test-runner.mjs" cargo test -p nativeview-backend-web --target wasm32-unknown-unknown --test wasm_palette`

#![cfg(target_arch = "wasm32")]

use nativeview_abi::ColorRgba;
use nativeview_backend_web::WebBackend;
use nativeview_engine::StoreBackend;
use nativeview_store::{ChangeSet, NodeStore, SEMANTIC_COLOR_COUNT};
use nativeview_tables::style::semantic::SemanticColor;
use nativeview_tables::tables::register_core_tables;
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

wasm_bindgen_test_configure!(run_in_browser);

fn palette(r: u8) -> [ColorRgba; SEMANTIC_COLOR_COUNT] {
    [ColorRgba { r, g: 0, b: 0, a: 255 }; SEMANTIC_COLOR_COUNT]
}

fn var_on(el: &web_sys::Element) -> String {
    let style = web_sys::window()
        .expect("window")
        .get_computed_style(el)
        .expect("computed style")
        .expect("style declaration");
    let name = format!("--nv-{}", SemanticColor::NAMES[0]);
    style.get_property_value(&name).expect("custom property").trim().to_owned()
}

fn root_var(doc: &web_sys::Document) -> String {
    var_on(&doc.document_element().expect("html"))
}

fn commit_root_palette(backend: &mut WebBackend, store: &mut NodeStore, r: u8) {
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    tx.set_root_token_palette(palette(r));
    tx.commit_into(&mut changes);
    backend.commit(store, &changes).expect("commit");
}

#[wasm_bindgen_test]
fn island_palette_stays_inside_its_mount_root() {
    register_core_tables();
    let doc = web_sys::window().expect("window").document().expect("document");
    let body = doc.body().expect("body");
    let page_el = doc.create_element("div").expect("div");
    let island_el = doc.create_element("div").expect("div");
    island_el.set_attribute("data-nv-scope", "island").expect("scope attr");
    body.append_child(&page_el).expect("append");
    body.append_child(&island_el).expect("append");

    let (mut page_store, mut island_store) = (NodeStore::new(), NodeStore::new());
    let mut page = WebBackend::mount_into(page_el.clone());
    let mut island = WebBackend::mount_into(island_el.clone());
    commit_root_palette(&mut page, &mut page_store, 10);
    let page_value = root_var(&doc);
    commit_root_palette(&mut island, &mut island_store, 200);
    assert_eq!(root_var(&doc), page_value, "an island must not overwrite the page's :root tokens");
    assert_ne!(var_on(&island_el), page_value, "the island's tokens apply inside its mount root");
    assert_eq!(var_on(&page_el), page_value);

    drop(island);
    assert_eq!(var_on(&island_el), page_value, "the island's palette leaves with it");
    drop(page);
    page_el.remove();
    island_el.remove();
}

#[wasm_bindgen_test]
fn root_palette_returning_to_an_earlier_value_wins_again() {
    register_core_tables();
    let doc = web_sys::window().expect("window").document().expect("document");
    let container = doc.create_element("div").expect("div");
    doc.body().expect("body").append_child(&container).expect("append");
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = WebBackend::mount_into(container.clone());
    let sheets_before = js_sys::Reflect::get(&doc, &"adoptedStyleSheets".into())
        .map(|v| js_sys::Array::from(&v).length())
        .unwrap_or(0);

    let mut apply = |store: &mut NodeStore, r: u8| {
        let mut tx = store.tx();
        tx.set_root_token_palette(palette(r));
        tx.commit_into(&mut changes);
        backend.commit(store, &changes).expect("commit");
    };
    apply(&mut store, 10);
    let light = root_var(&doc);
    apply(&mut store, 200);
    let dark = root_var(&doc);
    assert_ne!(light, dark, "palette change must reach :root");
    apply(&mut store, 10);
    assert_eq!(root_var(&doc), light, "the earlier palette must win again");
    apply(&mut store, 200);
    assert_eq!(root_var(&doc), dark);

    drop(apply);
    drop(backend);
    let sheets_after = js_sys::Reflect::get(&doc, &"adoptedStyleSheets".into())
        .map(|v| js_sys::Array::from(&v).length())
        .unwrap_or(0);
    assert!(
        sheets_after <= sheets_before + 12,
        "only the shared cascade may stay adopted after unmount ({sheets_before} -> {sheets_after})"
    );
    assert_eq!(root_var(&doc), "", "the surface's palette leaves with it");
    container.remove();
}
