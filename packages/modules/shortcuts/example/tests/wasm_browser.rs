//! Live headless-Chrome browser tests verifying `install_shortcuts_web` synchronous
//! `preventDefault()`, `ShortcutProvider` + `ShortcutScope` modal barriers, and hint formatting.

#![cfg(all(target_arch = "wasm32", feature = "web"))]

use nativeview_shortcuts::PlatformKeyStyle;
use nativeview_shortcuts_showcase::web::{
    start_shortcuts_showcase, start_shortcuts_showcase_with_platform,
};
use wasm_bindgen::JsCast;
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};
use web_sys::{KeyboardEvent, KeyboardEventInit};

wasm_bindgen_test_configure!(run_in_browser);

fn dispatch_window_keydown(
    window: &web_sys::Window,
    key: &str,
    code: &str,
    meta: bool,
    ctrl: bool,
) -> bool {
    let init = KeyboardEventInit::new();
    init.set_key(key);
    init.set_code(code);
    init.set_meta_key(meta);
    init.set_ctrl_key(ctrl);
    init.set_bubbles(true);
    init.set_cancelable(true);
    let ev = KeyboardEvent::new_with_keyboard_event_init_dict("keydown", &init)
        .expect("construct KeyboardEvent");
    let _ = window.dispatch_event(&ev);
    ev.default_prevented()
}

#[wasm_bindgen_test]
fn shortcuts_web_prevent_default_modal_barrier_and_hint_formatting() {
    let window = web_sys::window().expect("window");
    let doc = window.document().expect("document");
    let body = doc.body().expect("body");
    let mount = doc.create_element("div").expect("create mount div");
    mount.set_id("shortcuts-browser-test");
    body.append_child(&mount).expect("append mount div");

    let handle = start_shortcuts_showcase_with_platform(
        "shortcuts-browser-test",
        PlatformKeyStyle::Apple,
    )
    .expect("mount shortcuts showcase");
    handle.flush();

    let text_of = |test_id: &str| -> String {
        doc.query_selector(&format!("[data-testid='{test_id}']"))
            .ok()
            .flatten()
            .and_then(|el| el.text_content())
            .unwrap_or_default()
    };

    assert_eq!(text_of("hint-palette"), "⌘K");
    assert_eq!(text_of("hint-save"), "⌘S");
    assert!(text_of("telemetry-counts").contains("Selected: 0 | Saves: 0"));

    // 1. Primary+S (Meta+S on Apple) triggers synchronous preventDefault() AND increments Saves.
    let prevented_save = dispatch_window_keydown(&window, "s", "KeyS", true, false);
    handle.flush();
    assert!(prevented_save, "install_shortcuts_web must synchronously preventDefault() on Meta+S");
    assert!(
        text_of("telemetry-counts").contains("Saves: 1"),
        "Meta+S must increment Saves, got: {}",
        text_of("telemetry-counts")
    );

    // 2. Bare J advances selection 0 -> 1.
    let _ = dispatch_window_keydown(&window, "j", "KeyJ", false, false);
    handle.flush();
    assert!(
        text_of("telemetry-counts").contains("Selected: 1"),
        "bare J must advance selection to 1, got: {}",
        text_of("telemetry-counts")
    );

    // 3. Primary+K opens modal barrier palette (synchronous preventDefault), blocking bare J.
    let prevented_palette = dispatch_window_keydown(&window, "k", "KeyK", true, false);
    handle.flush();
    assert!(prevented_palette, "Meta+K must synchronously preventDefault()");
    assert!(text_of("telemetry-counts").contains("Palette: OPEN"));

    let _ = dispatch_window_keydown(&window, "j", "KeyJ", false, false);
    handle.flush();
    assert!(
        text_of("telemetry-counts").contains("Selected: 1"),
        "modal barrier must block bare J while palette is open, got: {}",
        text_of("telemetry-counts")
    );

    // 4. Escape closes the palette cleanly.
    let _ = dispatch_window_keydown(&window, "Escape", "Escape", false, false);
    handle.flush();
    assert!(text_of("telemetry-counts").contains("Palette: CLOSED"));

    // 5. Clicking Standard Hints updates rendered badges to Ctrl+K / Ctrl+S.
    let std_btn = doc
        .query_selector("[data-testid='style-standard']")
        .expect("query style-standard")
        .expect("style-standard button")
        .dyn_into::<web_sys::HtmlElement>()
        .expect("HtmlElement");
    std_btn.click();
    handle.flush();
    assert_eq!(text_of("hint-palette"), "Ctrl+K");
    assert_eq!(text_of("hint-save"), "Ctrl+S");

    drop(handle);
    let _ = body.remove_child(&mount);
}

#[wasm_bindgen_test]
fn start_shortcuts_showcase_aligns_detected_platform_hints_and_primary_save() {
    let window = web_sys::window().expect("window");
    let doc = window.document().expect("document");
    let body = doc.body().expect("body");
    let mount = doc.create_element("div").expect("create mount div");
    mount.set_id("shortcuts-browser-detected-test");
    body.append_child(&mount).expect("append mount div");

    let nav = window.navigator();
    let expected_platform = PlatformKeyStyle::from_browser_strings(
        &nav.platform().unwrap_or_default(),
        &nav.user_agent().unwrap_or_default(),
    );
    let (expected_save_hint, expected_palette_hint, use_meta, use_ctrl) = match expected_platform {
        PlatformKeyStyle::Apple => ("⌘S", "⌘K", true, false),
        PlatformKeyStyle::Standard => ("Ctrl+S", "Ctrl+K", false, true),
    };

    let handle = start_shortcuts_showcase("shortcuts-browser-detected-test")
        .expect("mount detected shortcuts showcase");
    handle.flush();

    let text_of = |test_id: &str| -> String {
        doc.query_selector(&format!("[data-testid='{test_id}']"))
            .ok()
            .flatten()
            .and_then(|el| el.text_content())
            .unwrap_or_default()
    };

    assert_eq!(
        text_of("hint-save"),
        expected_save_hint,
        "hint-save badge must match detected browser platform ({expected_platform:?})"
    );
    assert_eq!(
        text_of("host-hint-palette"),
        expected_palette_hint,
        "ShortcutHint must match detected browser platform ({expected_platform:?})"
    );
    assert!(text_of("telemetry-counts").contains("Saves: 0"));

    let prevented = dispatch_window_keydown(&window, "s", "KeyS", use_meta, use_ctrl);
    handle.flush();
    assert!(
        prevented,
        "start_shortcuts_showcase must synchronously preventDefault() on Primary+S ({expected_platform:?})"
    );
    assert!(
        text_of("telemetry-counts").contains("Saves: 1"),
        "matching Primary+S ({expected_platform:?}) must increment Saves, got: {}",
        text_of("telemetry-counts")
    );

    drop(handle);
    let _ = body.remove_child(&mount);
}
