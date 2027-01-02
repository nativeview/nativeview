//! Browser tests for `RichField::paint` run-matching complexity and DOM reuse.

use nativeview_text_input::TextInputSpan;
use wasm_bindgen::JsCast;
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};
use web_sys::{Document, Element, HtmlElement};

use super::RichField;

wasm_bindgen_test_configure!(run_in_browser);

fn document() -> Document {
    web_sys::window()
        .expect("window")
        .document()
        .expect("document")
}

fn alternating_runs(bold_count: usize) -> (String, Vec<TextInputSpan>) {
    let mut text = String::with_capacity(bold_count * 4 + 1);
    let mut spans = Vec::with_capacity(bold_count);
    text.push('a');
    for _ in 0..bold_count {
        let start = text.len() as u32;
        text.push('b');
        let end = text.len() as u32;
        spans.push(TextInputSpan::new(start, end).with_font_weight(700));
        text.push('a');
    }
    (text, spans)
}

#[wasm_bindgen_test]
fn repainting_runs_matches_in_one_linear_pass() {
    let doc = document();
    let el = doc.create_element("div").expect("div");
    doc.body().expect("body").append_child(&el).expect("append");

    let mut field = RichField::new(el.clone());
    // 256 bold runs separated by 257 plain runs = 513 runs total.
    let (text, spans) = alternating_runs(256);
    let expected_runs = 513usize;

    field.show(&text, spans.clone());
    assert_eq!(el.children().length() as usize, expected_runs);
    assert!(field.is_intact());

    // 1. Unchanged repaint must compare each existing span once (N, not N*(N+1)/2).
    let first_before = el.children().item(0).expect("first");
    let last_before = el.children().item((expected_runs - 1) as u32).expect("last");
    field.show(&text, spans.clone());
    assert!(field.is_intact());
    assert_eq!(el.children().item(0).as_ref(), Some(&first_before));
    assert_eq!(
        el.children().item((expected_runs - 1) as u32).as_ref(),
        Some(&last_before)
    );
    assert_eq!(
        field.last_paint_comparisons, expected_runs,
        "unchanged repaint must compare in order in one pass (expected {expected_runs}, got {})",
        field.last_paint_comparisons
    );

    // 2. Front deletion skips the removed old run once and keeps linear cost.
    let removed = el.children().item(0).expect("first");
    el.remove_child(&removed).expect("remove first");
    field.paint();
    assert!(field.is_intact());
    assert!(
        field.last_paint_comparisons <= expected_runs * 2,
        "front deletion repaint must stay linear (got {})",
        field.last_paint_comparisons
    );

    // 3. Front foreign span insertion keeps existing cursor aligned without rescanning.
    let foreign = doc.create_element("span").expect("span");
    foreign.set_text_content(Some("x"));
    let _ = foreign
        .unchecked_ref::<HtmlElement>()
        .style()
        .set_property("letter-spacing", "9px");
    el.insert_before(&foreign, el.first_child().as_ref())
        .expect("insert foreign");
    field.paint();
    assert!(field.is_intact());
    assert!(
        !foreign
            .get_attribute("style")
            .unwrap_or_default()
            .contains("letter-spacing"),
        "foreign span style must be stripped"
    );
    assert!(
        field.last_paint_comparisons <= expected_runs * 2,
        "front insertion repaint must stay linear (got {})",
        field.last_paint_comparisons
    );

    // 4. Displaced/reordered existing span stays linear and restores exact run styles.
    let last_el: Element = el
        .children()
        .item((expected_runs - 1) as u32)
        .expect("last");
    let _ = last_el
        .unchecked_ref::<HtmlElement>()
        .style()
        .set_property("font-weight", "700");
    el.insert_before(&last_el, el.first_child().as_ref())
        .expect("move last to front");
    field.paint();
    assert!(field.is_intact());
    assert!(
        !el.children().item(0).expect("first").has_attribute("style"),
        "reordered run 0 must be restored to plain style"
    );
    assert!(
        field.last_paint_comparisons <= expected_runs * 2,
        "displaced span repaint must stay linear (got {})",
        field.last_paint_comparisons
    );

    el.remove();
}
