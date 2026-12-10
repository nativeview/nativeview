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

    // 6. StyledSpans preset returns to `<input>` and mounts live styled-span backdrop DOM.
    click_test_id(&container, FieldPreset::StyledSpans.test_id());
    handle.flush();
    let spans_el = container
        .query_selector("[data-testid='showcase-input']")
        .expect("query styled-spans input")
        .expect("styled-spans showcase-input");
    assert_eq!(
        spans_el.tag_name(),
        "INPUT",
        "expected StyledSpans to switch back from <textarea> to <input>"
    );
    assert_eq!(spans_el.get_attribute("data-nv-spans").as_deref(), Some("1"));
    assert_eq!(
        spans_el.get_attribute("data-nv-spans-live").as_deref(),
        Some("1")
    );
    let backdrop = container
        .query_selector("[data-nv-spans-backdrop='1']")
        .expect("query spans backdrop")
        .expect("live [data-nv-spans-backdrop='1'] element");
    // The module's multi-rule `push_at_rule` stylesheet reaches the adopted cascade: the
    // backdrop overlays the field and the live input's own ink is transparent.
    let computed = |el: &web_sys::Element, prop: &str| {
        window
            .get_computed_style(el)
            .expect("getComputedStyle")
            .expect("computed style")
            .get_property_value(prop)
            .expect("computed property")
    };
    assert_eq!(computed(&backdrop, "position"), "absolute", "backdrop overlays the input");
    assert_eq!(computed(&backdrop, "pointer-events"), "none");
    assert_eq!(computed(&spans_el, "color"), "rgba(0, 0, 0, 0)", "live input ink is transparent");
    let span_nodes = backdrop
        .query_selector_all("span")
        .expect("query backdrop spans");
    assert!(
        span_nodes.length() >= 4,
        "expected >= 4 styled <span> elements in backdrop, got {}",
        span_nodes.length()
    );
    let mut has_bold = false;
    let mut has_line_through = false;
    let mut has_color = false;
    for i in 0..span_nodes.length() {
        let span_el: web_sys::Element = span_nodes
            .item(i)
            .expect("span item")
            .dyn_into()
            .expect("span Element");
        let style = span_el.get_attribute("style").unwrap_or_default();
        if style.contains("font-weight:700") {
            has_bold = true;
        }
        if style.contains("line-through") {
            has_line_through = true;
        }
        if style.contains("color:rgb(") {
            has_color = true;
        }
    }
    assert!(has_bold, "expected a bold (font-weight:700) styled <span> in backdrop");
    assert!(
        has_line_through,
        "expected a strikethrough (line-through) styled <span> in backdrop"
    );
    assert!(
        has_color,
        "expected colored (color:rgb(...)) styled <span> elements in backdrop"
    );
    let backdrop_text = backdrop.text_content().unwrap_or_default();
    assert!(
        backdrop_text.contains("nv.text_input") && backdrop_text.contains("@urgent"),
        "expected StyledSpans content in live backdrop, got {backdrop_text:?}"
    );

    // 7. Toggling Password/Secure while Spans stays enabled suppresses spans and removes backdrop.
    click_test_id(&container, "toggle-secure");
    handle.flush();
    let secure_spans_el = container
        .query_selector("[data-testid='showcase-input']")
        .expect("query secure input with spans enabled")
        .expect("secure showcase-input");
    assert_eq!(secure_spans_el.tag_name(), "INPUT");
    assert_eq!(
        secure_spans_el.get_attribute("type").as_deref(),
        Some("password")
    );
    assert_eq!(
        secure_spans_el.get_attribute("data-nv-spans"),
        None,
        "password mode must clear data-nv-spans even when spans are enabled"
    );
    assert_eq!(
        secure_spans_el.get_attribute("data-nv-spans-live"),
        None,
        "password mode must remove data-nv-spans-live"
    );
    assert!(
        container
            .query_selector("[data-nv-spans-backdrop='1']")
            .expect("query backdrop after password toggle")
            .is_none(),
        "password mode must remove [data-nv-spans-backdrop='1']"
    );

    drop(handle);
    container.remove();
}
