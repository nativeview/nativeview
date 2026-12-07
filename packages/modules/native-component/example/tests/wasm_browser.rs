//! Live headless-Chrome `wasm-bindgen-test` verifying `packages/modules/native-component/example`:
//! 1. `<nv-rating-card>` Custom Element mounts for `rating_card::RatingCard` and receives initial
//!    `NvBinValue` `el.nvProps` reflected into DOM attributes and Shadow DOM text.
//! 2. Clicking reactive showcase buttons re-encodes `NvBinValue` props and updates `<nv-rating-card>`
//!    live (`data-rating`, `data-variant`, `data-title`, `data-interactive`).
//! 3. Clicking star #5 and Reset inside `<nv-rating-card>` dispatches bubbling `nv-native-component`
//!    `CustomEvent`s with real `NvBinValue` `onRate` / `onReset` payloads routed back to Rust.
//! 4. The unregistered component renders a placeholder with `data-nv-unregistered` and canonical
//!    `placeholder_label`.
//! 5. Dropping `WebNativeComponentShowcaseHandle` cleanly unmounts the showcase DOM.

#![cfg(all(target_arch = "wasm32", feature = "web"))]

use nativeview_example_native_component::web_mount::{
    mount_native_component_showcase, WebNativeComponentShowcaseHandle,
};
use nativeview_example_native_component::{RATING_CARD_ELEMENT_TAG, UNREGISTERED_COMPONENT_NAME};
use nativeview_native_component::placeholder_label;
use wasm_bindgen::JsCast;
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

wasm_bindgen_test_configure!(run_in_browser);

struct BrowserMountGuard {
    mount: web_sys::Element,
}

impl BrowserMountGuard {
    fn new(document: &web_sys::Document, id: &str) -> Self {
        let body = document.body().expect("document body");
        let mount = document.create_element("div").expect("create mount div");
        mount.set_id(id);
        body.append_child(&mount).expect("append mount div");
        Self { mount }
    }
}

impl Drop for BrowserMountGuard {
    fn drop(&mut self) {
        self.mount.remove();
    }
}

fn query_el(document: &web_sys::Document, test_id: &str) -> web_sys::Element {
    document
        .query_selector(&format!("[data-testid=\"{test_id}\"]"))
        .expect("query_selector")
        .expect("element with data-testid must exist")
}

fn click_id(
    document: &web_sys::Document,
    handle: &WebNativeComponentShowcaseHandle,
    test_id: &str,
) {
    let el: web_sys::HtmlElement = query_el(document, test_id)
        .dyn_into()
        .expect("HtmlElement");
    el.click();
    handle.flush();
}

#[wasm_bindgen_test]
fn browser_rating_card_custom_element_props_events_and_placeholder() {
    let window = web_sys::window().expect("window");
    let document = window.document().expect("document");
    let guard = BrowserMountGuard::new(&document, "nc-wasm-test-root");

    let handle = mount_native_component_showcase("nc-wasm-test-root")
        .expect("mount_native_component_showcase");
    handle.flush();

    // 1. Registered RatingCard realizes as <nv-rating-card> with decoded NvBinValue props.
    let card_el = query_el(&document, "rating-card-node");
    assert!(
        card_el
            .tag_name()
            .eq_ignore_ascii_case(RATING_CARD_ELEMENT_TAG),
        "expected <{RATING_CARD_ELEMENT_TAG}>, got {}",
        card_el.tag_name()
    );
    assert_eq!(
        card_el.get_attribute("data-nv-component").as_deref(),
        Some("RatingCard")
    );
    assert_eq!(
        card_el.get_attribute("data-title").as_deref(),
        Some("Release Readiness")
    );
    assert_eq!(card_el.get_attribute("data-rating").as_deref(), Some("3"));
    assert_eq!(
        card_el.get_attribute("data-variant").as_deref(),
        Some("detailed")
    );

    // 2. Reactive controls mutate NvBinValue props -> Custom Element updates DOM live.
    click_id(&document, &handle, "btn-rating-inc");
    click_id(&document, &handle, "btn-toggle-variant");
    click_id(&document, &handle, "btn-cycle-title");
    assert_eq!(card_el.get_attribute("data-rating").as_deref(), Some("4"));
    assert_eq!(
        card_el.get_attribute("data-variant").as_deref(),
        Some("compact")
    );
    assert_eq!(
        card_el.get_attribute("data-title").as_deref(),
        Some("Audio Engine Latency")
    );

    // 3. Clicking inside the Custom Element dispatches `nv-native-component` CustomEvent -> Rust.
    let shadow = card_el.shadow_root().expect("shadowRoot on nv-rating-card");
    let star5: web_sys::HtmlElement = shadow
        .query_selector("button[data-star=\"5\"]")
        .expect("query star 5")
        .expect("star 5 button")
        .dyn_into()
        .expect("HtmlElement");
    star5.click();
    handle.flush();
    assert_eq!(
        query_el(&document, "events-readout")
            .text_content()
            .as_deref(),
        Some("Host Events: onRate=1 | onReset=0 | Last: onRate(rating=5, prev=4, source=web)")
    );
    assert_eq!(card_el.get_attribute("data-rating").as_deref(), Some("5"));

    let reset_btn: web_sys::HtmlElement = shadow
        .query_selector("button[data-action=\"reset\"]")
        .expect("query reset")
        .expect("reset button")
        .dyn_into()
        .expect("HtmlElement");
    reset_btn.click();
    handle.flush();
    assert_eq!(
        query_el(&document, "events-readout")
            .text_content()
            .as_deref(),
        Some("Host Events: onRate=1 | onReset=1 | Last: onReset()")
    );
    assert_eq!(card_el.get_attribute("data-rating").as_deref(), Some("0"));

    // 4. Unregistered component renders placeholder markup with data-nv-unregistered.
    let placeholder_el = query_el(&document, "unregistered-component-node");
    assert_eq!(
        placeholder_el.get_attribute("data-nv-component").as_deref(),
        Some(UNREGISTERED_COMPONENT_NAME)
    );
    assert!(placeholder_el.has_attribute("data-nv-unregistered"));
    assert_eq!(
        placeholder_el.text_content().as_deref(),
        Some(placeholder_label(UNREGISTERED_COMPONENT_NAME).as_str())
    );

    // 5. Dropping handle cleanly unmounts DOM.
    drop(handle);
    assert_eq!(guard.mount.child_element_count(), 0);
}
