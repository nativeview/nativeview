//! Live headless-Chrome `wasm-bindgen-test` verifying `nativeview-tv` + `nativeview-tv-web`
//! (`WebTvController`) spatial focus traversal, per-group LRU memory, modal focus trap,
//! Tizen/webOS Back key normalization, and clean DOM unmount on `Drop`.

#![cfg(all(target_arch = "wasm32", feature = "web"))]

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

#[wasm_bindgen_test]
fn browser_tv_spatial_focus_lru_modal_trap_and_vendor_keys_work_end_to_end() {
    let window = web_sys::window().expect("window");
    let document = window.document().expect("document");
    let guard = TvBrowserGuard::new(&document, "tv-test-root");

    let handle = nativeview_tv_showcase::web_mount::mount_tv_showcase("tv-test-root")
        .expect("mount_tv_showcase");

    let summary = || {
        query_el(&document, "tv-focus-summary")
            .text_content()
            .unwrap_or_default()
    };

    assert!(summary().contains("Alpine 4K (#101)"), "initial: {}", summary());
    assert!(
        query_el(&document, "tv-overscan")
            .text_content()
            .unwrap_or_default()
            .contains("864x486")
    );

    // Move Right across Featured shelf (101 -> 102 -> 103), Down to Continue shelf (203),
    // Left -> Up restores Featured LRU memory (103).
    click_control(&document, "dpad-right");
    handle.flush();
    click_control(&document, "dpad-right");
    handle.flush();
    assert!(summary().contains("Orbital Live (#103)"), "after right x2: {}", summary());

    click_control(&document, "dpad-down");
    handle.flush();
    assert!(summary().contains("Spatial Audio (#203)"), "after down: {}", summary());

    click_control(&document, "dpad-left");
    handle.flush();
    click_control(&document, "dpad-up");
    handle.flush();
    assert!(summary().contains("Orbital Live (#103)"), "after LRU restore: {}", summary());

    // Open modal focus trap: Up stays trapped on #901, Gamepad Right moves to #902.
    click_control(&document, "action-toggle-modal");
    handle.flush();
    assert!(summary().contains("Play Now (#901)"), "modal open: {}", summary());
    assert!(summary().contains("Trap: ACTIVE"));

    click_control(&document, "dpad-up");
    handle.flush();
    assert!(summary().contains("Play Now (#901)"), "modal trapped on up: {}", summary());

    click_control(&document, "probe-gamepad-right");
    handle.flush();
    assert!(summary().contains("Close (#902)"), "gamepad right inside modal: {}", summary());

    // Tizen Back (10009) dismisses modal trap; webOS Back (461) normalizes cleanly.
    click_control(&document, "probe-tizen-back");
    handle.flush();
    assert!(summary().contains("Trap: OFF"));
    assert!(
        query_el(&document, "tv-key-probe")
            .text_content()
            .unwrap_or_default()
            .contains("Some(Back)")
    );

    click_control(&document, "probe-webos-back");
    handle.flush();
    assert!(
        query_el(&document, "tv-key-probe")
            .text_content()
            .unwrap_or_default()
            .contains("WebOs keyCode=461 -> Some(Back)")
    );

    drop(handle);
    assert_eq!(guard.mount.child_element_count(), 0);
}
