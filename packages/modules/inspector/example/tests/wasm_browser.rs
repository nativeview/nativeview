//! Live headless-Chrome `wasm-bindgen-test` verification for `packages/modules/inspector/example`.
//!
//! Verifies end-to-end that `nativeview-inspector-web` (`DomOverlayLayer` installed via
//! `ReactiveWebApp::with_backend_setup`, surviving `replace_backend_with_viewport`) attaches its
//! isolated ShadowRoot host to `document.body`, updates HUD / stacking-context / paint-flash /
//! box-model overlay layers when flags and churn buttons are toggled, updates live telemetry, and
//! tears down cleanly on drop.

#![cfg(all(target_arch = "wasm32", feature = "web"))]

use nativeview_inspector::InspectorFlags;
use nativeview_inspector_showcase::state::DEFAULT_INSPECTOR_FLAGS;
use nativeview_inspector_showcase::web::start_inspector_showcase;
use wasm_bindgen::JsCast;
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

wasm_bindgen_test_configure!(run_in_browser);

fn click_test_id(container: &web_sys::Element, test_id: &str) {
    let selector = format!("[data-testid='{test_id}']");
    let el: web_sys::HtmlElement = container
        .query_selector(&selector)
        .expect("querySelector")
        .expect("missing clickable test_id")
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

fn inspector_host(document: &web_sys::Document) -> Option<web_sys::Element> {
    document
        .query_selector("[data-nv-inspector-host='1']")
        .expect("query inspector host")
}

#[wasm_bindgen_test]
fn web_inspector_showcase_mounts_dom_overlay_toggles_flags_flashes_and_updates_telemetry() {
    let window = web_sys::window().expect("browser window");
    let document = window.document().expect("browser document");
    let body = document.body().expect("document body");

    let mount_id = "nv-inspector-showcase-browser-test";
    if let Some(old) = document.get_element_by_id(mount_id) {
        old.remove();
    }
    if let Some(old_host) = inspector_host(&document) {
        old_host.remove();
    }

    let container = document.create_element("div").expect("create mount div");
    container.set_id(mount_id);
    let _ = container.set_attribute("style", "width:1024px;height:700px;");
    body.append_child(&container).expect("append mount div");

    let handle = start_inspector_showcase(mount_id).expect("start_inspector_showcase");

    // 1. ReactiveWebApp::with_backend_setup survived `replace_backend_with_viewport` and mounted
    //    the isolated ShadowRoot `<div data-nv-inspector-host="1">` strictly outside `#mount_id`.
    assert_eq!(handle.inspector_flags_bits(), DEFAULT_INSPECTOR_FLAGS.bits());
    let host = inspector_host(&document)
        .expect("inspector ShadowRoot host must mount on document.body after Frame 0");
    assert!(
        !container.contains(Some(&host)),
        "inspector host must live strictly outside mount_root"
    );
    let shadow = host.shadow_root().expect("open inspector ShadowRoot");
    let hud = shadow
        .query_selector("[data-role='hud']")
        .expect("query hud")
        .expect("inspector HUD pill");
    assert_eq!(
        hud.query_selector("[data-flag='box']")
            .expect("q box")
            .expect("box btn")
            .get_attribute("data-active")
            .as_deref(),
        Some("true")
    );
    assert_eq!(
        hud.query_selector("[data-flag='flashes']")
            .expect("q flashes")
            .expect("flashes btn")
            .get_attribute("data-active")
            .as_deref(),
        Some("true")
    );
    assert_eq!(
        hud.query_selector("[data-flag='sc']")
            .expect("q sc")
            .expect("sc btn")
            .get_attribute("data-active")
            .as_deref(),
        Some("true")
    );

    // Stacking-context badge for `sample-stacking-card` (`z-index: 4`) must be active in `sc-layer`.
    let sc_badges = shadow
        .query_selector_all("[data-role='sc-layer'] .sc[data-active='1']")
        .expect("query active sc badges");
    assert!(
        sc_badges.length() >= 1,
        "expected at least one active stacking-context badge for sample-stacking-card"
    );

    // 2. Clicking "Trigger Churn" updates heat telemetry AND lights up live `.flash[data-active='1']`
    //    borders in the ShadowRoot flash layer.
    click_test_id(&container, "action-churn");
    handle.flush();
    assert!(
        text_of(&container, "telemetry-heat").contains("churn=1"),
        "expected churn=1 in telemetry-heat, got `{}`",
        text_of(&container, "telemetry-heat")
    );
    let active_flashes = shadow
        .query_selector_all("[data-role='flash-layer'] .flash[data-active='1']")
        .expect("query active flashes");
    assert!(
        active_flashes.length() >= 1,
        "expected active paint-flash overlay slots after churn commit"
    );

    // 3. Selecting the Overflow Card updates telemetry with OVERFLOW_CLIP warning.
    click_test_id(&container, "target-btn-overflow");
    handle.flush();
    assert!(
        text_of(&container, "telemetry-warnings").contains("OVERFLOW_CLIP"),
        "expected OVERFLOW_CLIP warning in telemetry-warnings, got `{}`",
        text_of(&container, "telemetry-warnings")
    );

    // 4. Enabling PICKER_MODE via toolbar and clicking `sample-box-card` pins it in the ShadowRoot
    //    box-model overlay (`data-test-id="sample-box-card"` + populated tooltip).
    click_test_id(&container, "flag-btn-picker");
    handle.flush();
    assert_eq!(
        handle.inspector_flags_bits(),
        DEFAULT_INSPECTOR_FLAGS.with(InspectorFlags::PICKER_MODE).bits()
    );
    click_test_id(&container, "sample-box-card");
    let box_layer = shadow
        .query_selector("[data-role='box-model']")
        .expect("query box-model")
        .expect("box-model layer");
    assert_eq!(
        box_layer.get_attribute("data-test-id").as_deref(),
        Some("sample-box-card"),
        "clicking sample-box-card in PICKER_MODE must pin it in WebInspectorOverlay"
    );
    let tooltip_txt = shadow
        .query_selector("[data-role='tooltip']")
        .expect("query tooltip")
        .expect("tooltip el")
        .text_content()
        .unwrap_or_default();
    assert!(
        tooltip_txt.contains("sample-box-card"),
        "expected box-model tooltip to reference sample-box-card, got `{tooltip_txt}`"
    );

    // 5. Clicking "Off" clears InspectorFlags and removes `<div data-nv-inspector-host="1">`.
    click_test_id(&container, "flag-btn-off");
    handle.flush();
    assert_eq!(handle.inspector_flags_bits(), InspectorFlags::NONE.bits());
    assert!(
        text_of(&container, "telemetry-flags").contains("NONE"),
        "expected NONE in telemetry-flags, got `{}`",
        text_of(&container, "telemetry-flags")
    );
    assert!(
        inspector_host(&document).is_none(),
        "disabling inspector flags must tear down the ShadowRoot host from document.body"
    );

    // 6. Clicking "All" re-mounts the ShadowRoot host cleanly with all visual overlays active.
    click_test_id(&container, "flag-btn-all");
    handle.flush();
    assert_eq!(handle.inspector_flags_bits(), DEFAULT_INSPECTOR_FLAGS.bits());
    assert!(
        inspector_host(&document).is_some(),
        "re-enabling inspector flags must re-mount the ShadowRoot host"
    );

    // 7. Reset restores default flags & clears churn count.
    click_test_id(&container, "action-reset");
    handle.flush();
    assert_eq!(handle.inspector_flags_bits(), DEFAULT_INSPECTOR_FLAGS.bits());
    assert!(text_of(&container, "telemetry-heat").contains("churn=0"));

    // 8. Dropping the handle unmounts `#mount_id` and removes the inspector host.
    drop(handle);
    assert_eq!(container.child_element_count(), 0);
    assert!(
        inspector_host(&document).is_none(),
        "dropping showcase handle must tear down inspector host"
    );
    container.remove();
}
