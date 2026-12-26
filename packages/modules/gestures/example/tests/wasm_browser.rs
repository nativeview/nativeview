//! Gesture Lab in headless Chrome (`wasm-bindgen-test` through `scripts/wasm-browser-test-runner.mjs`):
//! the real `WebGestureSystem` listeners receive DOM `PointerEvent`s and ctrl + `WheelEvent`s,
//! the shared engine recognizes, and the assertions read the DOM the app re-renders (CSS
//! `touch-action`, readout text). Deadlines (the double-tap window, the long press, the end of a
//! wheel pinch) run on the system's own timer, so the tests wait in real time. Every scenario
//! mounts its own copy at the same fixed position, so they run one after another in one test.

#![cfg(all(target_arch = "wasm32", feature = "web"))]

use nativeview_gestures_showcase::state::REORDER_PITCH;
use nativeview_gestures_showcase::web_mount::{WebGesturesShowcaseHandle, mount_gestures_showcase};
use wasm_bindgen::JsCast;
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

wasm_bindgen_test_configure!(run_in_browser);

struct Mounted {
    host: web_sys::Element,
    handle: Option<WebGesturesShowcaseHandle>,
}

impl Drop for Mounted {
    fn drop(&mut self) {
        drop(self.handle.take());
        self.host.remove();
    }
}

fn document() -> web_sys::Document {
    web_sys::window().and_then(|w| w.document()).expect("document")
}

async fn mount(id: &str) -> Mounted {
    let doc = document();
    let host = doc.create_element("div").expect("div");
    host.set_id(id);
    host.set_attribute("style", "position:fixed;left:0;top:0;width:1180px;height:900px;display:flex;flex-direction:column").expect("style");
    doc.body().expect("body").append_child(&host).expect("append");
    let handle = mount_gestures_showcase(id).expect("mount");
    handle.flush();
    // The first frame renders on the next animation frame.
    sleep(100).await;
    Mounted { host, handle: Some(handle) }
}

fn el(test_id: &str) -> web_sys::HtmlElement {
    document()
        .query_selector(&format!("[data-testid=\"{test_id}\"]"))
        .expect("selector")
        .unwrap_or_else(|| panic!("missing [data-testid={test_id}]"))
        .dyn_into()
        .expect("HtmlElement")
}

fn text(test_id: &str) -> String {
    el(test_id).text_content().unwrap_or_default()
}

fn center(test_id: &str) -> (f64, f64) {
    let r = el(test_id).get_bounding_client_rect();
    (r.left() + r.width() / 2.0, r.top() + r.height() / 2.0)
}

async fn sleep(ms: i32) {
    let promise = js_sys::Promise::new(&mut |resolve, _| {
        web_sys::window()
            .expect("window")
            .set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, ms)
            .expect("setTimeout");
    });
    let _ = wasm_bindgen_futures::JsFuture::from(promise).await;
}

/// Dispatches a `pointer{kind}` from contact `id` at client `(x, y)`: downs go to the element
/// under the point, moves and ups to the document (where the system reads them).
fn pointer(kind: &str, id: i32, ty: &str, (x, y): (f64, f64)) {
    let init = web_sys::PointerEventInit::new();
    init.set_bubbles(true);
    init.set_cancelable(true);
    init.set_pointer_id(id);
    init.set_pointer_type(ty);
    init.set_is_primary(id == 1);
    init.set_client_x(x as i32);
    init.set_client_y(y as i32);
    init.set_button(if kind == "move" { -1 } else { 0 });
    init.set_buttons(u16::from(kind != "up"));
    let ev = web_sys::PointerEvent::new_with_event_init_dict(&format!("pointer{kind}"), &init).expect("PointerEvent");
    let doc = document();
    let target: web_sys::EventTarget = if kind == "down" {
        doc.element_from_point(x as f32, y as f32).expect("element under the point").into()
    } else {
        doc.into()
    };
    let _ = target.dispatch_event(&ev);
}

/// A drag of contact `id` from `from` by `(dx, dy)` in `steps` moves `step_ms` apart.
async fn drag(id: i32, ty: &str, from: (f64, f64), (dx, dy): (f64, f64), steps: u32, step_ms: i32) -> (f64, f64) {
    let mut at = from;
    for s in 1..=steps {
        let t = f64::from(s) / f64::from(steps);
        at = (from.0 + dx * t, from.1 + dy * t);
        pointer("move", id, ty, at);
        sleep(step_ms).await;
    }
    at
}

fn ctrl_wheel(at: (f64, f64), delta_y: f64) -> bool {
    let init = web_sys::WheelEventInit::new();
    init.set_bubbles(true);
    init.set_cancelable(true);
    init.set_ctrl_key(true);
    init.set_delta_y(delta_y);
    init.set_client_x(at.0 as i32);
    init.set_client_y(at.1 as i32);
    let ev = web_sys::WheelEvent::new_with_event_init_dict("wheel", &init).expect("WheelEvent");
    let target = document().element_from_point(at.0 as f32, at.1 as f32).expect("element under the point");
    let _ = target.dispatch_event(&ev);
    ev.default_prevented()
}

fn touch_action(test_id: &str) -> String {
    web_sys::window()
        .and_then(|w| w.get_computed_style(&el(test_id)).ok().flatten())
        .and_then(|s| s.get_property_value("touch-action").ok())
        .unwrap_or_default()
}

/// `scale 1.50× · angle 30° · offset 20, 10` → `[1.5, 30, 20, 10]`.
fn readout() -> Vec<f64> {
    text("transform-readout")
        .split(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-'))
        .filter_map(|t| t.parse().ok())
        .collect()
}

async fn gesture_nodes_get_the_touch_action_their_gestures_need() {
    let _m = mount("gestures-touch-action").await;
    assert_eq!(touch_action("transform-stage"), "none");
    assert_eq!(touch_action("swipe-card-0"), "pan-y");
    assert_eq!(touch_action("reorder-row-0"), "none");
    assert_eq!(touch_action("lab-pad"), "none");
    assert_eq!(touch_action("lab-edge-strip"), "none");
    assert_eq!(touch_action("panel-transform"), "auto", "nodes without gestures keep the default");
    assert_eq!(text("reorder-order"), "Inbox · Today · Upcoming · Projects · Archive");
}

async fn mouse_drag_pans_and_ctrl_wheel_pinches_the_canvas() {
    let m = mount("gestures-canvas").await;
    let c = center("transform-stage");
    pointer("down", 1, "mouse", c);
    let end = drag(1, "mouse", c, (60.0, 30.0), 6, 16).await;
    pointer("up", 1, "mouse", end);
    m.handle.as_ref().expect("handle").flush();
    assert_eq!(text("transform-readout"), "scale 1.00× · angle 0° · offset 60, 30");

    // Chrome reports a trackpad pinch as ctrl + wheel; the system prevents the page zoom.
    for _ in 0..4 {
        assert!(ctrl_wheel(c, -10.0), "ctrl + wheel over a pinch node is prevented");
        sleep(16).await;
    }
    sleep(250).await;
    let n = readout();
    assert!((n[0] - (0.1f64).exp().powi(4)).abs() < 0.03, "scale {n:?}");
    assert!(text("lab-log-title").starts_with("Gesture log"));
    assert!((0..8).any(|i| text(&format!("lab-log-row-{i}")).starts_with("Canvas · Pinch · End")), "the wheel stream ended on the timer");
}

/// The browser asks to drag an image inside `test_id`; returns whether the gestures refused.
fn browser_drag_is_prevented(test_id: &str, draggable: Option<&str>) -> bool {
    let image = document().create_element("img").expect("img");
    if let Some(value) = draggable {
        image.set_attribute("draggable", value).expect("draggable");
    }
    el(test_id).append_child(&image).expect("append");
    let init = web_sys::EventInit::new();
    init.set_bubbles(true);
    init.set_cancelable(true);
    let ev = web_sys::Event::new_with_event_init_dict("dragstart", &init).expect("Event");
    let _ = image.dispatch_event(&ev);
    image.remove();
    ev.default_prevented()
}

async fn the_browser_does_not_drag_images_away_from_a_gesture() {
    let _m = mount("gestures-image-drag").await;
    assert!(browser_drag_is_prevented("transform-stage", None), "a pan follows the mouse");
    assert!(browser_drag_is_prevented("swipe-card-1", None), "so does a swipe");
    assert!(!browser_drag_is_prevented("transform-stage", Some("true")), "the app wants this drag");
    assert!(!browser_drag_is_prevented("panel-transform", None), "no gesture, no change");
}

async fn single_tap_waits_for_the_double_tap_window_and_double_tap_resets() {
    let _m = mount("gestures-taps").await;
    let c = center("transform-stage");
    pointer("down", 1, "mouse", c);
    let end = drag(1, "mouse", c, (40.0, 0.0), 4, 16).await;
    pointer("up", 1, "mouse", end);
    sleep(50).await;
    pointer("down", 2, "touch", c);
    pointer("up", 2, "touch", c);
    sleep(30).await;
    assert_eq!(text("transform-taps"), "taps 0 · double taps 0 · HUD shown", "the tap waits for the window");
    sleep(450).await;
    assert_eq!(text("transform-taps"), "taps 1 · double taps 0 · HUD hidden");
    for _ in 0..2 {
        pointer("down", 2, "touch", c);
        sleep(30).await;
        pointer("up", 2, "touch", c);
        sleep(60).await;
    }
    sleep(450).await;
    assert_eq!(text("transform-taps"), "taps 1 · double taps 1 · HUD hidden");
    assert_eq!(text("transform-readout"), "scale 1.00× · angle 0° · offset 0, 0");
}

async fn horizontal_drag_dismisses_a_card_and_reset_restores_the_list() {
    let _m = mount("gestures-swipe").await;
    let c = center("swipe-card-1");
    pointer("down", 1, "touch", c);
    let end = drag(1, "touch", c, (-160.0, 2.0), 20, 16).await;
    sleep(150).await;
    pointer("up", 1, "touch", end);
    sleep(30).await;
    assert_eq!(text("swipe-status"), "5 of 6 cards · last dismissed: Design review ← left");
    assert_eq!(
        web_sys::window()
            .and_then(|w| w.get_computed_style(&el("swipe-card-1")).ok().flatten())
            .and_then(|s| s.get_property_value("display").ok())
            .unwrap_or_default(),
        "none"
    );

    // A vertical drag fails the card's pan.
    let d = center("swipe-card-2");
    pointer("down", 1, "touch", d);
    let end = drag(1, "touch", d, (1.0, -80.0), 8, 16).await;
    pointer("up", 1, "touch", end);
    sleep(30).await;
    assert!(text("swipe-status").starts_with("5 of 6 cards"));
    assert!((0..8).any(|i| text(&format!("lab-log-row-{i}")).starts_with("Swipe · Pan · Failed")));

    el("swipe-reset").click();
    sleep(30).await;
    assert_eq!(text("swipe-status"), "6 of 6 cards · last dismissed: none yet");
}

async fn long_press_lifts_a_row_and_the_same_pointer_reorders_it() {
    let _m = mount("gestures-reorder").await;
    let p = center("reorder-row-0");
    pointer("down", 1, "touch", p);
    sleep(450).await;
    assert_eq!(text("reorder-status"), "lifted Inbox · moves 0", "the long press activated on the timer");
    let init = web_sys::EventInit::new();
    init.set_bubbles(true);
    init.set_cancelable(true);
    let menu = web_sys::Event::new_with_event_init_dict("contextmenu", &init).expect("Event");
    let _ = el("reorder-row-0").dispatch_event(&menu);
    assert!(menu.default_prevented(), "the browser's long-press menu stays closed");
    let end = drag(1, "touch", p, (0.0, 2.0 * f64::from(REORDER_PITCH) + 6.0), 10, 16).await;
    pointer("up", 1, "touch", end);
    sleep(30).await;
    assert_eq!(text("reorder-order"), "Today · Upcoming · Inbox · Projects · Archive");
    assert_eq!(text("reorder-status"), "idle · moves 1");
}

async fn manual_pad_and_edge_strip_report_into_the_log() {
    let _m = mount("gestures-lab").await;
    let p = center("lab-pad");
    pointer("down", 1, "mouse", p);
    let end = drag(1, "mouse", p, (80.0, 0.0), 8, 16).await;
    assert!(text("lab-pad-status").starts_with("Active · 1 contact · 100%"), "{}", text("lab-pad-status"));
    pointer("up", 1, "mouse", end);
    sleep(30).await;
    assert!(text("lab-pad-status").ends_with("activated ×1"), "{}", text("lab-pad-status"));

    let strip = el("lab-edge-strip").get_bounding_client_rect();
    let start = (strip.left() + 4.0, 420.0);
    pointer("down", 1, "touch", start);
    let end = drag(1, "touch", start, (110.0, 3.0), 8, 16).await;
    pointer("up", 1, "touch", end);
    sleep(30).await;
    assert_eq!(text("lab-edge-status"), "Left-edge swipe: recognized ×1");
    assert!(text("lab-log-row-0").starts_with("Lab · EdgeSwipe · End"), "{}", text("lab-log-row-0"));
}

#[wasm_bindgen_test]
async fn every_panel_recognizes_dom_input() {
    gesture_nodes_get_the_touch_action_their_gestures_need().await;
    mouse_drag_pans_and_ctrl_wheel_pinches_the_canvas().await;
    the_browser_does_not_drag_images_away_from_a_gesture().await;
    single_tap_waits_for_the_double_tap_window_and_double_tap_resets().await;
    horizontal_drag_dismisses_a_card_and_reset_restores_the_list().await;
    long_press_lifts_a_row_and_the_same_pointer_reorders_it().await;
    manual_pad_and_edge_strip_report_into_the_log().await;
}
