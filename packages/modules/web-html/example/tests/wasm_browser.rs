//! Live headless-Chrome tests verifying `nativeview-web-html-web` semantic tags, reactive
//! `<dialog>`/`<details>` `open`, `data-*` attributes, `RawHtml` updates, `StreamBoundary`
//! markers, and native `<form>` `HtmlFormEvent::Submit` delegation.

#![cfg(all(target_arch = "wasm32", feature = "web"))]

use nativeview_web_html_showcase::web::start_web_html_showcase;
use wasm_bindgen::JsCast;
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};
use web_sys::{HtmlDetailsElement, HtmlDialogElement, HtmlElement, HtmlFormElement};

wasm_bindgen_test_configure!(run_in_browser);

#[wasm_bindgen_test]
fn web_html_live_dom_semantics_form_submit_raw_html_and_streaming() {
    let window = web_sys::window().expect("window");
    let doc = window.document().expect("document");
    let body = doc.body().expect("body");
    let mount = doc.create_element("div").expect("create mount div");
    mount.set_id("web-html-browser-test");
    body.append_child(&mount).expect("append mount div");

    let handle = start_web_html_showcase("web-html-browser-test").expect("mount web-html showcase");
    handle.flush();

    let by_tid = |tid: &str| {
        doc.query_selector(&format!("[data-testid='{tid}']"))
            .expect("querySelector")
            .unwrap_or_else(|| panic!("missing [data-testid='{tid}']"))
    };

    // 1. Semantic HTML5 tags and table/stream attributes realized directly in live DOM.
    assert_eq!(by_tid("semantic-nav").tag_name(), "NAV");
    assert_eq!(by_tid("semantic-summary").tag_name(), "SUMMARY");
    assert_eq!(by_tid("th-capability").tag_name(), "TH");
    assert_eq!(by_tid("th-capability").get_attribute("scope").as_deref(), Some("col"));
    assert_eq!(by_tid("td-summary-span").get_attribute("colspan").as_deref(), Some("2"));
    assert_eq!(by_tid("stream-boundary").get_attribute("data-nv-suspense").as_deref(), Some("details"));
    assert_eq!(by_tid("stream-slot-feed").get_attribute("data-nv-stream-slot").as_deref(), Some("feed"));

    let table = by_tid("semantic-table");
    assert_eq!(table.tag_name(), "TABLE");
    assert_eq!(table.get_attribute("data-tier").as_deref(), Some("starter"));
    assert_eq!(table.get_attribute("data-module").as_deref(), Some("web-html"));

    // 2. Reactive <dialog> open toggle + <details> open toggle.
    let dialog: HtmlDialogElement = by_tid("semantic-dialog").dyn_into().expect("HtmlDialogElement");
    let details: HtmlDetailsElement = by_tid("semantic-details").dyn_into().expect("HtmlDetailsElement");
    assert!(!dialog.open());
    assert!(details.open());

    by_tid("btn-toggle-dialog").dyn_into::<HtmlElement>().unwrap().click();
    by_tid("btn-toggle-details").dyn_into::<HtmlElement>().unwrap().click();
    handle.flush();
    assert!(dialog.open(), "clicking Toggle Dialog must open native <dialog>");
    assert!(!details.open(), "clicking Toggle Details must close native <details>");

    // 3. Reactive data-* attribute update via HtmlDataAttrs.
    by_tid("btn-cycle-tier").dyn_into::<HtmlElement>().unwrap().click();
    handle.flush();
    assert_eq!(table.get_attribute("data-tier").as_deref(), Some("pro"));

    // 4. Trusted RawHtml <article> switches innerHTML cleanly.
    let article = by_tid("raw-html-article");
    assert_eq!(article.tag_name(), "ARTICLE");
    assert!(article.inner_html().contains("Trusted Fragment A:"));
    by_tid("btn-switch-html").dyn_into::<HtmlElement>().unwrap().click();
    handle.flush();
    assert!(article.inner_html().contains("Trusted Fragment B:"));

    // 5. Native <form> submit delegation fires HtmlFormEvent::Submit without navigating.
    let form: HtmlFormElement = by_tid("semantic-form").dyn_into().expect("HtmlFormElement");
    assert_eq!(form.get_attribute("method").as_deref(), Some("post"));
    assert_eq!(form.get_attribute("action").as_deref(), Some("/api/subscribe"));
    let submit_btn: HtmlElement = by_tid("btn-form-submit").dyn_into().expect("HtmlElement");
    assert_eq!(submit_btn.tag_name(), "BUTTON");
    assert_eq!(submit_btn.get_attribute("type").as_deref(), Some("submit"));

    form.request_submit_with_submitter(Some(&submit_btn)).expect("requestSubmit");
    handle.flush();

    let telemetry = by_tid("telemetry-counts").text_content().unwrap_or_default();
    assert!(
        telemetry.contains("Dialog: OPEN")
            && telemetry.contains("Details: CLOSED")
            && telemetry.contains("Tier: pro")
            && telemetry.contains("Fragment: B")
            && telemetry.contains("Submits: 1"),
        "unexpected telemetry after live interactions: {telemetry}"
    );

    drop(handle);
    let _ = body.remove_child(&mount);
}
