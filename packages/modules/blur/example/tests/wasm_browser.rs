//! Live headless-Chrome `wasm-bindgen-test` verifying `WebBackend` + `BlurWebSystem` mount,
//! real CSS `backdrop-filter: blur(...)` updates across `BlurMaterial` and `intensity` changes,
//! tint background updates/removal, and clean DOM teardown on `Drop`.

#![cfg(all(target_arch = "wasm32", feature = "web"))]

use wasm_bindgen::JsCast;
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

wasm_bindgen_test_configure!(run_in_browser);

struct DomMountGuard {
    el: web_sys::Element,
}

impl DomMountGuard {
    fn new(document: &web_sys::Document, id: &str) -> Self {
        let body = document.body().expect("body");
        let el = document.create_element("div").expect("create mount div");
        el.set_id(id);
        body.append_child(&el).expect("append mount div");
        Self { el }
    }
}

impl Drop for DomMountGuard {
    fn drop(&mut self) {
        self.el.remove();
    }
}

fn click_test_id(document: &web_sys::Document, test_id: &str) {
    let selector = format!("[data-testid=\"{test_id}\"]");
    document
        .query_selector(&selector)
        .expect("query selector")
        .expect("target test_id element must exist in DOM")
        .dyn_into::<web_sys::HtmlElement>()
        .expect("HtmlElement")
        .click();
}

#[wasm_bindgen_test]
fn blur_web_showcase_updates_backdrop_filter_tint_and_tears_down_cleanly() {
    let window = web_sys::window().expect("window");
    let document = window.document().expect("document");
    let mount = DomMountGuard::new(&document, "blur-test-root");

    let handle = nativeview_blur_showcase::web_mount::mount_blur_showcase("blur-test-root")
        .expect("mount_blur_showcase");

    let card = document
        .query_selector("[data-testid=\"blur-surface-card\"]")
        .expect("query blur card")
        .expect("blur-surface-card must exist in DOM");
    let initial_cs = window
        .get_computed_style(&card)
        .expect("computed style")
        .expect("computed style present");
    let initial_backdrop = initial_cs
        .get_property_value("backdrop-filter")
        .expect("backdrop-filter");
    assert_eq!(
        initial_backdrop, "blur(16px)",
        "initial Regular @ 100% must emit backdrop-filter: blur(16px)"
    );
    let initial_bg = initial_cs
        .get_property_value("background-color")
        .expect("background-color");
    assert!(
        initial_bg.starts_with("rgba(241, 245, 249,"),
        "expected FrostedLight tint background-color, got `{initial_bg}`"
    );

    // Switch material to Thick (24px) then scale intensity to 25% (6px).
    click_test_id(&document, "material-thick");
    handle.flush();
    let thick_backdrop = window
        .get_computed_style(&card)
        .expect("cs")
        .expect("cs")
        .get_property_value("backdrop-filter")
        .expect("backdrop-filter");
    assert_eq!(thick_backdrop, "blur(24px)");

    click_test_id(&document, "intensity-low");
    handle.flush();
    let scaled_backdrop = window
        .get_computed_style(&card)
        .expect("cs")
        .expect("cs")
        .get_property_value("backdrop-filter")
        .expect("backdrop-filter");
    assert_eq!(scaled_backdrop, "blur(6px)");

    // Cycle material from Thick -> Chrome @ 100% (20px).
    click_test_id(&document, "intensity-full");
    handle.flush();
    click_test_id(&document, "action-cycle-material");
    handle.flush();
    let chrome_backdrop = window
        .get_computed_style(&card)
        .expect("cs")
        .expect("cs")
        .get_property_value("backdrop-filter")
        .expect("backdrop-filter");
    assert_eq!(chrome_backdrop, "blur(20px)");

    // Switch tint to Deep Indigo, then clear tint with None.
    click_test_id(&document, "tint-indigo");
    handle.flush();
    let indigo_bg = window
        .get_computed_style(&card)
        .expect("cs")
        .expect("cs")
        .get_property_value("background-color")
        .expect("background-color");
    assert!(
        indigo_bg.starts_with("rgba(49, 46, 129,"),
        "expected DeepIndigo rgba background-color, got `{indigo_bg}`"
    );

    click_test_id(&document, "tint-none");
    handle.flush();
    let cleared_bg = window
        .get_computed_style(&card)
        .expect("cs")
        .expect("cs")
        .get_property_value("background-color")
        .expect("background-color");
    assert_eq!(
        cleared_bg, "rgba(0, 0, 0, 0)",
        "BlurTint::None must clear tint background-color"
    );

    // Crisp foreground title tracks the active material.
    let title = document
        .query_selector("[data-testid=\"blur-card-title\"]")
        .expect("query title")
        .expect("blur-card-title must exist");
    assert_eq!(title.text_content().as_deref(), Some("Chrome Material"));

    // Clean teardown removes the entire mounted DOM subtree.
    drop(handle);
    assert_eq!(mount.el.child_element_count(), 0);
}
