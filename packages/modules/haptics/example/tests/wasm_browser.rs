//! Live headless-Chrome `wasm-bindgen-test` verifying BOTH browser haptics paths:
//! 1. Non-iOS Chromium/Android path (`mount_haptics_showcase`): real `WebHaptics` Direct-FFI
//!    invoking `navigator.vibrate` with exact single-sourced `HAPTICS_WEB_POLICY` PWM patterns
//!    across `click`, `pointerdown`, `contextmenu`, `Switch` toggles, global mute/unmute, and
//!    ZERO iOS switch overlays created.
//! 2. iOS Safari switch-overlay path (`mount_haptics_showcase_with_overlay(..., Some(true))`):
//!    real `label[data-nv-decoration][data-nv-haptic]` + `<input type="checkbox" switch>`
//!    lifecycle across trigger switching, `Switch` toggles, global mute -> re-enable recovery,
//!    and clean `Drop` unmount.

#![cfg(all(target_arch = "wasm32", feature = "web"))]

use nativeview_haptics::policy::{
    IMPACT_LIGHT_MS, IMPACT_MEDIUM_MS, IMPACT_RIGID_MS, INTERACTION_LONG_PRESS_MS,
    INTERACTION_TOGGLE_OFF_MS, INTERACTION_TOGGLE_ON_MS, NOTIFICATION_SUCCESS_MS,
};
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

wasm_bindgen_test_configure!(run_in_browser);

struct BrowserTestGuard {
    mount: web_sys::Element,
    restore_vibrate: bool,
}

impl BrowserTestGuard {
    fn new(document: &web_sys::Document, id: &str, stub_vibrate: bool) -> Self {
        let body = document.body().expect("body");
        let mount = document.create_element("div").expect("create mount div");
        mount.set_id(id);
        body.append_child(&mount).expect("append mount div");
        if stub_vibrate {
            install_vibrate_recorder();
        }
        Self {
            mount,
            restore_vibrate: stub_vibrate,
        }
    }
}

impl Drop for BrowserTestGuard {
    fn drop(&mut self) {
        self.mount.remove();
        if self.restore_vibrate {
            uninstall_vibrate_recorder();
        }
    }
}

fn install_vibrate_recorder() {
    let f = js_sys::Function::new_no_args(
        r#"
        const nav = globalThis.navigator;
        globalThis.__nvOrigVibrateDesc = Object.getOwnPropertyDescriptor(nav, 'vibrate');
        globalThis.__nvVibrateLog = [];
        Object.defineProperty(nav, 'vibrate', {
          configurable: true,
          writable: true,
          value: (pattern) => {
            const arr = Array.isArray(pattern) ? pattern.map(Number) : [Number(pattern)];
            globalThis.__nvVibrateLog.push(arr);
            return true;
          },
        });
        "#,
    );
    let _ = f.call0(&JsValue::UNDEFINED);
}

fn uninstall_vibrate_recorder() {
    let f = js_sys::Function::new_no_args(
        r#"
        const nav = globalThis.navigator;
        if (globalThis.__nvOrigVibrateDesc) {
          Object.defineProperty(nav, 'vibrate', globalThis.__nvOrigVibrateDesc);
        } else {
          delete nav.vibrate;
        }
        delete globalThis.__nvOrigVibrateDesc;
        delete globalThis.__nvVibrateLog;
        "#,
    );
    let _ = f.call0(&JsValue::UNDEFINED);
}

fn take_vibrate_log() -> Vec<Vec<u16>> {
    let f = js_sys::Function::new_no_args(
        r#"
        const out = (globalThis.__nvVibrateLog || []).slice();
        globalThis.__nvVibrateLog = [];
        return out;
        "#,
    );
    let raw = f.call0(&JsValue::UNDEFINED).expect("read vibrate log");
    let arr = js_sys::Array::from(&raw);
    let mut out = Vec::with_capacity(arr.length() as usize);
    for entry in arr.iter() {
        let inner = js_sys::Array::from(&entry);
        let mut pat = Vec::with_capacity(inner.length() as usize);
        for v in inner.iter() {
            pat.push(v.as_f64().unwrap_or(0.0) as u16);
        }
        out.push(pat);
    }
    out
}

fn query_el(document: &web_sys::Document, test_id: &str) -> web_sys::HtmlElement {
    let sel = format!("[data-testid=\"{test_id}\"]");
    document
        .query_selector(&sel)
        .expect("query selector")
        .expect("control must exist in DOM")
        .dyn_into::<web_sys::HtmlElement>()
        .expect("HtmlElement")
}

fn click_control(document: &web_sys::Document, test_id: &str) {
    query_el(document, test_id).click();
}

fn dispatch_pointer_down(document: &web_sys::Document, test_id: &str) {
    let el = query_el(document, test_id);
    let init = web_sys::PointerEventInit::new();
    init.set_bubbles(true);
    init.set_cancelable(true);
    init.set_button(0);
    init.set_buttons(1);
    init.set_pointer_id(1);
    init.set_pointer_type("touch");
    init.set_is_primary(true);
    let ev = web_sys::PointerEvent::new_with_event_init_dict("pointerdown", &init)
        .expect("PointerEvent");
    let _ = el.dispatch_event(&ev);
}

fn dispatch_context_menu(document: &web_sys::Document, test_id: &str) {
    let el = query_el(document, test_id);
    let init = web_sys::MouseEventInit::new();
    init.set_bubbles(true);
    init.set_cancelable(true);
    init.set_button(2);
    let ev = web_sys::MouseEvent::new_with_mouse_event_init_dict("contextmenu", &init)
        .expect("MouseEvent");
    let _ = el.dispatch_event(&ev);
}

#[wasm_bindgen_test]
fn non_ios_browser_fires_pwm_vibrate_patterns_with_zero_switch_overlays() {
    let window = web_sys::window().expect("window");
    let document = window.document().expect("document");
    let guard = BrowserTestGuard::new(&document, "haptics-vibrate-root", true);

    let handle =
        nativeview_haptics_showcase::web_mount::mount_haptics_showcase("haptics-vibrate-root")
            .expect("mount_haptics_showcase");

    // Non-iOS desktop Chrome must attach zero iOS switch overlays.
    assert!(
        guard
            .mount
            .query_selector("label[data-nv-haptic]")
            .expect("query overlays")
            .is_none(),
        "non-iOS browser must create 0 iOS switch overlays"
    );

    // 1. Default pad (PressActivate + ImpactMedium) fires IMPACT_MEDIUM_MS.
    let _ = take_vibrate_log();
    click_control(&document, "haptic-trigger-pad");
    handle.flush();
    assert_eq!(take_vibrate_log(), vec![IMPACT_MEDIUM_MS.to_vec()]);
    assert_eq!(
        query_el(&document, "badge-fires").text_content().as_deref(),
        Some("Fires: 1")
    );

    // 2. Declarative `haptic_down:` fires IMPACT_LIGHT_MS on real DOM pointerdown.
    dispatch_pointer_down(&document, "decl-down-card");
    handle.flush();
    assert_eq!(take_vibrate_log(), vec![IMPACT_LIGHT_MS.to_vec()]);
    assert_eq!(
        query_el(&document, "badge-fires").text_content().as_deref(),
        Some("Fires: 2")
    );

    // 3. Declarative `haptic_long_press:` fires INTERACTION_LONG_PRESS_MS on real DOM contextmenu.
    dispatch_context_menu(&document, "decl-long-press-card");
    handle.flush();
    assert_eq!(
        take_vibrate_log(),
        vec![INTERACTION_LONG_PRESS_MS.to_vec()]
    );
    assert_eq!(
        query_el(&document, "badge-fires").text_content().as_deref(),
        Some("Fires: 3")
    );

    // 4. Switch C1 toggles fire ToggleOn then ToggleOff PWM patterns.
    click_control(&document, "haptic-demo-switch");
    handle.flush();
    click_control(&document, "haptic-demo-switch");
    handle.flush();
    assert_eq!(
        take_vibrate_log(),
        vec![
            INTERACTION_TOGGLE_ON_MS.to_vec(),
            INTERACTION_TOGGLE_OFF_MS.to_vec(),
        ]
    );

    // 5. Preset switching updates PWM pattern (ImpactRigid & NotificationSuccess).
    click_control(&document, "preset-impact-rigid");
    handle.flush();
    let _ = take_vibrate_log();
    click_control(&document, "haptic-trigger-pad");
    handle.flush();
    assert_eq!(take_vibrate_log(), vec![IMPACT_RIGID_MS.to_vec()]);

    click_control(&document, "preset-success");
    handle.flush();
    let _ = take_vibrate_log();
    click_control(&document, "decl-press-card");
    handle.flush();
    assert_eq!(
        take_vibrate_log(),
        vec![NOTIFICATION_SUCCESS_MS.to_vec()]
    );

    // 6. Global Mute silences ALL 5 haptic surfaces; unmuting restores playback.
    click_control(&document, "toggle-haptics-enabled");
    handle.flush();
    let _ = take_vibrate_log();

    click_control(&document, "haptic-trigger-pad");
    handle.flush();
    click_control(&document, "decl-press-card");
    handle.flush();
    dispatch_pointer_down(&document, "decl-down-card");
    handle.flush();
    dispatch_context_menu(&document, "decl-long-press-card");
    handle.flush();
    click_control(&document, "haptic-demo-switch");
    handle.flush();
    assert!(
        take_vibrate_log().is_empty(),
        "muted showcase must invoke navigator.vibrate 0 times across all surfaces"
    );

    click_control(&document, "toggle-haptics-enabled");
    handle.flush();
    let _ = take_vibrate_log();
    click_control(&document, "haptic-trigger-pad");
    handle.flush();
    assert_eq!(
        take_vibrate_log(),
        vec![NOTIFICATION_SUCCESS_MS.to_vec()]
    );

    drop(handle);
    assert_eq!(guard.mount.child_element_count(), 0);
}

#[wasm_bindgen_test]
fn ios_switch_overlay_attaches_switches_mutes_and_recovers() {
    let window = web_sys::window().expect("window");
    let document = window.document().expect("document");
    let guard = BrowserTestGuard::new(&document, "haptics-ios-root", false);

    let handle = nativeview_haptics_showcase::web_mount::mount_haptics_showcase_with_overlay(
        "haptics-ios-root",
        Some(true),
    )
    .expect("mount_haptics_showcase_with_overlay");

    let pad = query_el(&document, "haptic-trigger-pad");
    let decl_press = query_el(&document, "decl-press-card");
    let switch_el = query_el(&document, "haptic-demo-switch");

    // Eligible PressActivate nodes carry `<label data-nv-decoration data-nv-haptic><input switch></label>`.
    let pad_overlay = pad
        .query_selector("label[data-nv-decoration][data-nv-haptic]")
        .expect("query pad overlay")
        .expect("PressActivate pad must carry label[data-nv-haptic]");
    assert!(
        pad_overlay
            .query_selector("input[type=\"checkbox\"][switch][data-nv-haptic-input]")
            .expect("query switch input")
            .is_some(),
        "HapticWebSystem overlay must contain <input type=\"checkbox\" switch>"
    );
    assert!(decl_press
        .query_selector("label[data-nv-haptic]")
        .expect("query decl-press")
        .is_some());
    assert!(switch_el
        .query_selector("label[data-nv-haptic]")
        .expect("query switch")
        .is_some());
    assert!(query_el(&document, "decl-down-card")
        .query_selector("label[data-nv-haptic]")
        .expect("query decl-down")
        .is_none());
    assert!(query_el(&document, "decl-long-press-card")
        .query_selector("label[data-nv-haptic]")
        .expect("query decl-long")
        .is_none());

    // Switching pad trigger to PressDown detaches overlay; PressActivate restores it.
    click_control(&document, "trigger-down");
    handle.flush();
    assert!(pad
        .query_selector("label[data-nv-haptic]")
        .expect("query pad on PressDown")
        .is_none());
    click_control(&document, "trigger-press");
    handle.flush();
    assert!(pad
        .query_selector("label[data-nv-haptic]")
        .expect("query pad on PressActivate")
        .is_some());

    // Global Mute detaches overlays from ALL 3 eligible surfaces (and keeps Switch detached on toggle).
    click_control(&document, "toggle-haptics-enabled");
    handle.flush();
    assert_eq!(
        query_el(&document, "badge-status").text_content().as_deref(),
        Some("Muted")
    );
    assert!(pad.query_selector("label[data-nv-haptic]").expect("q").is_none());
    assert!(decl_press.query_selector("label[data-nv-haptic]").expect("q").is_none());
    assert!(switch_el.query_selector("label[data-nv-haptic]").expect("q").is_none());

    click_control(&document, "haptic-demo-switch");
    handle.flush();
    assert_eq!(switch_el.get_attribute("aria-checked").as_deref(), Some("true"));
    assert!(switch_el.query_selector("label[data-nv-haptic]").expect("q").is_none());

    // Re-enabling restores overlays on all 3 PressActivate surfaces.
    click_control(&document, "toggle-haptics-enabled");
    handle.flush();
    assert_eq!(
        query_el(&document, "badge-status").text_content().as_deref(),
        Some("Enabled")
    );
    assert!(pad.query_selector("label[data-nv-haptic]").expect("q").is_some());
    assert!(decl_press.query_selector("label[data-nv-haptic]").expect("q").is_some());
    assert!(switch_el.query_selector("label[data-nv-haptic]").expect("q").is_some());

    drop(handle);
    assert_eq!(guard.mount.child_element_count(), 0);
}
