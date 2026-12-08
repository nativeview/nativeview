//! Live headless-Chrome `wasm-bindgen-test` DOM and input-event verification for
//! `packages/modules/text-input/example`.

#![cfg(all(target_arch = "wasm32", feature = "web"))]

use nativeview_text_input_showcase::state::FieldPreset;
use nativeview_text_input_showcase::web::start_text_input_showcase;
use wasm_bindgen::JsCast;
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

wasm_bindgen_test_configure!(run_in_browser);

fn click_test_id(container: &web_sys::Element, test_id: &str) {
    let selector = format!("[data-testid='{test_id}']");
    let el: web_sys::HtmlElement = container
        .query_selector(&selector)
        .expect("querySelector")
        .expect("missing button test_id")
        .dyn_into()
        .expect("HtmlElement");
    el.click();
}

fn text_of(container: &web_sys::Element, test_id: &str) -> String {
    let selector = format!("[data-testid='{test_id}']");
    container
        .query_selector(&selector)
        .expect("querySelector")
        .expect("missing text test_id")
        .text_content()
        .unwrap_or_default()
}

#[wasm_bindgen_test]
fn web_text_input_showcase_switches_tags_hints_masking_spans_and_events_live() {
    let window = web_sys::window().expect("browser window");
    let document = window.document().expect("browser document");
    let body = document.body().expect("document body");

    let mount_id = "nv-text-input-showcase-browser-test";
    if let Some(old) = document.get_element_by_id(mount_id) {
        old.remove();
    }
    let container = document.create_element("div").expect("create div");
    container.set_id(mount_id);
    body.append_child(&container).expect("append mount div");

    let handle = start_text_input_showcase(mount_id).expect("start_text_input_showcase");

    // 1. Initial PlainText mounts `<input>` (default HTML type "text") with `autocomplete="name"`.
    let input_el = container
        .query_selector("[data-testid='showcase-input']")
        .expect("query input")
        .expect("mounted showcase-input");
    assert!(input_el.tag_name().eq_ignore_ascii_case("input"));
    assert_eq!(input_el.get_attribute("autocomplete").as_deref(), Some("name"));
    let html_input: web_sys::HtmlInputElement = input_el.clone().dyn_into().expect("HtmlInputElement");
    assert_eq!(html_input.type_(), "text");
    assert_eq!(html_input.value(), FieldPreset::PlainText.spec().initial_value);

    // 2. Dispatch a real bubbling browser `input` event -> updates telemetry `Changes: 1`.
    html_input.set_value("Grace Hopper");
    let init = web_sys::EventInit::new();
    init.set_bubbles(true);
    let ev = web_sys::Event::new_with_event_init_dict("input", &init).expect("input event");
    let _ = html_input.dispatch_event(&ev);
    handle.flush();
    assert!(
        text_of(&container, "telemetry-counts").contains("Changes: 1"),
        "expected Changes: 1, got {}",
        text_of(&container, "telemetry-counts")
    );
    assert!(text_of(&container, "telemetry-value").contains("Grace Hopper"));

    // 3. Email preset sets `type="email"`, `inputmode="email"`, `autocomplete="email"`.
    click_test_id(&container, FieldPreset::Email.test_id());
    handle.flush();
    let email_el = container
        .query_selector("[data-testid='showcase-input']")
        .expect("query email")
        .expect("email input");
    assert!(email_el.tag_name().eq_ignore_ascii_case("input"));
    assert_eq!(email_el.get_attribute("type").as_deref(), Some("email"));
    assert_eq!(email_el.get_attribute("inputmode").as_deref(), Some("email"));
    assert_eq!(email_el.get_attribute("autocomplete").as_deref(), Some("email"));

    // 4. Password preset (`secure: true`, `multiline: true`) MUST stay `<input type="password">` (never `<textarea>`).
    click_test_id(&container, FieldPreset::Password.test_id());
    handle.flush();
    let pass_el = container
        .query_selector("[data-testid='showcase-input']")
        .expect("query password")
        .expect("password input");
    assert!(pass_el.tag_name().eq_ignore_ascii_case("input"));
    assert_eq!(pass_el.get_attribute("type").as_deref(), Some("password"));
    assert_eq!(
        pass_el.get_attribute("autocomplete").as_deref(),
        Some("current-password")
    );
    assert!(text_of(&container, "telemetry-value").contains("••••"));

    // 5. Multiline preset switches the live DOM element to `<textarea>`.
    click_test_id(&container, FieldPreset::Multiline.test_id());
    handle.flush();
    let area_el = container
        .query_selector("[data-testid='showcase-input']")
        .expect("query textarea")
        .expect("textarea element");
    assert!(
        area_el.tag_name().eq_ignore_ascii_case("textarea"),
        "expected <textarea>, got {}",
        area_el.tag_name()
    );
    let html_area: web_sys::HtmlTextAreaElement = area_el.dyn_into().expect("HtmlTextAreaElement");
    assert!(html_area.value().contains("Zero-VDOM NodeStore"));

    // 6. StyledSpans preset returns to `<input>` and renders styled span backdrop markup.
    click_test_id(&container, FieldPreset::StyledSpans.test_id());
    handle.flush();
    let html = handle.render_html();
    assert!(
        html.contains("nv.text_input") && html.contains("@urgent"),
        "expected StyledSpans content in rendered HTML"
    );

    drop(handle);
    container.remove();
}
