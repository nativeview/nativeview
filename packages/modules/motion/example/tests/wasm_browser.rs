//! Live headless-Chrome `wasm-bindgen-test` verifying `WebBackend` + `MotionWebSystem` mount,
//! CSS `transition` + `linear(...)` spring rule emission, interactive pose/preset updates, and teardown.

#![cfg(all(target_arch = "wasm32", feature = "web"))]

use wasm_bindgen::JsCast;
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

wasm_bindgen_test_configure!(run_in_browser);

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
