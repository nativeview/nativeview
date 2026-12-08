//! Live headless-Chrome tests verifying `ImageWebSystem` + `asset_web_url` (`asset://` ->
//! `assets/<rel>`), space percent-encoding, and traversal/backslash/NUL rejection in real DOM.

#![cfg(all(target_arch = "wasm32", feature = "web"))]

use nativeview_assets_showcase::web::start_assets_showcase;
use wasm_bindgen::JsCast;
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};
use web_sys::HtmlElement;

wasm_bindgen_test_configure!(run_in_browser);

#[wasm_bindgen_test]
fn assets_web_resolves_valid_uris_encodes_spaces_and_blocks_traversal() {
    let window = web_sys::window().expect("window");
    let doc = window.document().expect("document");
    let body = doc.body().expect("body");
    let mount = doc.create_element("div").expect("create mount div");
    mount.set_id("assets-browser-test");
    body.append_child(&mount).expect("append mount div");

    let handle = start_assets_showcase("assets-browser-test").expect("mount assets showcase");
    handle.flush();

    let by_tid = |tid: &str| {
        doc.query_selector(&format!("[data-testid='{tid}']"))
            .expect("querySelector")
            .expect("missing element with data-testid")
    };

    let click_tid = |tid: &str| {
        by_tid(tid)
            .dyn_into::<HtmlElement>()
            .expect("HtmlElement")
            .click();
    };

    // 1. Initial preset: asset://badges/ocean.png -> <img src="assets/badges/ocean.png">
    let img = by_tid("asset-preview-image");
    assert_eq!(img.tag_name(), "IMG");
    assert_eq!(
        img.get_attribute("src").as_deref(),
        Some("assets/badges/ocean.png")
    );
    assert!(
        by_tid("probe-web-url")
            .text_content()
            .unwrap_or_default()
            .contains("assets/badges/ocean.png")
    );

    // 2. Click Amber Tile (Space): asset://badges/amber tile.png -> assets/badges/amber%20tile.png
    click_tid("preset-amber-space");
    handle.flush();
    assert_eq!(
        img.get_attribute("src").as_deref(),
        Some("assets/badges/amber%20tile.png")
    );
    assert!(
        by_tid("telemetry-status")
            .text_content()
            .unwrap_or_default()
            .contains("VALID")
    );

    // 3. Click Traversal probe: asset://../secret.txt must NOT emit an unsafe src attribute.
    click_tid("preset-traversal");
    handle.flush();
    assert_eq!(
        img.get_attribute("src"),
        None,
        "rejected traversal asset:// URI must strip <img src>"
    );
    assert!(
        by_tid("telemetry-status")
            .text_content()
            .unwrap_or_default()
            .contains("REJECTED")
    );

    // 4. Click Backslash probe: asset://badges\win.png must also keep src absent.
    click_tid("preset-backslash");
    handle.flush();
    assert_eq!(
        img.get_attribute("src"),
        None,
        "rejected backslash asset:// URI must strip <img src>"
    );
    assert!(
        by_tid("telemetry-status")
            .text_content()
            .unwrap_or_default()
            .contains("REJECTED")
    );
    assert!(
        by_tid("probe-web-url")
            .text_content()
            .unwrap_or_default()
            .contains("rejected:")
    );

    // 5. Click NUL probe: asset://badges/bad%00null.png must also keep src absent.
    click_tid("preset-nul");
    handle.flush();
    assert_eq!(img.get_attribute("src"), None);
    assert!(
        by_tid("probe-web-url")
            .text_content()
            .unwrap_or_default()
            .contains("rejected:")
    );

    // 6. Clean unmount on drop.
    drop(handle);
    assert_eq!(mount.child_element_count(), 0);
    let _ = body.remove_child(&mount);
}
