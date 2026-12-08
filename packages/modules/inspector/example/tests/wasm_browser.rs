//! Live headless-Chrome `wasm-bindgen-test` verification for `packages/modules/inspector/example`.
//!
//! Verifies end-to-end that `nativeview-inspector-web` (`DomOverlayLayer` installed via
//! `ReactiveWebApp::with_backend_setup`, surviving `replace_backend_with_viewport`) attaches its
//! isolated ShadowRoot host to `document.body`, measures live DOM box/overflow/stacking state into
//! telemetry, synchronizes host-driven transitions (HUD flag toggles, HUD `×` close, picker click,
//! `F12`, and `Escape`) back to the reactive UI toolbar, and tears down hooks cleanly on drop.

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

fn click_shadow_flag(shadow: &web_sys::ShadowRoot, flag: &str) {
    let selector = format!("[data-role='hud'] [data-flag='{flag}']");
    let el: web_sys::HtmlElement = shadow
        .query_selector(&selector)
        .expect("querySelector hud flag")
        .expect("missing hud flag button")
        .dyn_into()
        .expect("HtmlElement");
    el.click();
}

fn dispatch_window_key(window: &web_sys::Window, key: &str, code: &str) {
    let init = web_sys::KeyboardEventInit::new();
    init.set_key(key);
    init.set_code(code);
    init.set_bubbles(true);
    init.set_cancelable(true);
    let ev = web_sys::KeyboardEvent::new_with_keyboard_event_init_dict("keydown", &init)
        .expect("create KeyboardEvent");
    let _ = window.dispatch_event(&ev);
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
    for flag in ["box", "flashes", "sc"] {
        assert_eq!(
            hud.query_selector(&format!("[data-flag='{flag}']"))
                .expect("q flag")
                .expect("flag btn")
                .get_attribute("data-active")
                .as_deref(),
            Some("true")
        );
    }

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

    // 3. Selecting the Overflow Card measures REAL live DOM overflow (`scroll > client`) and live
    //    bounding rect into telemetry (never hardcoded `baseline_snapshot()` constants).
    click_test_id(&container, "target-btn-overflow");
    handle.flush();
    let ov_el = container
        .query_selector("[data-testid='sample-overflow-card']")
        .expect("query overflow card")
        .expect("missing sample-overflow-card");
    assert!(
        ov_el.scroll_height() > ov_el.client_height() || ov_el.scroll_width() > ov_el.client_width(),
        "sample-overflow-card must genuinely overflow in live DOM (scroll {}x{}, client {}x{})",
        ov_el.scroll_width(),
        ov_el.scroll_height(),
        ov_el.client_width(),
        ov_el.client_height()
    );
    let ov_rect = ov_el.get_bounding_client_rect();
    let expected_dims = format!("{:.0}x{:.0}", ov_rect.width(), ov_rect.height());
    let live_bounds = text_of(&container, "telemetry-bounds");
    assert!(
        live_bounds.contains(&expected_dims),
        "expected live DOM bounds `{expected_dims}` in telemetry-bounds, got `{live_bounds}`"
    );
    assert!(
        text_of(&container, "telemetry-warnings").contains("OVERFLOW_CLIP"),
        "expected OVERFLOW_CLIP warning from live DOM measurement, got `{}`",
        text_of(&container, "telemetry-warnings")
    );

    // 4. Enabling PICKER_MODE via toolbar and clicking `sample-box-card` pins it in the ShadowRoot
    //    box-model overlay AND syncs exiting PICKER_MODE back to `telemetry-flags` in the UI.
    click_test_id(&container, "flag-btn-picker");
    handle.flush();
    assert_eq!(
        handle.inspector_flags_bits(),
        DEFAULT_INSPECTOR_FLAGS.with(InspectorFlags::PICKER_MODE).bits()
    );
    assert!(text_of(&container, "telemetry-flags").contains("PICK"));
    click_test_id(&container, "sample-box-card");
    handle.flush();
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
    assert_eq!(
        handle.inspector_flags_bits(),
        DEFAULT_INSPECTOR_FLAGS.bits(),
        "picker click must exit PICKER_MODE"
    );
    assert!(
        !text_of(&container, "telemetry-flags").contains("PICK"),
        "picker click exiting PICKER_MODE must sync back to telemetry-flags, got `{}`",
        text_of(&container, "telemetry-flags")
    );

    // 5. Clicking a Web HUD flag button (`SC`) toggles the flag and syncs back to UI telemetry.
    click_shadow_flag(&shadow, "sc");
    handle.flush();
    assert!(
        !text_of(&container, "telemetry-flags").contains("SC"),
        "toggling SC off in Web HUD must sync back to telemetry-flags, got `{}`",
        text_of(&container, "telemetry-flags")
    );

    // 6. Clicking Web HUD `×` close tears down the ShadowRoot host, syncs `telemetry-flags` to
    //    NONE, AND clears `telemetry-warnings` (proving OVERFLOW_CLIP requires active inspector).
    click_shadow_flag(&shadow, "close");
    handle.flush();
    assert_eq!(handle.inspector_flags_bits(), InspectorFlags::NONE.bits());
    assert!(
        inspector_host(&document).is_none(),
        "clicking Web HUD × must remove the ShadowRoot host from document.body"
    );
    assert!(
        text_of(&container, "telemetry-flags").contains("NONE"),
        "clicking Web HUD × must sync telemetry-flags back to NONE, got `{}`",
        text_of(&container, "telemetry-flags")
    );
    assert!(
        !text_of(&container, "telemetry-warnings").contains("OVERFLOW_CLIP"),
        "OVERFLOW_CLIP must not be reported while nativeview-inspector-web is inactive, got `{}`",
        text_of(&container, "telemetry-warnings")
    );

    // 7. Pressing `F12` toggles inspector ON (`InspectorFlags::ALL`) and syncs UI telemetry;
    //    pressing `Escape` exits `PICKER_MODE` and syncs back to UI telemetry.
    dispatch_window_key(&window, "F12", "F12");
    handle.flush();
    assert_eq!(handle.inspector_flags_bits(), InspectorFlags::ALL.bits());
    assert!(inspector_host(&document).is_some());
    assert!(
        text_of(&container, "telemetry-flags").contains("PICK"),
        "F12 enabling InspectorFlags::ALL must sync telemetry-flags, got `{}`",
        text_of(&container, "telemetry-flags")
    );
    dispatch_window_key(&window, "Escape", "Escape");
    handle.flush();
    assert!(
        !text_of(&container, "telemetry-flags").contains("PICK"),
        "Escape exiting PICKER_MODE must sync telemetry-flags, got `{}`",
        text_of(&container, "telemetry-flags")
    );

    // 8. Reset restores default flags & clears churn count.
    click_test_id(&container, "action-reset");
    handle.flush();
    assert_eq!(handle.inspector_flags_bits(), DEFAULT_INSPECTOR_FLAGS.bits());
    assert!(text_of(&container, "telemetry-heat").contains("churn=0"));

    // 9. Dropping the handle unmounts `#mount_id`, clears ON_CLOSE/ON_FLAGS_CHANGE hooks, and
    //    removes the inspector host; re-mounting a second instance works cleanly with no stale hook.
    drop(handle);
    assert_eq!(container.child_element_count(), 0);
    assert!(
        inspector_host(&document).is_none(),
        "dropping showcase handle must tear down inspector host"
    );

    let handle2 = start_inspector_showcase(mount_id).expect("second mount");
    assert_eq!(handle2.inspector_flags_bits(), DEFAULT_INSPECTOR_FLAGS.bits());
    drop(handle2);
    assert!(inspector_host(&document).is_none());
    container.remove();
}
