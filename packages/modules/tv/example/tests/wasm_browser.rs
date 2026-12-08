//! Live headless-Chrome `wasm-bindgen-test` verifying `nativeview-tv` + `nativeview-tv-web`
//! (`WebTvController`) on the live mounted `WebBackend`: real DOM `KeyboardEvent` spatial
//! navigation (`ArrowRight`, `ArrowDown`, `ArrowLeft`, `ArrowUp`), `Enter` activation, modal
//! focus-trap confinement, `Escape` / Tizen `keyCode=10009` / webOS `keyCode=461` Back handling,
//! remount-before-drop teardown without leaks, and clean DOM unmount on `Drop`.

#![cfg(all(target_arch = "wasm32", feature = "web"))]

use nativeview_tv::WebTvPlatform;
use wasm_bindgen::JsCast;
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

wasm_bindgen_test_configure!(run_in_browser);

struct TvBrowserGuard {
    mount: web_sys::Element,
}

impl TvBrowserGuard {
    fn new(document: &web_sys::Document, id: &str) -> Self {
        let body = document.body().expect("body");
        let mount = document.create_element("div").expect("create mount div");
        mount.set_id(id);
        body.append_child(&mount).expect("append mount div");
        Self { mount }
    }
}

impl Drop for TvBrowserGuard {
    fn drop(&mut self) {
        self.mount.remove();
    }
}

fn query_el(root: &web_sys::Element, test_id: &str) -> web_sys::HtmlElement {
    let sel = format!("[data-testid=\"{test_id}\"]");
    root.query_selector(&sel)
        .expect("query selector")
        .expect("control must exist in DOM")
        .dyn_into::<web_sys::HtmlElement>()
        .expect("HtmlElement")
}

fn click_control(root: &web_sys::Element, test_id: &str) {
    query_el(root, test_id).click();
}

fn active_test_id(document: &web_sys::Document) -> Option<String> {
    document
        .active_element()
        .and_then(|el| el.get_attribute("data-testid"))
}

fn dispatch_keydown(target: &web_sys::EventTarget, key: &str, key_code: u32) -> bool {
    let init = web_sys::KeyboardEventInit::new();
    init.set_key(key);
    init.set_key_code(key_code);
    init.set_bubbles(true);
    init.set_cancelable(true);
    let ev = web_sys::KeyboardEvent::new_with_keyboard_event_init_dict("keydown", &init)
        .expect("KeyboardEvent");
    let _ = target.dispatch_event(&ev);
    ev.default_prevented()
}

#[wasm_bindgen_test]
fn browser_tv_live_keyboard_spatial_nav_modal_trap_and_webos_back() {
    let window = web_sys::window().expect("window");
    let document = window.document().expect("document");
    let guard = TvBrowserGuard::new(&document, "tv-test-root");

    let handle = nativeview_tv_showcase::web_mount::mount_tv_showcase("tv-test-root")
        .expect("mount_tv_showcase");

    let summary = || {
        query_el(&guard.mount, "tv-focus-summary")
            .text_content()
            .unwrap_or_default()
    };
    let last_event = || {
        query_el(&guard.mount, "tv-last-event")
            .text_content()
            .unwrap_or_default()
    };
    let key_probe = || {
        query_el(&guard.mount, "tv-key-probe")
            .text_content()
            .unwrap_or_default()
    };

    assert!(summary().contains("Alpine 4K (#101)"), "initial: {}", summary());
    assert!(
        query_el(&guard.mount, "tv-overscan")
            .text_content()
            .unwrap_or_default()
            .contains("864x486")
    );

    // Focus the first tile and drive real DOM spatial navigation through WebTvController.
    let tile_101 = query_el(&guard.mount, "tile-101");
    tile_101.focus().expect("focus tile-101");
    handle.flush();
    assert_eq!(active_test_id(&document).as_deref(), Some("tile-101"));

    // Physical ArrowRight -> WebTvController moves real document.activeElement to tile-102.
    let prevented = dispatch_keydown(tile_101.as_ref(), "ArrowRight", 39);
    handle.flush();
    assert!(prevented, "ArrowRight must be defaultPrevented by WebTvController");
    assert_eq!(active_test_id(&document).as_deref(), Some("tile-102"));
    assert!(summary().contains("Oceanic HDR (#102)"), "after ArrowRight: {}", summary());

    // Physical ArrowDown -> moves DOM focus from Featured (tile-102) down to Continue (tile-202).
    let tile_102 = query_el(&guard.mount, "tile-102");
    let prevented = dispatch_keydown(tile_102.as_ref(), "ArrowDown", 40);
    handle.flush();
    assert!(prevented, "ArrowDown must be defaultPrevented by WebTvController");
    assert_eq!(active_test_id(&document).as_deref(), Some("tile-202"));
    assert!(summary().contains("Skia Deep Dive (#202)"), "after ArrowDown: {}", summary());

    // Physical Enter -> WebTvController activates focused tile via SyntheticClick -> on_press.
    let tile_202 = query_el(&guard.mount, "tile-202");
    let prevented = dispatch_keydown(tile_202.as_ref(), "Enter", 13);
    handle.flush();
    assert!(prevented, "Enter on focusable tile must be defaultPrevented by WebTvController");
    assert!(
        last_event().contains("Activated: Skia Deep Dive (#202)"),
        "after Enter: {}",
        last_event()
    );

    // Open modal trap: `tv-modal-group` gains `role="alertdialog" aria-modal="true"`.
    click_control(&guard.mount, "action-toggle-modal");
    handle.flush();
    assert!(summary().contains("Trap: ACTIVE"), "modal open: {}", summary());
    let modal_group = query_el(&guard.mount, "tv-modal-group");
    assert_eq!(modal_group.get_attribute("aria-modal").as_deref(), Some("true"));

    let modal_confirm = query_el(&guard.mount, "modal-confirm");
    modal_confirm.focus().expect("focus modal-confirm");
    handle.flush();

    // ArrowUp inside the active modal trap stays confined inside the modal.
    let prevented = dispatch_keydown(modal_confirm.as_ref(), "ArrowUp", 38);
    handle.flush();
    assert!(prevented, "ArrowUp inside modal trap must be defaultPrevented");
    assert_eq!(active_test_id(&document).as_deref(), Some("modal-confirm"));

    // ArrowRight inside the active modal trap moves DOM focus to modal-dismiss.
    let prevented = dispatch_keydown(modal_confirm.as_ref(), "ArrowRight", 39);
    handle.flush();
    assert!(prevented, "ArrowRight inside modal trap must be defaultPrevented");
    assert_eq!(active_test_id(&document).as_deref(), Some("modal-dismiss"));

    // Real webOS Back keyCode=461 KeyboardEvent dismisses the modal trap via WebTvController.
    let modal_dismiss = query_el(&guard.mount, "modal-dismiss");
    let prevented = dispatch_keydown(modal_dismiss.as_ref(), "Unidentified", 461);
    handle.flush();
    assert!(prevented, "webOS Back (461) must be defaultPrevented by WebTvController");
    assert!(summary().contains("Trap: OFF"), "after webOS Back: {}", summary());
    assert!(key_probe().contains("Some(Back)"), "webOS Back probe: {}", key_probe());

    // Re-open modal and verify Escape Back also dismisses through WebTvController.
    click_control(&guard.mount, "action-toggle-modal");
    handle.flush();
    assert!(summary().contains("Trap: ACTIVE"));
    let prevented = dispatch_keydown(window.as_ref(), "Escape", 27);
    handle.flush();
    assert!(prevented, "Escape Back must be defaultPrevented by WebTvController");
    assert!(summary().contains("Trap: OFF"), "after Escape Back: {}", summary());

    // Remount BEFORE dropping the first handle: old WebTvController tears down cleanly,
    // new mount takes over, dropping stale handle does not unmount the new mount.
    let handle2 = nativeview_tv_showcase::web_mount::mount_tv_showcase("tv-test-root")
        .expect("remount_tv_showcase");
    drop(handle);
    assert!(guard.mount.child_element_count() > 0, "stale handle drop must not unmount remount");

    let remounted_tile = query_el(&guard.mount, "tile-101");
    remounted_tile.focus().expect("focus remounted tile-101");
    handle2.flush();
    let prevented = dispatch_keydown(remounted_tile.as_ref(), "ArrowRight", 39);
    handle2.flush();
    assert!(prevented, "remounted WebTvController must intercept ArrowRight");
    assert_eq!(active_test_id(&document).as_deref(), Some("tile-102"));

    // Drop second handle: DOM cleared and WebTvController uninstalled (no leaked key hooks).
    drop(handle2);
    assert_eq!(guard.mount.child_element_count(), 0);
    let prevented_after_drop = dispatch_keydown(window.as_ref(), "ArrowRight", 39);
    assert!(
        !prevented_after_drop,
        "dropped WebTvController must not intercept keys after unmount"
    );
}

#[wasm_bindgen_test]
fn browser_tv_tizen_10009_back_and_remount_teardown() {
    let window = web_sys::window().expect("window");
    let document = window.document().expect("document");
    let guard = TvBrowserGuard::new(&document, "tv-tizen-root");

    let handle = nativeview_tv_showcase::web_mount::mount_tv_showcase_for_platform(
        "tv-tizen-root",
        WebTvPlatform::Tizen,
    )
    .expect("mount Tizen showcase");

    click_control(&guard.mount, "action-toggle-modal");
    handle.flush();
    assert!(
        query_el(&guard.mount, "tv-focus-summary")
            .text_content()
            .unwrap_or_default()
            .contains("Trap: ACTIVE")
    );

    // Real Tizen Back (keyCode=10009) KeyboardEvent flows through WebTvController to dismiss modal.
    let prevented = dispatch_keydown(window.as_ref(), "Unidentified", 10009);
    handle.flush();
    assert!(prevented, "Tizen Back (10009) must be defaultPrevented by WebTvController");
    assert!(
        query_el(&guard.mount, "tv-focus-summary")
            .text_content()
            .unwrap_or_default()
            .contains("Trap: OFF")
    );
    assert!(
        query_el(&guard.mount, "tv-key-probe")
            .text_content()
            .unwrap_or_default()
            .contains("Tizen")
    );

    drop(handle);
    assert_eq!(guard.mount.child_element_count(), 0);
    assert!(
        !dispatch_keydown(window.as_ref(), "Unidentified", 10009),
        "uninstalled Tizen WebTvController must not intercept keys after drop"
    );
}
