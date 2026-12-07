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

use nativeview_abi::BinWriter;
use nativeview_example_native_component::web_mount::{
    mount_native_component_showcase, WebNativeComponentShowcaseHandle,
};
use nativeview_example_native_component::{RATING_CARD_ELEMENT_TAG, UNREGISTERED_COMPONENT_NAME};
use nativeview_native_component::placeholder_label;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

wasm_bindgen_test_configure!(run_in_browser);

#[wasm_bindgen(inline_js = r##"
export function set_nv_props_bytes(el, bytes) {
  el.nvProps = bytes;
}

export function define_pre_upgrade_nv_props(el, bytes) {
  Object.defineProperty(el, "nvProps", {
    value: bytes,
    configurable: true,
    writable: true,
    enumerable: true,
  });
}

export function object_prototype_has_polluted() {
  return Object.prototype.hasOwnProperty.call(Object.prototype, "polluted")
    || ({}).polluted !== undefined;
}

export function shadow_active_element_is(shadow, target) {
  return shadow.activeElement === target;
}

export function shadow_star_count(shadow) {
  return shadow.querySelectorAll("button[data-star]").length;
}
"##)]
extern "C" {
    fn set_nv_props_bytes(el: &web_sys::Element, bytes: &[u8]);
    fn define_pre_upgrade_nv_props(el: &web_sys::Element, bytes: &[u8]);
    fn object_prototype_has_polluted() -> bool;
    fn shadow_active_element_is(shadow: &web_sys::ShadowRoot, target: &web_sys::Element) -> bool;
    fn shadow_star_count(shadow: &web_sys::ShadowRoot) -> u32;
}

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

    // 3. Clicking inside the Custom Element dispatches `nv-native-component` CustomEvent -> Rust
    //    AND preserves keyboard focus on the clicked star button (in-place Shadow DOM patching).
    let shadow = card_el.shadow_root().expect("shadowRoot on nv-rating-card");
    let star5: web_sys::HtmlElement = shadow
        .query_selector("button[data-star=\"5\"]")
        .expect("query star 5")
        .expect("star 5 button")
        .dyn_into()
        .expect("HtmlElement");
    star5.focus().expect("focus star 5");
    assert!(
        shadow_active_element_is(&shadow, star5.as_ref()),
        "star 5 must be activeElement before click"
    );
    star5.click();
    handle.flush();
    assert!(
        shadow_active_element_is(&shadow, star5.as_ref()),
        "in-place Shadow DOM patching must preserve focus on star 5 across nvProps updates"
    );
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

    // 5. Layout bounds: <nv-rating-card>, its Shadow DOM card/controls, its slotted child, and
    //    Section 3 (LegacyUnregisteredBanner) must NOT overlap or squeeze into a sliver.
    let slotted_child = query_el(&document, "rating-card-slotted-child");
    let shadow_card = shadow
        .query_selector(".nv-rc-card")
        .expect("query shadow card")
        .expect(".nv-rc-card");
    let shadow_row = shadow
        .query_selector(".nv-rc-row")
        .expect("query shadow row")
        .expect(".nv-rc-row");

    let card_rect = card_el.get_bounding_client_rect();
    let shadow_card_rect = shadow_card.get_bounding_client_rect();
    let row_rect = shadow_row.get_bounding_client_rect();
    let child_rect = slotted_child.get_bounding_client_rect();
    let placeholder_rect = placeholder_el.get_bounding_client_rect();

    assert!(
        card_rect.height() >= 130.0 && shadow_card_rect.height() >= 130.0,
        "expected full-height RatingCard without padding squeeze, got host={} shadow={}",
        card_rect.height(),
        shadow_card_rect.height()
    );
    assert!(
        row_rect.bottom() <= child_rect.top() + 0.5,
        "slotted child ({}) overlapped controls row bottom ({})",
        child_rect.top(),
        row_rect.bottom()
    );
    assert!(
        child_rect.top() >= card_rect.top() - 0.5 && child_rect.bottom() <= card_rect.bottom() + 0.5,
        "slotted child [{}, {}] fell outside RatingCard [{}, {}]",
        child_rect.top(),
        child_rect.bottom(),
        card_rect.top(),
        card_rect.bottom()
    );
    assert!(
        card_rect.bottom() <= placeholder_rect.top() + 0.5
            && shadow_card_rect.bottom() <= placeholder_rect.top() + 0.5,
        "RatingCard bottom (host={}, shadow={}) overlapped Section 3 placeholder top ({})",
        card_rect.bottom(),
        shadow_card_rect.bottom(),
        placeholder_rect.top()
    );

    // 6. Dropping handle cleanly unmounts DOM.
    drop(handle);
    assert_eq!(guard.mount.child_element_count(), 0);
}

fn encode_bin_map(f: impl FnOnce(&mut nativeview_abi::BinMapWriter<'_>)) -> Vec<u8> {
    let mut w = BinWriter::new();
    w.map(f);
    w.finish().expect("encode NvBinValue map")
}

#[wasm_bindgen_test]
fn browser_rating_card_guards_malformed_buffers_proto_pollution_clamps_and_pre_upgrade() {
    let window = web_sys::window().expect("window");
    let document = window.document().expect("document");
    let guard = BrowserMountGuard::new(&document, "nc-wasm-hardening-root");

    // Ensure the Custom Element is registered by mounting/unmounting once or directly via showcase.
    let handle = mount_native_component_showcase("nc-wasm-hardening-root")
        .expect("mount_native_component_showcase");
    handle.flush();
    let card_el = query_el(&document, "rating-card-node");
    let shadow = card_el.shadow_root().expect("shadowRoot");

    // 1. Truncated / malformed NvBinValue buffers across every value tag must never throw.
    let valid_full = encode_bin_map(|m| {
        m.key("title").str("Baseline");
        m.key("rating").i64(2);
        m.key("maxRating").i64(5);
        m.key("interactive").bool(true);
        m.key("highlightOpacity").f64(0.8);
    });
    set_nv_props_bytes(&card_el, &valid_full);
    assert_eq!(card_el.get_attribute("data-title").as_deref(), Some("Baseline"));
    assert_eq!(card_el.get_attribute("data-rating").as_deref(), Some("2"));

    // Feed every prefix truncation of valid_full plus explicit malformed tag payloads.
    for cut in 0..valid_full.len() {
        set_nv_props_bytes(&card_el, &valid_full[..cut]);
    }
    let malformed_cases: [&[u8]; 7] = [
        // Truncated bool (tag 1 with 0 bytes left)
        &[7, 10, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, b'a', 1],
        // Truncated i64 (tag 2 with 3 bytes left)
        &[7, 13, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, b'r', 2, 1, 2, 3],
        // Truncated f64 (tag 3 with 4 bytes left)
        &[7, 14, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, b'o', 3, 1, 2, 3, 4],
        // String tag 4 claiming len=999
        &[7, 14, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, b's', 4, 231, 3, 0, 0],
        // Bytes tag 5 claiming len=999
        &[7, 14, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, b'b', 5, 231, 3, 0, 0],
        // Nested map tag 7 claiming plen=999
        &[7, 14, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, b'm', 7, 231, 3, 0, 0],
        // Unknown tag 99
        &[7, 10, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, b'u', 99],
    ];
    for bad in malformed_cases {
        set_nv_props_bytes(&card_el, bad);
    }

    // 2. Prototype pollution via "__proto__" key must never touch Object.prototype.
    let proto_payload = encode_bin_map(|m| {
        m.key("__proto__").str("polluted-attempt");
        m.key("title").str("Safe Title");
    });
    set_nv_props_bytes(&card_el, &proto_payload);
    assert!(
        !object_prototype_has_polluted(),
        "__proto__ key must not pollute Object.prototype"
    );
    assert_eq!(card_el.get_attribute("data-title").as_deref(), Some("Safe Title"));

    // 3. Huge maxRating & rating clamp to [1, 20] / [0, 20]; NaN/Infinity highlightOpacity ignored.
    let extreme_payload = encode_bin_map(|m| {
        m.key("maxRating").i64(1_000_000);
        m.key("rating").i64(999);
        m.key("highlightOpacity").f64(f64::NAN);
    });
    set_nv_props_bytes(&card_el, &extreme_payload);
    assert_eq!(card_el.get_attribute("data-max-rating").as_deref(), Some("20"));
    assert_eq!(card_el.get_attribute("data-rating").as_deref(), Some("20"));
    assert_eq!(shadow_star_count(&shadow), 20);
    assert_eq!(
        card_el.get_attribute("data-opacity").as_deref(),
        Some("0.80"),
        "NaN highlightOpacity must keep previous finite opacity"
    );

    let low_payload = encode_bin_map(|m| {
        m.key("maxRating").i64(-5);
        m.key("rating").i64(-10);
        m.key("highlightOpacity").f64(f64::INFINITY);
    });
    set_nv_props_bytes(&card_el, &low_payload);
    assert_eq!(card_el.get_attribute("data-max-rating").as_deref(), Some("1"));
    assert_eq!(card_el.get_attribute("data-rating").as_deref(), Some("0"));
    assert_eq!(shadow_star_count(&shadow), 1);
    assert_eq!(card_el.get_attribute("data-opacity").as_deref(), Some("0.80"));

    // 4. Pre-upgrade own `nvProps` property is promoted on `connectedCallback()`.
    let pre_el = document
        .create_element(RATING_CARD_ELEMENT_TAG)
        .expect("create detached nv-rating-card");
    let pre_bytes = encode_bin_map(|m| {
        m.key("title").str("Pre-Upgraded");
        m.key("rating").i64(4);
        m.key("maxRating").i64(6);
    });
    define_pre_upgrade_nv_props(&pre_el, &pre_bytes);
    guard.mount.append_child(&pre_el).expect("append pre_el");
    assert_eq!(pre_el.get_attribute("data-title").as_deref(), Some("Pre-Upgraded"));
    assert_eq!(pre_el.get_attribute("data-rating").as_deref(), Some("4"));
    assert_eq!(pre_el.get_attribute("data-max-rating").as_deref(), Some("6"));
    pre_el.remove();

    drop(handle);
    assert_eq!(guard.mount.child_element_count(), 0);
}
