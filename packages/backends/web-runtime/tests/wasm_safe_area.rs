//! Live headless-Chrome `wasm32` integration tests for `SafeAreaInsetGuard`:
//! - installs before `run_boot_pump` so Frame 1 renders with live browser safe-area insets
//!   (no Frame-1 `ZERO` -> Frame-2 reflow, and `frame_id == FrameId(1)`)
//! - propagates inset updates on `orientationchange` and `resize`
//! - removes the hidden DOM probe element cleanly on drop (`remove_active_shell`)
//!
//! Run in headless Google Chrome via:
//! `CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="node scripts/wasm-browser-test-runner.mjs" cargo test -p nativeview-backend-web-runtime --target wasm32-unknown-unknown --test wasm_safe_area`

#![cfg(target_arch = "wasm32")]

use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::{FrameId, SurfaceId};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_web_runtime::{
    remove_active_shell, start_surface_app_with_mode, MountMode, SurfaceRuntimeHooks,
    WebAppSession,
};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::register_core_tables;
use nativeview_view::{use_safe_area_insets, SafeArea, Text};
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

wasm_bindgen_test_configure!(run_in_browser);

fn setup_dom_fixture(mount_id: &str, style_id: &str, css: &str) -> (web_sys::Window, web_sys::Element, web_sys::Element) {
    register_core_tables();
    let window = web_sys::window().expect("window");
    let doc = window.document().expect("document");
    let body = doc.body().expect("body");
    for id in [mount_id, style_id] {
        if let Some(el) = doc.get_element_by_id(id) {
            el.remove();
        }
    }
    let style = doc.create_element("style").expect("create style");
    style.set_id(style_id);
    style.set_text_content(Some(css));
    body.append_child(&style).expect("append style");

    let root = doc.create_element("div").expect("create root");
    root.set_id(mount_id);
    body.append_child(&root).expect("append root");
    (window, root, style)
}

fn probe_css(top: f32, right: f32, bottom: f32, left: f32) -> String {
    format!(
        "[data-nv-safe-area-probe=\"1\"] {{\
            padding-top: {top}px !important;\
            padding-right: {right}px !important;\
            padding-bottom: {bottom}px !important;\
            padding-left: {left}px !important;\
        }}"
    )
}

#[wasm_bindgen_test]
fn safe_area_guard_seeds_frame_1_propagates_updates_and_cleans_up_on_drop() {
    let mount_id = "nv-wasm-safe-area-root";
    let style_id = "nv-wasm-safe-area-style";
    let (window, root, style) =
        setup_dom_fixture(mount_id, style_id, &probe_css(59.0, 12.0, 34.0, 8.0));
    let doc = window.document().expect("document");

    let boot_checked = Rc::new(Cell::new(false));
    let boot_checked_hook = Rc::clone(&boot_checked);
    let root_for_hook = root.clone();

    let sid = SurfaceId::from_raw_or_null(9101);
    let hooks = SurfaceRuntimeHooks {
        on_boot_ready: Some(Box::new(move |session, win, _hydrate| {
            // Frame 1 MUST already reflect probed insets without an extra pre-boot frame.
            assert_eq!(
                session.frame_id(),
                FrameId(1),
                "SafeAreaInsetGuard pre-boot seeding must not trigger an extra frame before Frame 1"
            );
            let readout = root_for_hook
                .query_selector("[data-testid=\"sa-readout\"]")
                .expect("query readout")
                .expect("readout mounted on Frame 1");
            assert_eq!(
                readout.text_content().as_deref(),
                Some("59:12:34:8"),
                "Frame 1 must render with live probed SafeAreaInsets, not ZERO"
            );
            let sa_el = root_for_hook
                .query_selector("[data-testid=\"sa-box\"]")
                .expect("query sa-box")
                .expect("SafeArea mounted on Frame 1");
            let sa_computed = win
                .get_computed_style(&sa_el)
                .expect("computed style")
                .expect("style decl");
            assert_eq!(
                sa_computed.get_property_value("padding-top").as_deref(),
                Ok("71px"),
                "SafeArea Frame 1 top padding must combine safe 59px + caller 12px"
            );
            assert_eq!(
                sa_computed.get_property_value("padding-bottom").as_deref(),
                Ok("46px"),
                "SafeArea Frame 1 bottom padding must combine safe 34px + caller 12px"
            );
            boot_checked_hook.set(true);
            Ok(())
        })),
        ..SurfaceRuntimeHooks::default()
    };

    let _ctrl = start_surface_app_with_mode(
        "safe-area-test",
        sid,
        mount_id,
        None,
        false,
        MountMode::Embedded {
            snapshot_key: None,
            reset: true,
        },
        move |surface_id, backend, vp| {
            WebAppSession::new_reactive(
                surface_id,
                ReactiveRuntimeApp::from_view(surface_id, || {
                    (
                        Text(|| {
                            let s = use_safe_area_insets();
                            format!("{}:{}:{}:{}", s.top, s.right, s.bottom, s.left)
                        })
                        .test_id("sa-readout"),
                        SafeArea::new()
                            .test_id("sa-box")
                            .nv_style(TypedStyle::new().padding(12.0))
                            .child(Text("content")),
                    )
                }),
                |_| {},
                backend,
                vp,
            )
        },
        hooks,
    )
    .expect("start_surface_app_with_mode");

    assert!(boot_checked.get(), "on_boot_ready hook must execute");

    let probe = doc
        .query_selector("[data-nv-safe-area-probe=\"1\"]")
        .expect("query probe")
        .expect("SafeAreaInsetGuard probe element must be mounted");
    assert_eq!(probe.get_attribute("aria-hidden").as_deref(), Some("true"));

    // Simulate landscape rotation via `orientationchange`.
    style.set_text_content(Some(&probe_css(0.0, 59.0, 21.0, 59.0)));
    let orient_ev = web_sys::Event::new("orientationchange").expect("orientationchange event");
    let win = web_sys::window().expect("window");
    win.dispatch_event(&orient_ev)
        .expect("dispatch orientationchange");
    let readout = root
        .query_selector("[data-testid=\"sa-readout\"]")
        .expect("query readout")
        .expect("readout");
    assert_eq!(readout.text_content().as_deref(), Some("0:59:21:59"));

    // Simulate portrait inset change via `resize`.
    style.set_text_content(Some(&probe_css(47.0, 0.0, 34.0, 0.0)));
    let resize_ev = web_sys::Event::new("resize").expect("resize event");
    win.dispatch_event(&resize_ev).expect("dispatch resize");
    assert_eq!(readout.text_content().as_deref(), Some("47:0:34:0"));

    // Simulate collapsing back to desktop/zero insets via `resize`.
    style.set_text_content(Some(&probe_css(0.0, 0.0, 0.0, 0.0)));
    let resize_zero = web_sys::Event::new("resize").expect("resize event");
    win.dispatch_event(&resize_zero).expect("dispatch resize");
    assert_eq!(readout.text_content().as_deref(), Some("0:0:0:0"));

    // Dropping the active shell must remove the probe element and detach listeners cleanly.
    remove_active_shell(sid);
    assert!(
        doc.query_selector("[data-nv-safe-area-probe=\"1\"]")
            .expect("query probe after drop")
            .is_none(),
        "SafeAreaInsetGuard must remove its DOM probe element on drop"
    );

    // Subsequent resize event after teardown must be a harmless no-op.
    style.set_text_content(Some(&probe_css(59.0, 0.0, 34.0, 0.0)));
    let resize_after = web_sys::Event::new("resize").expect("resize event");
    win.dispatch_event(&resize_after)
        .expect("dispatch resize after teardown");

    style.remove();
    root.remove();
}
