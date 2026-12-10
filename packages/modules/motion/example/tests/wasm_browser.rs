//! Live headless-Chrome `wasm-bindgen-test` verifying `WebBackend` + `MotionWebSystem` mount,
//! CSS `transition` + `linear(...)` spring rule emission, interactive pose/preset updates, and teardown.

#![cfg(all(target_arch = "wasm32", feature = "web"))]

use wasm_bindgen::JsCast;
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

wasm_bindgen_test_configure!(run_in_browser);

#[path = "wasm_browser/cards.rs"]
mod cards;

#[wasm_bindgen_test]
fn motion_web_showcase_mounts_emits_css_transitions_and_tears_down() {
    let window = web_sys::window().expect("window");
    let document = window.document().expect("document");
    let body = document.body().expect("body");

    let mount = document.create_element("div").expect("create mount div");
    mount.set_id("motion-test-root");
    body.append_child(&mount).expect("append mount div");

    let handle = nativeview_motion_showcase::web_mount::mount_motion_showcase("motion-test-root")
        .expect("mount_motion_showcase");

    let stage_box = document
        .query_selector("[data-testid=\"motion-stage-box\"]")
        .expect("query stage box")
        .expect("stage box must exist in DOM");
    let initial_cs = window
        .get_computed_style(&stage_box)
        .expect("computed style")
        .expect("computed style present");
    let initial_transition = initial_cs
        .get_property_value("transition-duration")
        .expect("transition-duration");
    assert!(
        !initial_transition.is_empty() && initial_transition != "0s",
        "expected non-zero CSS transition-duration from MotionWebSystem, got `{initial_transition}`"
    );

    // Switch preset to Stepped and trigger Elevated pose via real DOM clicks.
    let stepped_btn = document
        .query_selector("[data-testid=\"preset-stepped\"]")
        .expect("query stepped")
        .expect("stepped button")
        .dyn_into::<web_sys::HtmlElement>()
        .expect("HtmlElement");
    stepped_btn.click();
    handle.flush();

    let elevated_btn = document
        .query_selector("[data-testid=\"pose-elevated\"]")
        .expect("query elevated")
        .expect("elevated button")
        .dyn_into::<web_sys::HtmlElement>()
        .expect("HtmlElement");
    elevated_btn.click();
    handle.flush();

    let updated_box = document
        .query_selector("[data-testid=\"motion-stage-box\"]")
        .expect("query updated stage box")
        .expect("updated stage box");
    let updated_cs = window
        .get_computed_style(&updated_box)
        .expect("updated computed style")
        .expect("updated style present");
    let timing = updated_cs
        .get_property_value("transition-timing-function")
        .expect("transition-timing-function");
    assert!(
        timing.contains("steps(5"),
        "expected Stepped preset CSS timing function steps(5, ...), got `{timing}`"
    );
    assert_eq!(updated_box.text_content().as_deref(), Some("Elevated"));

    // Clean teardown removes mounted DOM subtree.
    drop(handle);
    assert_eq!(mount.child_element_count(), 0);
    mount.remove();
}

/// All CSS rules of every stylesheet in `document`, flattening `@layer` blocks, as `cssText`.
fn all_css_rules(document: &web_sys::Document) -> Vec<String> {
    fn walk(list: &web_sys::CssRuleList, out: &mut Vec<String>) {
        for i in 0..list.length() {
            let Some(rule) = list.item(i) else { continue };
            if let Some(grouping) = rule.dyn_ref::<web_sys::CssGroupingRule>() {
                out.push(rule.css_text());
                walk(&grouping.css_rules(), out);
            } else {
                out.push(rule.css_text());
            }
        }
    }
    let mut out = Vec::new();
    let mut visit = |sheet: Option<web_sys::CssStyleSheet>| {
        if let Some(rules) = sheet.and_then(|s| s.css_rules().ok()) {
            walk(&rules, &mut out);
        }
    };
    let sheets = document.style_sheets();
    for i in 0..sheets.length() {
        visit(sheets.item(i).and_then(|s| s.dyn_into::<web_sys::CssStyleSheet>().ok()));
    }
    // The Web backend writes its cascade tiers into `document.adoptedStyleSheets`.
    let adopted = js_sys::Reflect::get(document, &"adoptedStyleSheets".into()).expect("adoptedStyleSheets");
    if let Some(adopted) = adopted.dyn_ref::<js_sys::Array>() {
        for sheet in adopted.iter() {
            visit(sheet.dyn_into::<web_sys::CssStyleSheet>().ok());
        }
    }
    out
}

#[wasm_bindgen_test]
fn keyframe_presets_and_starting_style_compile_to_live_css() {
    let window = web_sys::window().expect("window");
    let document = window.document().expect("document");
    let mount = document.create_element("div").expect("mount div");
    mount.set_id("motion-kf-root");
    document.body().expect("body").append_child(&mount).expect("append");
    let handle = nativeview_motion_showcase::web_mount::mount_motion_showcase("motion-kf-root")
        .expect("mount_motion_showcase");

    for id in ["kf-spin", "kf-pulse", "kf-bounce", "kf-ping", "kf-custom"] {
        let tile = document
            .query_selector(&format!("[data-testid=\"{id}\"] > *"))
            .expect("query tile")
            .unwrap_or_else(|| panic!("{id} tile"));
        let cs = window.get_computed_style(&tile).expect("cs").expect("cs present");
        let name = cs.get_property_value("animation-name").expect("animation-name");
        assert!(name.starts_with("nv-kf-") || name.starts_with('_'), "{id}: animation-name `{name}`");
        let count = cs.get_property_value("animation-iteration-count").expect("count");
        assert_eq!(count, "infinite", "{id}");
    }
    let rules = all_css_rules(&document);
    assert!(rules.iter().any(|r| r.starts_with("@keyframes") && r.contains("rotate(360deg)")), "spin keyframes");
    assert!(rules.iter().any(|r| r.contains("prefers-reduced-motion")), "reduced-motion overrides");

    let mount_btn = document
        .query_selector("[data-testid=\"kf-mount\"]")
        .expect("query mount")
        .expect("mount button")
        .dyn_into::<web_sys::HtmlElement>()
        .expect("HtmlElement");
    mount_btn.click();
    handle.flush();
    let card = document
        .query_selector("[data-testid=\"kf-entry-card\"]")
        .expect("query card")
        .expect("entry card mounted");
    let rules = all_css_rules(&document);
    assert!(
        rules.iter().any(|r| r.starts_with("@starting-style") && r.contains("opacity: 0")),
        "@starting-style rule present: {rules:?}"
    );
    let cs = window.get_computed_style(&card).expect("cs").expect("cs present");
    assert_ne!(cs.get_property_value("transition-duration").expect("duration"), "0s");

    drop(handle);
    mount.remove();
}
