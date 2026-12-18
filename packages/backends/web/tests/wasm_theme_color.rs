//! Live browser chrome (`html.style.colorScheme` and `<meta name="theme-color">`) in real
//! headless Chrome: the page surface follows the app's outermost `color-scheme` declaration,
//! prefers authored `<meta name="theme-color" media="(prefers-color-scheme: …)">` else `<body>`
//! background, releases chrome on hide/unmount, and islands never touch document chrome.
//!
//! `CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="node $PWD/scripts/wasm-browser-test-runner.mjs" cargo test -p nativeview-backend-web --target wasm32-unknown-unknown --test wasm_theme_color`

#![cfg(target_arch = "wasm32")]

use nativeview_backend_web::WebBackend;
use nativeview_engine::StoreBackend;
use nativeview_store::{ChangeSet, NodeId, NodeStore};
use nativeview_tables::tables::{register_core_tables, ColorSchemeHint, Display, Layout, Visual};
use wasm_bindgen::JsCast;
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

wasm_bindgen_test_configure!(run_in_browser);

fn root_color_scheme(doc: &web_sys::Document) -> String {
    doc.document_element()
        .and_then(|e| e.dyn_into::<web_sys::HtmlElement>().ok())
        .and_then(|e| e.style().get_property_value("color-scheme").ok())
        .unwrap_or_default()
}

fn owned_theme_color(doc: &web_sys::Document) -> Option<String> {
    doc.query_selector("meta[data-nv-theme-color]")
        .ok()
        .flatten()
        .and_then(|m| m.get_attribute("content"))
}

fn first_theme_color_is_owned(doc: &web_sys::Document) -> bool {
    doc.query_selector("meta[name=\"theme-color\"]")
        .ok()
        .flatten()
        .is_some_and(|m| m.has_attribute("data-nv-theme-color"))
}

fn add_authored_meta(doc: &web_sys::Document, media: &str, content: &str) -> web_sys::Element {
    let meta = doc.create_element("meta").expect("meta");
    meta.set_attribute("name", "theme-color").expect("name");
    meta.set_attribute("media", media).expect("media");
    meta.set_attribute("content", content).expect("content");
    doc.head().expect("head").append_child(&meta).expect("append");
    meta
}

#[wasm_bindgen_test]
fn page_surface_syncs_document_color_scheme_and_theme_color_meta() {
    register_core_tables();
    let doc = web_sys::window().expect("window").document().expect("document");
    let body = doc.body().expect("body");
    let container = doc.create_element("div").expect("div");
    body.append_child(&container).expect("append");

    let light_meta = add_authored_meta(&doc, "(prefers-color-scheme: light)", "#f8fafc");
    let dark_meta = add_authored_meta(&doc, "(prefers-color-scheme: dark)", "#0f172a");

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = WebBackend::mount_into(container.clone());

    let theme = {
        let mut tx = store.tx();
        let theme = tx.create();
        tx.set_children(NodeId::ROOT, &[theme]);
        tx.commit_into(&mut changes);
        theme
    };
    backend.commit(&store, &changes).expect("commit auto");
    assert_eq!(root_color_scheme(&doc), "");
    assert_eq!(owned_theme_color(&doc), None);

    // Declaring dark sets color-scheme and inserts the owned theme-color before authored metas.
    {
        let mut tx = store.tx();
        tx.edit::<Visual>(theme).color_scheme(ColorSchemeHint::Dark);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("commit dark");
    assert_eq!(root_color_scheme(&doc), "dark");
    assert_eq!(owned_theme_color(&doc).as_deref(), Some("#0f172a"));
    assert!(first_theme_color_is_owned(&doc), "owned meta must precede authored metas");

    // Switching to light updates both.
    {
        let mut tx = store.tx();
        tx.edit::<Visual>(theme).color_scheme(ColorSchemeHint::Light);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("commit light");
    assert_eq!(root_color_scheme(&doc), "light");
    assert_eq!(owned_theme_color(&doc).as_deref(), Some("#f8fafc"));

    // Hiding the declarer clears both.
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(theme).display(Display::None);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("commit hidden");
    assert_eq!(root_color_scheme(&doc), "");
    assert_eq!(owned_theme_color(&doc), None);

    // Without authored metas, falls back to <body> computed background color.
    light_meta.remove();
    dark_meta.remove();
    body.style().set_property("background-color", "rgb(18, 24, 38)").expect("bg");
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(theme).display(Display::Flex);
        tx.edit::<Visual>(theme).color_scheme(ColorSchemeHint::Dark);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("commit dark fallback");
    assert_eq!(root_color_scheme(&doc), "dark");
    assert_eq!(owned_theme_color(&doc).as_deref(), Some("rgb(18, 24, 38)"));

    // Unmount releases document chrome.
    drop(backend);
    assert_eq!(root_color_scheme(&doc), "");
    assert_eq!(owned_theme_color(&doc), None);

    let _ = body.style().remove_property("background-color");
    container.remove();
}

#[wasm_bindgen_test]
fn scoped_island_never_touches_document_chrome() {
    register_core_tables();
    let doc = web_sys::window().expect("window").document().expect("document");
    let body = doc.body().expect("body");
    let island_el = doc.create_element("div").expect("div");
    island_el.set_attribute("data-nv-scope", "island").expect("scope");
    body.append_child(&island_el).expect("append");

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut island = WebBackend::mount_into(island_el.clone());

    {
        let mut tx = store.tx();
        let theme = tx.create();
        tx.edit::<Visual>(theme).color_scheme(ColorSchemeHint::Dark);
        tx.set_children(NodeId::ROOT, &[theme]);
        tx.commit_into(&mut changes);
    }
    island.commit(&store, &changes).expect("commit island");
    assert_eq!(root_color_scheme(&doc), "", "islands must not overwrite document color-scheme");
    assert_eq!(owned_theme_color(&doc), None, "islands must not insert document theme-color");

    drop(island);
    island_el.remove();
}
