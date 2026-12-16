//! `visualViewport` soft-keyboard occlusion reaches the `KeyboardInsets` trait of a live surface
//! through the window-environment source (no backend side channel, no manual bridge).

use nativeview_abi::SurfaceId;
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_web_runtime::{
    remove_active_shell, start_surface_app_with_mode, MountMode, SurfaceRuntimeHooks,
    WebAppSession,
};
use nativeview_tables::keyboard::{effective_bottom_inset, KeyboardInsets};
use nativeview_tables::tables::register_core_tables;
use nativeview_view::{use_safe_area_insets, Text};
use nativeview_interop::traits::use_trait;
use wasm_bindgen::JsValue;
use wasm_bindgen_test::wasm_bindgen_test;

/// Shadows `visualViewport.height` with an own property (`None` restores the real getter).
fn fake_visual_height(vv: &web_sys::VisualViewport, height: Option<f64>) {
    let key = JsValue::from_str("height");
    match height {
        Some(h) => {
            let desc = js_sys::Object::new();
            js_sys::Reflect::set(&desc, &JsValue::from_str("value"), &JsValue::from_f64(h)).unwrap();
            js_sys::Reflect::set(&desc, &JsValue::from_str("configurable"), &JsValue::TRUE).unwrap();
            js_sys::Object::define_property(vv.as_ref(), &key, &desc);
        }
        None => {
            js_sys::Reflect::delete_property(vv.as_ref(), &key).unwrap();
        }
    }
    vv.dispatch_event(&web_sys::Event::new("resize").unwrap()).unwrap();
}

#[wasm_bindgen_test]
fn visual_viewport_keyboard_reaches_the_trait_store_and_controller() {
    register_core_tables();
    let window = web_sys::window().unwrap();
    let doc = window.document().unwrap();
    let mount_id = "nv-wasm-window-env-keyboard-root";
    if let Some(el) = doc.get_element_by_id(mount_id) {
        el.remove();
    }
    let root = doc.create_element("div").unwrap();
    root.set_id(mount_id);
    doc.body().unwrap().append_child(&root).unwrap();

    let sid = SurfaceId::from_raw_or_null(9110);
    let ctrl = start_surface_app_with_mode(
        "window-env-keyboard",
        sid,
        mount_id,
        None,
        false,
        MountMode::Embedded { snapshot_key: None, reset: true },
        |surface_id, backend, vp| {
            WebAppSession::new_reactive(
                surface_id,
                ReactiveRuntimeApp::from_view(surface_id, || {
                    Text(|| {
                        let kb = use_trait::<KeyboardInsets>();
                        let eff = effective_bottom_inset(use_safe_area_insets().bottom, kb);
                        format!("{}:{}:{}:{eff}", kb.visible(), kb.height, kb.os_adjusts_resize())
                    })
                    .test_id("kb-readout")
                }),
                |_| {},
                backend,
                vp,
            )
        },
        SurfaceRuntimeHooks::default(),
    )
    .expect("mount");

    let readout = root.query_selector("[data-testid=\"kb-readout\"]").unwrap().expect("readout");
    assert_eq!(readout.text_content().as_deref(), Some("false:0:false:0"));
    assert!(!ctrl.keyboard_visible());

    let vv = window.visual_viewport().expect("visualViewport");
    let layout = window.inner_height().unwrap().as_f64().unwrap();
    assert!(layout > 400.0, "test viewport too small: {layout}");

    // Overlay keyboard covering 300px of the layout viewport.
    fake_visual_height(&vv, Some(layout - 300.0));
    assert_eq!(readout.text_content().as_deref(), Some("true:300:false:300"));
    assert!(ctrl.keyboard_visible());
    assert_eq!(ctrl.keyboard_inset_height(), 300.0);

    // Below the keyboard threshold (browser chrome): hidden again.
    fake_visual_height(&vv, Some(layout - 40.0));
    assert_eq!(readout.text_content().as_deref(), Some("false:0:false:0"));

    fake_visual_height(&vv, Some(layout - 250.0));
    assert_eq!(readout.text_content().as_deref(), Some("true:250:false:250"));

    // Suspended surfaces ignore viewport events and re-sample on resume.
    ctrl.set_suspended(true);
    fake_visual_height(&vv, None);
    assert_eq!(readout.text_content().as_deref(), Some("true:250:false:250"));
    ctrl.set_suspended(false);
    assert_eq!(readout.text_content().as_deref(), Some("false:0:false:0"));
    assert!(!ctrl.keyboard_visible());

    // After unmount, viewport events are harmless no-ops.
    remove_active_shell(sid);
    fake_visual_height(&vv, Some(layout - 300.0));
    fake_visual_height(&vv, None);
    root.remove();
}
