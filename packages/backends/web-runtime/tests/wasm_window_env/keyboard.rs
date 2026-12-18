//! Soft-keyboard occlusion reaches the `KeyboardInsets` trait of a live surface through the
//! window-environment source, for both keyboard tiers (VirtualKeyboard API `geometrychange`, and
//! `visualViewport`), and the focused field is scrolled above an overlaying keyboard.

use nativeview_abi::SurfaceId;
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_web_runtime::{
    remove_active_shell, start_surface_app_with_mode, MountMode, SurfaceRuntimeHooks,
    WebAppSession, WebSurfaceController,
};
use nativeview_abi::keyboard::{effective_bottom_inset, KeyboardInsets, KeyboardMode};
use nativeview_backend_web_runtime::wasm::window_env::keyboard::KEYBOARD_REVEAL_MARGIN_PX;
use nativeview_tables::tables::register_core_tables;
use nativeview_view::{use_safe_area_insets, Text};
use nativeview_interop::traits::use_trait;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_test::wasm_bindgen_test;

/// Shadows `target[key]` with an own value property (`None` restores the prototype getter) and
/// dispatches `event` on `target`.
fn fake_prop(target: &JsValue, key: &str, value: Option<JsValue>, event: &str) {
    let key = JsValue::from_str(key);
    match value {
        Some(v) => {
            let desc = js_sys::Object::new();
            js_sys::Reflect::set(&desc, &JsValue::from_str("value"), &v).unwrap();
            js_sys::Reflect::set(&desc, &JsValue::from_str("configurable"), &JsValue::TRUE).unwrap();
            js_sys::Object::define_property(target.unchecked_ref::<js_sys::Object>(), &key, &desc);
        }
        None => {
            js_sys::Reflect::delete_property(target.unchecked_ref::<js_sys::Object>(), &key).unwrap();
        }
    }
    target.unchecked_ref::<web_sys::EventTarget>().dispatch_event(&web_sys::Event::new(event).unwrap()).unwrap();
}

fn fake_visual_height(vv: &web_sys::VisualViewport, height: Option<f64>) {
    fake_prop(vv.as_ref(), "height", height.map(JsValue::from_f64), "resize");
}

fn virtual_keyboard() -> JsValue {
    let nav = web_sys::window().unwrap().navigator();
    let vk = js_sys::Reflect::get(&nav, &JsValue::from_str("virtualKeyboard")).unwrap();
    assert!(vk.is_object(), "headless Chrome exposes navigator.virtualKeyboard");
    vk
}

/// Reports a keyboard rectangle through `navigator.virtualKeyboard` (`None`: closed).
fn fake_keyboard_rect(vk: &JsValue, rect: Option<(f64, f64, f64, f64)>) {
    let (x, y, w, h) = rect.unwrap_or_default();
    let dom = web_sys::DomRect::new_with_x_and_y_and_width_and_height(x, y, w, h).unwrap();
    fake_prop(vk, "boundingRect", Some(dom.into()), "geometrychange");
}

fn overlays_content(vk: &JsValue) -> bool {
    js_sys::Reflect::get(vk, &JsValue::from_str("overlaysContent")).unwrap().as_bool().unwrap()
}

fn mount(mount_id: &str, sid: SurfaceId) -> (web_sys::Element, WebSurfaceController) {
    register_core_tables();
    let doc = web_sys::window().unwrap().document().unwrap();
    if let Some(el) = doc.get_element_by_id(mount_id) {
        el.remove();
    }
    let root = doc.create_element("div").unwrap();
    root.set_id(mount_id);
    doc.body().unwrap().append_child(&root).unwrap();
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
    (root, ctrl)
}

fn layout_height() -> f64 {
    let h = web_sys::window().unwrap().inner_height().unwrap().as_f64().unwrap();
    assert!(h > 400.0, "test viewport too small: {h}");
    h
}

#[wasm_bindgen_test]
fn virtual_keyboard_tier_reports_geometrychange_rects_and_yields_to_resize_mode() {
    let vk = virtual_keyboard();
    let (root, ctrl) = mount("nv-wasm-window-env-vk-root", SurfaceId::from_raw_or_null(9111));
    let readout = root.query_selector("[data-testid=\"kb-readout\"]").unwrap().expect("readout");
    let width = web_sys::window().unwrap().inner_width().unwrap().as_f64().unwrap();
    let layout = layout_height();

    // Auto on Chromium: the API overlays the keyboard and reports its rectangle.
    assert_eq!(ctrl.keyboard_tier(), "virtual-keyboard");
    assert!(overlays_content(&vk));
    assert_eq!(readout.text_content().as_deref(), Some("false:0:false:0"));
    fake_keyboard_rect(&vk, Some((0.0, layout - 280.0, width, 280.0)));
    assert_eq!(readout.text_content().as_deref(), Some("true:280:false:280"));
    assert!(ctrl.keyboard_visible() && !ctrl.keyboard_os_resize());
    // A floating keyboard (narrower than the page) covers no bottom band.
    fake_keyboard_rect(&vk, Some((20.0, 100.0, width * 0.6, 260.0)));
    assert_eq!(readout.text_content().as_deref(), Some("false:0:false:0"));
    fake_keyboard_rect(&vk, Some((0.0, layout - 300.0, width, 300.0)));
    assert_eq!(readout.text_content().as_deref(), Some("true:300:false:300"));
    fake_keyboard_rect(&vk, None);
    assert_eq!(readout.text_content().as_deref(), Some("false:0:false:0"));

    // Resize mode turns the API off and reads `visualViewport` instead; rects are ignored.
    ctrl.set_keyboard_mode(KeyboardMode::Resize);
    assert_eq!(ctrl.keyboard_tier(), "visual-viewport");
    assert!(!overlays_content(&vk));
    fake_keyboard_rect(&vk, Some((0.0, layout - 300.0, width, 300.0)));
    assert_eq!(readout.text_content().as_deref(), Some("false:0:false:0"));
    let vv = web_sys::window().unwrap().visual_viewport().unwrap();
    fake_visual_height(&vv, Some(layout - 260.0));
    assert_eq!(readout.text_content().as_deref(), Some("true:260:false:260"));
    fake_visual_height(&vv, None);
    assert_eq!(readout.text_content().as_deref(), Some("false:0:false:0"));

    // Back to auto.
    ctrl.set_keyboard_mode(KeyboardMode::Auto);
    assert_eq!(ctrl.keyboard_tier(), "virtual-keyboard");
    assert!(overlays_content(&vk));
    fake_keyboard_rect(&vk, None);
    fake_prop(&vk, "boundingRect", None, "geometrychange");
    remove_active_shell(SurfaceId::from_raw_or_null(9111));
    root.remove();
}

#[wasm_bindgen_test]
fn focused_field_is_scrolled_above_an_overlaying_keyboard() {
    let vk = virtual_keyboard();
    let window = web_sys::window().unwrap();
    let doc = window.document().unwrap();
    let (root, ctrl) = mount("nv-wasm-window-env-reveal-root", SurfaceId::from_raw_or_null(9112));
    let width = window.inner_width().unwrap().as_f64().unwrap();
    let layout = layout_height();

    let scroller = doc.create_element("div").unwrap().dyn_into::<web_sys::HtmlElement>().unwrap();
    scroller.set_attribute("style", "position:fixed;top:0;left:0;width:300px;height:100dvh;overflow-y:auto;z-index:9").unwrap();
    scroller.set_inner_html("<div style=\"height:2000px\"></div><input id=\"nv-reveal-field\" style=\"display:block;height:30px\"><div style=\"height:2000px\"></div>");
    doc.body().unwrap().append_child(&scroller).unwrap();
    let field = doc.get_element_by_id("nv-reveal-field").unwrap().dyn_into::<web_sys::HtmlElement>().unwrap();
    field.focus().unwrap();
    // Park the field 60px above the layout bottom: the keyboard will cover it.
    let place = |bottom_gap: f64| {
        let top = field.get_bounding_client_rect().top();
        scroller.scroll_by_with_x_and_y(0.0, top - (layout - bottom_gap - 30.0));
    };
    place(60.0);
    assert!((field.get_bounding_client_rect().bottom() - (layout - 60.0)).abs() < 1.0);

    fake_keyboard_rect(&vk, Some((0.0, layout - 300.0, width, 300.0)));
    assert!(ctrl.keyboard_visible());
    let limit = layout - 300.0 - f64::from(KEYBOARD_REVEAL_MARGIN_PX);
    let bottom = field.get_bounding_client_rect().bottom();
    assert!((bottom - limit).abs() < 1.0, "field bottom {bottom}, keyboard limit {limit}");

    // Moving focus within the open keyboard reveals the new field too (`focusin`).
    let other = doc.create_element("textarea").unwrap().dyn_into::<web_sys::HtmlElement>().unwrap();
    other.set_attribute("style", "display:block;height:40px").unwrap();
    scroller.insert_before(&other, scroller.last_child().as_ref()).unwrap();
    scroller.set_scroll_top(0);
    other.focus().unwrap();
    let other_bottom = other.get_bounding_client_rect().bottom();
    assert!(other_bottom <= limit + 1.0, "textarea bottom {other_bottom}, keyboard limit {limit}");

    // A field already above the keyboard stays put; a closed keyboard reveals nothing.
    field.focus().unwrap();
    place(400.0);
    let before = scroller.scroll_top();
    fake_keyboard_rect(&vk, Some((0.0, layout - 310.0, width, 310.0)));
    assert_eq!(scroller.scroll_top(), before);
    fake_keyboard_rect(&vk, None);
    place(60.0);
    let parked = scroller.scroll_top();
    doc.dispatch_event(&web_sys::Event::new("focusin").unwrap()).unwrap();
    assert_eq!(scroller.scroll_top(), parked, "no keyboard, no reveal");

    fake_prop(&vk, "boundingRect", None, "geometrychange");
    scroller.remove();
    remove_active_shell(SurfaceId::from_raw_or_null(9112));
    root.remove();
}
