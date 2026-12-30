//! Live headless-Chrome tour of the `Presence`, shared element, and drag / `Timeline` cards
//! through real DOM clicks and pointer events, with `requestAnimationFrame` counted from before
//! the mount: every animation runs as CSS / WAAPI (`[INV:motion-web-zero-raf]`).

use wasm_bindgen::JsCast;
use wasm_bindgen_test::wasm_bindgen_test;

fn eval(js: &str) -> wasm_bindgen::JsValue {
    js_sys::eval(js).unwrap_or_else(|e| panic!("{js}: {e:?}"))
}

fn num(js: &str) -> f64 {
    eval(js).as_f64().unwrap_or_else(|| panic!("{js}: not a number"))
}

fn truthy(js: &str) -> bool {
    eval(js).is_truthy()
}

fn q(id: &str) -> String {
    format!("document.querySelector('[data-testid=\"{id}\"]')")
}

fn el(id: &str) -> web_sys::HtmlElement {
    web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.query_selector(&format!("[data-testid=\"{id}\"]")).ok().flatten())
        .unwrap_or_else(|| panic!("{id} in the DOM"))
        .dyn_into()
        .expect("HtmlElement")
}

fn exists(id: &str) -> bool {
    truthy(&q(id))
}

/// `[left, top, width, height]` of `id`'s border box.
fn rect(id: &str) -> [f64; 4] {
    let r = el(id).get_bounding_client_rect();
    [r.left(), r.top(), r.width(), r.height()]
}

fn center(r: [f64; 4]) -> (f64, f64) {
    (r[0] + r[2] / 2.0, r[1] + r[3] / 2.0)
}

async fn sleep(ms: i32) {
    let promise = js_sys::Promise::new(&mut |resolve, _| {
        let _ = web_sys::window().expect("window").set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, ms);
    });
    let _ = wasm_bindgen_futures::JsFuture::from(promise).await;
}

/// Running (not finished) animations on `id` and its descendants.
fn running(id: &str) -> f64 {
    num(&format!(
        "{}.getAnimations({{subtree: true}}).filter(a => a.playState === 'running').length",
        q(id)
    ))
}

fn assert_zero_raf(at: &str) {
    assert_eq!(num("window.__nvRaf"), 0.0, "[INV:motion-web-zero-raf] at {at}");
}

fn pointer(kind: &str, (x, y): (f64, f64)) {
    let init = web_sys::PointerEventInit::new();
    init.set_bubbles(true);
    init.set_cancelable(true);
    init.set_pointer_id(1);
    init.set_pointer_type("touch");
    init.set_is_primary(true);
    init.set_client_x(x as i32);
    init.set_client_y(y as i32);
    init.set_button(if kind == "move" { -1 } else { 0 });
    init.set_buttons(u16::from(kind != "up"));
    let ev = web_sys::PointerEvent::new_with_event_init_dict(&format!("pointer{kind}"), &init).expect("PointerEvent");
    let doc = web_sys::window().and_then(|w| w.document()).expect("document");
    let target: web_sys::EventTarget = if kind == "down" {
        doc.element_from_point(x as f32, y as f32).expect("element under the point").into()
    } else {
        doc.into()
    };
    let _ = target.dispatch_event(&ev);
}

/// The knob's painted offset from the track start.
fn knob_offset() -> f64 {
    rect("drag-knob")[0] - rect("drag-track")[0]
}

#[wasm_bindgen_test]
async fn presence_shared_elements_drag_and_timeline_run_live_without_raf() {
    eval(
        "window.__nvRaf = 0; window.__nvRafOriginal = window.requestAnimationFrame;\
         const raf = window.__nvRafOriginal.bind(window);\
         window.requestAnimationFrame = (cb) => { window.__nvRaf++; return raf(cb); };",
    );
    let doc = web_sys::window().and_then(|w| w.document()).expect("document");
    let mount = doc.create_element("div").expect("div");
    mount.set_id("motion-cards-root");
    mount.set_attribute("style", "width: 720px; height: 100vh").expect("style");
    doc.body().expect("body").append_child(&mount).expect("append");
    let handle = nativeview_motion_showcase::web_mount::mount_motion_showcase("motion-cards-root").expect("mount");
    let click = |id: &str| {
        el(id).click();
        handle.flush();
    };
    let reveal = |id: &str| eval(&format!("{}.scrollIntoView({{block: 'center'}})", q(id)));

    // Presence: hiding the panel keeps it mounted while its WAAPI exit runs, then removes it.
    reveal("presence-card");
    sleep(400).await;
    click("presence-toggle");
    assert!(exists("presence-panel") && exists("presence-placeholder"), "Sync: exit and entry together");
    assert!(running("presence-panel-slot") > 0.0, "exit / entry animations run");
    // Showing it again mid-exit keeps the same element.
    sleep(80).await;
    let panel = el("presence-panel");
    click("presence-toggle");
    sleep(700).await;
    handle.flush();
    assert!(el("presence-panel").is_same_node(Some(&panel)), "re-entry keeps the exiting element");
    assert!(!exists("presence-placeholder"), "the placeholder exited");
    // Wait: the placeholder enters only after the panel's exit finished.
    click("presence-mode-wait");
    sleep(400).await;
    click("presence-toggle");
    assert!(exists("presence-panel") && !exists("presence-placeholder"));
    sleep(700).await;
    handle.flush();
    assert!(!exists("presence-panel") && exists("presence-placeholder"), "entry after the exit");
    click("presence-toggle");
    click("presence-mode-sync");
    assert_zero_raf("presence");

    // Shared element: the detail starts on the clipped tile in the top layer (no flash at its
    // destination), then lands in its slot and leaves the top layer.
    reveal("shared-card");
    sleep(300).await;
    let tile = rect("shared-tile-1");
    click("shared-tile-1");
    let detail = el("shared-detail");
    assert!(detail.matches(":popover-open").unwrap_or(false), "lifted into the top layer on frame 0");
    let first = rect("shared-detail");
    let (fx, fy) = center(first);
    let (tx, ty) = center(tile);
    assert!((fx - tx).abs() < 2.0 && (fy - ty).abs() < 2.0, "frame 0 sits on the tile: {first:?} vs {tile:?}");
    sleep(900).await;
    handle.flush();
    assert!(!detail.matches(":popover-open").unwrap_or(true), "restored after the flight");
    let (sx, sy) = center(rect("shared-detail-slot"));
    let (dx, dy) = center(rect("shared-detail"));
    assert!((dx - sx).abs() < 1.0 && (dy - sy).abs() < 1.0, "rests in its slot");
    click("shared-detail");
    sleep(900).await;
    handle.flush();
    assert!(!exists("shared-detail"));
    assert_zero_raf("shared element");

    // Tab pill (`SharedLayer::InPlace`): retargeted A -> B -> C, never lifted.
    let tabs: Vec<_> = (0..3).map(|i| center(rect(&format!("shared-tab-{i}"))).0).collect();
    click("shared-tab-1");
    sleep(60).await;
    click("shared-tab-2");
    let pill = el("shared-tab-pill");
    assert!(!pill.matches(":popover-open").unwrap_or(true), "in-place flights stay in the flow");
    let mid = center(rect("shared-tab-pill")).0;
    assert!(mid > tabs[0] + 2.0 && mid < tabs[2] - 2.0, "interrupted mid-flight: {mid} in {tabs:?}");
    sleep(900).await;
    assert!((center(rect("shared-tab-pill")).0 - tabs[2]).abs() < 1.0, "rests on C");
    // FLIP reorder: chips glide to their new places.
    let chip0 = rect("shared-chip-0")[0];
    click("shared-shuffle");
    assert!(running("shared-reorder") > 0.0, "reorder glides");
    sleep(900).await;
    assert!(rect("shared-chip-0")[0] > chip0, "chip A moved right");
    assert_zero_raf("tabs");

    // Timeline: Play drives every bar through WAAPI; Stop freezes them.
    reveal("drag-timeline-card");
    sleep(300).await;
    click("tl-play");
    assert!(running("tl-bars") > 0.0, "timeline animations run");
    sleep(150).await;
    let h0 = rect("tl-bar-0")[3];
    let h5 = rect("tl-bar-5")[3];
    assert!(h0 > h5 + 4.0, "the stagger leads with the first bar: {h0} vs {h5}");
    click("tl-stop");
    let frozen = rect("tl-bar-0")[3];
    sleep(200).await;
    assert!((rect("tl-bar-0")[3] - frozen).abs() < 0.5, "stopped bars hold");

    // Drag: a slow drag to +150 that pauses before lifting settles on the middle detent.
    let (kx, ky) = center(rect("drag-knob"));
    pointer("down", (kx, ky));
    for s in 1..=10 {
        pointer("move", (kx + 15.0 * f64::from(s), ky));
        sleep(16).await;
    }
    sleep(150).await;
    pointer("move", (kx + 150.0, ky));
    let during = knob_offset();
    assert!((during - 150.0).abs() < 3.0, "follows the finger: {during}");
    pointer("up", (kx + 150.0, ky));
    handle.flush();
    sleep(900).await;
    assert!((knob_offset() - 120.0).abs() < 1.5, "snapped to the middle detent: {}", knob_offset());
    assert_zero_raf("drag + timeline");

    reveal("sheet-handle");
    sleep(200).await;
    let (x, y) = center(rect("sheet-handle"));
    let summary = rect("sheet-panel")[1];
    pointer("down", (x, y));
    pointer("move", (x, y - 52.0));
    handle.flush();
    assert!((rect("sheet-panel")[1] - summary + 52.0).abs() < 2.0);
    pointer("up", (x, y - 52.0));
    handle.flush();
    sleep(700).await;
    assert!((rect("sheet-panel")[1] - summary + 68.0).abs() < 1.5);
    click("sheet-backdrop");
    sleep(700).await;
    let stage = rect("mc-sheet");
    assert!((rect("sheet-panel")[1] - stage[1] - stage[3]).abs() < 1.5);

    reveal("inbox-row-0");
    sleep(200).await;
    let row = rect("inbox-row-0");
    let (x, y) = center(row);
    pointer("down", (x, y));
    pointer("move", (x - 60.0, y));
    pointer("up", (x - 60.0, y));
    handle.flush();
    sleep(700).await;
    assert!((rect("inbox-row-0")[0] - row[0] + rect("inbox-action-0")[2]).abs() < 1.5);
    click("inbox-action-0");
    sleep(700).await;
    assert!((rect("inbox-row-0")[0] - row[0]).abs() < 1.5);

    reveal("photo-edge");
    sleep(200).await;
    let photo = rect("photo-image");
    let (x, y) = center(rect("photo-edge"));
    pointer("down", (x, y));
    let end = (x + photo[2] * 0.6, y);
    pointer("move", end);
    handle.flush();
    assert!(rect("photo-image")[2] < photo[2]);
    assert!(num(&format!("Number(getComputedStyle({}).opacity)", q("photo-dim"))) < 0.5);
    pointer("up", end);
    handle.flush();
    sleep(700).await;
    assert_eq!(el("mc-photo").get_attribute("aria-expanded").as_deref(), Some("false"));
    click("mc-photo");
    sleep(700).await;
    assert!((rect("photo-image")[0] - photo[0]).abs() < 1.0);
    assert_zero_raf("sheet, inbox, and photo");

    drop(handle);
    mount.remove();
    // Sibling browser tests see the real `requestAnimationFrame` again.
    eval("window.requestAnimationFrame = window.__nvRafOriginal; delete window.__nvRafOriginal;");
}
