//! Live headless-Chrome check of the Web projection frame hooks: a reorder of `layout` boxes
//! paints the previous positions on the first frame and glides to the new ones, and a shared
//! element mounted inside an `overflow: hidden` box flies from the unmounted thumbnail in the
//! top layer (`:popover-open`), is restored on `animation.finished`, and no
//! `requestAnimationFrame` is ever requested.
//!
//! `CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="node scripts/wasm-browser-test-runner.mjs"
//!   cargo test -p nativeview-motion-web --target wasm32-unknown-unknown --test wasm_projection`

#![cfg(target_arch = "wasm32")]

use nativeview_abi::hash::HashMap;
use nativeview_abi::{Key64, NodeId};
use nativeview_backend_web::WebTableSystem;
use nativeview_motion::{write_layout_projection, LayoutAnimMode, LayoutProjection};
use nativeview_motion_web::MotionWebSystem;
use nativeview_store::{ChangeSet, NodeStore, Transaction};
use nativeview_tables::tables::register_core_tables;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

wasm_bindgen_test_configure!(run_in_browser);

async fn sleep_ms(ms: i32) {
    let promise = js_sys::Promise::new(&mut |resolve, _| {
        let _ = web_sys::window().expect("window").set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, ms);
    });
    let _ = JsFuture::from(promise).await;
}

fn eval(js: &str) -> wasm_bindgen::JsValue {
    js_sys::eval(js).expect("eval")
}

fn doc() -> web_sys::Document {
    web_sys::window().expect("window").document().expect("document")
}

fn div(style: &str) -> web_sys::Element {
    let el = doc().create_element("div").expect("div");
    el.set_attribute("style", style).expect("style");
    el
}

fn rect(el: &web_sys::Element) -> [f32; 4] {
    let r = el.get_bounding_client_rect();
    [r.left() as f32, r.top() as f32, r.width() as f32, r.height() as f32]
}

#[track_caller]
fn near(a: [f32; 4], b: [f32; 4], eps: f32) {
    assert!(a.iter().zip(b).all(|(x, y)| (x - y).abs() <= eps), "expected {b:?}, got {a:?}");
}

fn projection_animations(el: &web_sys::Element) -> u32 {
    let f: js_sys::Function = js_sys::Reflect::get(el, &"getAnimations".into()).expect("getAnimations").unchecked_into();
    let all: js_sys::Array = f.call0(el).expect("call").unchecked_into();
    all.iter().filter(|a| js_sys::Reflect::get(a, &"id".into()).ok().and_then(|v| v.as_string()).as_deref() == Some("nv-projection")).count() as u32
}

fn commit<R>(store: &mut NodeStore, f: impl FnOnce(&mut Transaction<'_>) -> R) -> (R, ChangeSet) {
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    let out = f(&mut tx);
    tx.commit_into(&mut changes);
    (out, changes)
}

fn install_raf_counter() {
    eval(
        "window.__nvRaf = 0; const raf = window.requestAnimationFrame.bind(window);\
         window.requestAnimationFrame = (cb) => { window.__nvRaf++; return raf(cb); };",
    );
}

#[wasm_bindgen_test]
async fn reorder_paints_old_positions_on_frame_zero_and_glides() {
    register_core_tables();
    install_raf_counter();
    let sys = MotionWebSystem::new();
    let row = div("position:absolute;left:0;top:0;display:flex;width:400px;height:100px");
    let a_el = div("width:120px;height:80px;flex:none;background:red");
    let b_el = div("width:60px;height:40px;flex:none;background:green");
    row.append_child(&a_el).expect("dom");
    row.append_child(&b_el).expect("dom");
    doc().body().expect("body").append_child(&row).expect("dom");

    let mut store = NodeStore::new();
    let ((a, b), c1) = commit(&mut store, |tx| {
        let (a, b) = (tx.create(), tx.create());
        tx.set_children(NodeId::ROOT, &[a, b]);
        for n in [a, b] {
            write_layout_projection(tx, n, Some(LayoutProjection::new(LayoutAnimMode::Bounds)));
        }
        (a, b)
    });
    let mut live: HashMap<NodeId, web_sys::Element> = HashMap::default();
    live.insert(a, a_el.clone());
    live.insert(b, b_el.clone());
    sys.before_live_commit(&store, &c1, &live);
    sys.after_live_commit(&store, &live);
    let (old_a, old_b) = (rect(&a_el), rect(&b_el));

    let ((), c2) = commit(&mut store, |tx| tx.set_children(NodeId::ROOT, &[b, a]));
    sys.before_live_commit(&store, &c2, &live);
    row.insert_before(&b_el, Some(&a_el)).expect("dom reorder");
    sys.after_live_commit(&store, &live);
    assert_eq!(projection_animations(&a_el), 1);
    near(rect(&a_el), old_a, 0.6);
    near(rect(&b_el), old_b, 0.6);
    sleep_ms(120).await;
    let mid = rect(&a_el);
    assert!(mid[0] > old_a[0] + 1.0 && mid[0] < 60.0 - 1.0, "gliding: {mid:?}");
    sleep_ms(1200).await;
    near(rect(&a_el), [60.0, old_a[1], 120.0, 80.0], 0.5);
    assert_eq!(projection_animations(&a_el), 0, "finished animations are gone");
    assert_eq!(eval("window.__nvRaf").as_f64(), Some(0.0), "[INV:motion-web-zero-raf]");
    row.remove();
}

#[wasm_bindgen_test]
async fn shared_element_flies_in_the_top_layer_and_is_restored() {
    register_core_tables();
    install_raf_counter();
    let sys = MotionWebSystem::new();
    let thumb_el = div("position:absolute;left:20px;top:20px;width:60px;height:60px;background:red");
    let clip_el = div("position:absolute;left:300px;top:200px;width:100px;height:100px;overflow:hidden");
    let body = doc().body().expect("body");
    body.append_child(&thumb_el).expect("dom");
    body.append_child(&clip_el).expect("dom");
    let spec = Some(LayoutProjection { layout_id: Key64::of("photo"), ..LayoutProjection::new(LayoutAnimMode::None) });

    let mut store = NodeStore::new();
    let (thumb, c1) = commit(&mut store, |tx| {
        let t = tx.create();
        tx.set_children(NodeId::ROOT, &[t]);
        write_layout_projection(tx, t, spec);
        t
    });
    let mut live: HashMap<NodeId, web_sys::Element> = HashMap::default();
    live.insert(thumb, thumb_el.clone());
    sys.before_live_commit(&store, &c1, &live);
    sys.after_live_commit(&store, &live);
    let from = rect(&thumb_el);

    let (hero, c2) = commit(&mut store, |tx| {
        tx.set_children(NodeId::ROOT, &[]);
        tx.remove(thumb);
        let h = tx.create();
        tx.set_children(NodeId::ROOT, &[h]);
        write_layout_projection(tx, h, spec);
        h
    });
    sys.before_live_commit(&store, &c2, &live);
    thumb_el.remove();
    live.remove(&thumb);
    let hero_el = div("width:160px;height:90px;background:red");
    clip_el.append_child(&hero_el).expect("dom");
    live.insert(hero, hero_el.clone());
    sys.after_live_commit(&store, &live);

    assert_eq!(projection_animations(&hero_el), 1);
    assert!(hero_el.matches(":popover-open").unwrap_or(false), "lifted into the top layer");
    near(rect(&hero_el), from, 0.6);
    assert_eq!(clip_el.child_element_count(), 2, "an in-flow placeholder keeps the hero's slot");
    sleep_ms(1500).await;
    assert!(!hero_el.matches(":popover-open").unwrap_or(true), "restored on finish");
    assert_eq!(hero_el.get_attribute("style").as_deref(), Some("width:160px;height:90px;background:red"));
    assert_eq!(clip_el.child_element_count(), 1, "placeholder removed");
    near(rect(&hero_el), [300.0, 200.0, 160.0, 90.0], 0.5);
    assert_eq!(eval("window.__nvRaf").as_f64(), Some(0.0), "[INV:motion-web-zero-raf]");
    clip_el.remove();
}
