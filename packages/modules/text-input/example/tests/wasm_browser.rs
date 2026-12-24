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

    // 5. The field may show spans, so its multiline form is an element edited in place.
    click_test_id(&container, FieldPreset::Multiline.test_id());
    handle.flush();
    let field = || {
        container
            .query_selector("[data-testid='showcase-input']")
            .expect("query field")
            .expect("showcase-input")
    };
    let area = field();
    assert_eq!(area.get_attribute("data-nv-rich").as_deref(), Some("text"));
    assert_eq!(area.get_attribute("contenteditable").as_deref(), Some("true"));
    assert!(area.text_content().unwrap_or_default().contains("Zero-VDOM NodeStore"));

    // 6. Formatted text stays in the same element, with its real letters.
    click_test_id(&container, FieldPreset::StyledSpans.test_id());
    handle.flush();
    let styled = field();
    assert_eq!(styled, area, "spans do not replace the element");
    assert_eq!(styled.get_attribute("data-nv-rich").as_deref(), Some("line"));
    let computed = |el: &web_sys::Element, prop: &str| {
        window
            .get_computed_style(el)
            .expect("getComputedStyle")
            .expect("computed style")
            .get_property_value(prop)
            .expect("computed property")
    };
    assert_eq!(computed(&styled, "color"), "rgb(248, 250, 252)", "the text itself shows");
    assert_eq!(computed(&styled, "display"), "block");
    let html = styled.inner_html();
    for style in ["font-weight:700", "line-through", "color:rgb("] {
        assert!(html.contains(style), "{style}: {html}");
    }
    let text = styled.text_content().unwrap_or_default();
    assert!(text.contains("nv.text_input") && text.contains("@urgent"), "{text:?}");

    // 7. A password is the browser's own control, without any span.
    click_test_id(&container, "toggle-secure");
    handle.flush();
    let secure = field();
    assert_eq!(secure.tag_name(), "INPUT");
    assert_eq!(secure.get_attribute("type").as_deref(), Some("password"));
    assert_eq!(secure.get_attribute("data-nv-rich"), None);
    assert_eq!(secure.get_attribute("contenteditable"), None);

    drop(handle);
    container.remove();
}
