//! Live headless-Chrome `wasm-bindgen-test` verifying `WebBackend` + `HapticWebSystem` mount,
//! real `label[data-nv-haptic]` / `input[data-nv-haptic-input][switch]` decoration lifecycle across
//! trigger switches, `PressHaptic` preset updates, `Switch` toggles, mute teardown, and `Drop` unmount.

#![cfg(all(target_arch = "wasm32", feature = "web"))]

use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

wasm_bindgen_test_configure!(run_in_browser);

fn click_control(document: &web_sys::Document, test_id: &str) {
    let sel = format!("[data-testid=\"{test_id}\"]");
    document
        .query_selector(&sel)
        .expect("query selector")
        .expect("control must exist in DOM")
        .dyn_into::<web_sys::HtmlElement>()
        .expect("HtmlElement")
        .click();
}

#[wasm_bindgen_test]
fn haptics_web_showcase_mounts_decorations_switches_presets_mutes_and_unmounts() {
    // Enable iOS Safari switch-overlay path in desktop headless Chrome before first probe.
    let global = js_sys::global();
    let _ = js_sys::Reflect::set(
        &global,
        &JsValue::from_str("__NV_FORCE_IOS_HAPTIC_OVERLAY"),
        &JsValue::TRUE,
    );

    let window = web_sys::window().expect("window");
    let document = window.document().expect("document");
    let body = document.body().expect("body");

    let mount = document.create_element("div").expect("create mount div");
    mount.set_id("haptics-test-root");
    body.append_child(&mount).expect("append mount div");

    let handle =
        nativeview_haptics_showcase::web_mount::mount_haptics_showcase("haptics-test-root")
            .expect("mount_haptics_showcase");

    // Eligible PressActivate nodes carry real `<label data-nv-decoration data-nv-haptic><input switch></label>`.
    let pad = document
        .query_selector("[data-testid=\"haptic-trigger-pad\"]")
        .expect("query pad")
        .expect("haptic-trigger-pad exists");
    let pad_overlay = pad
        .query_selector("label[data-nv-decoration][data-nv-haptic]")
        .expect("query pad overlay")
        .expect("PressActivate pad must carry label[data-nv-haptic]");
    let switch_input = pad_overlay
        .query_selector("input[type=\"checkbox\"][switch][data-nv-haptic-input]")
        .expect("query switch input");
    assert!(
        switch_input.is_some(),
        "HapticWebSystem overlay must contain <input type=\"checkbox\" switch>"
    );

    // Declarative `view! haptic:` card and `Switch` carry overlays; `haptic_down:` and `haptic_long_press:` stay overlay-free.
    assert!(
        document
            .query_selector("[data-testid=\"decl-press-card\"] label[data-nv-haptic]")
            .expect("query decl-press overlay")
            .is_some(),
        "decl-press-card must carry label[data-nv-haptic]"
    );
    assert!(
        document
            .query_selector("[data-testid=\"haptic-demo-switch\"] label[data-nv-haptic]")
            .expect("query switch overlay")
            .is_some(),
        "Switch must carry label[data-nv-haptic]"
    );
    assert!(
        document
            .query_selector("[data-testid=\"decl-down-card\"] label[data-nv-haptic]")
            .expect("query decl-down overlay")
            .is_none(),
        "PressDown-only node must not create an iOS switch overlay"
    );
    assert!(
        document
            .query_selector("[data-testid=\"decl-long-press-card\"] label[data-nv-haptic]")
            .expect("query decl-long-press overlay")
            .is_none(),
        "LongPress-only node must not create an iOS switch overlay"
    );

    // Interactive preset switch updates the active preset badge and pad readout.
    click_control(&document, "preset-success");
    assert!(handle.pump());
    let preset_badge = document
        .query_selector("[data-testid=\"badge-preset\"]")
        .expect("query preset badge")
        .expect("badge-preset exists");
    assert_eq!(preset_badge.text_content().as_deref(), Some("Success"));
    assert!(
        pad.query_selector("label[data-nv-haptic]")
            .expect("query pad overlay after preset")
            .is_some()
    );

    // Switching pad trigger to PressDown detaches its overlay; returning to PressActivate restores it.
    click_control(&document, "trigger-down");
    assert!(handle.pump());
    assert!(
        pad.query_selector("label[data-nv-haptic]")
            .expect("query pad overlay on PressDown")
            .is_none(),
        "switching trigger to PressDown must detach label[data-nv-haptic]"
    );
    click_control(&document, "trigger-press");
    assert!(handle.pump());
    assert!(
        pad.query_selector("label[data-nv-haptic]")
            .expect("query pad overlay on PressActivate")
            .is_some(),
        "returning trigger to PressActivate must re-attach label[data-nv-haptic]"
    );

    // Toggling the Switch flips aria-checked while preserving its C1 haptic overlay.
    click_control(&document, "haptic-demo-switch");
    assert!(handle.pump());
    let switch_el = document
        .query_selector("[data-testid=\"haptic-demo-switch\"]")
        .expect("query switch")
        .expect("switch exists");
    assert_eq!(
        switch_el.get_attribute("aria-checked").as_deref(),
        Some("true")
    );
    assert!(
        switch_el
            .query_selector("label[data-nv-haptic]")
            .expect("query switch overlay after toggle")
            .is_some()
    );

    // Muting haptics detaches the pad's Haptic row and removes its DOM overlay cleanly.
    click_control(&document, "toggle-haptics-enabled");
    assert!(handle.pump());
    let status_badge = document
        .query_selector("[data-testid=\"badge-status\"]")
        .expect("query status badge")
        .expect("badge-status exists");
    assert_eq!(status_badge.text_content().as_deref(), Some("Muted"));
    assert!(
        pad.query_selector("label[data-nv-haptic]")
            .expect("query pad overlay while muted")
            .is_none(),
        "muting haptics must detach label[data-nv-haptic] from the trigger pad"
    );

    // Clean teardown removes the entire mounted DOM subtree.
    drop(handle);
    assert_eq!(mount.child_element_count(), 0);
    mount.remove();
    let _ = js_sys::Reflect::delete_property(
        &global,
        &JsValue::from_str("__NV_FORCE_IOS_HAPTIC_OVERLAY"),
    );
}
