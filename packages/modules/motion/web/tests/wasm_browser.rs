//! Live headless-Chrome check of the WAAPI motion value driver: `animate` launches
//! `Element.animate` tracks the compositor plays, `currentTime` interruption hands the exact
//! state to the replacement (also mid-way through a later track), resting values are held
//! without inline styles, completion arrives through `finish`, transform groups compose only
//! while bound, missing elements never spin the task queue, and no `requestAnimationFrame` is
//! ever requested.
//!
//! `CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="node scripts/wasm-browser-test-runner.mjs"
//!   cargo test -p nativeview-motion-web --target wasm32-unknown-unknown --test wasm_browser`

#![cfg(target_arch = "wasm32")]

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

use nativeview_abi::{ColorRgba, NodeId};
use nativeview_backend_web::microtask::debug_microtask_counts;
use nativeview_motion::value::{
    with_repeat, with_sequence, with_spring, with_timing, ColorMapping, Extrapolation, MotionChannel,
    Repeat, ScalarMapping,
};
use nativeview_motion::{EasingCurve, MotionValues, SpringSpec};
use nativeview_motion_web::waapi_value::install_motion_value_driver;
use wasm_bindgen::JsValue;
use wasm_bindgen_futures::JsFuture;
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

wasm_bindgen_test_configure!(run_in_browser);

async fn sleep_ms(ms: i32) {
    let promise = js_sys::Promise::new(&mut |resolve, _| {
        let _ = web_sys::window()
            .expect("window")
            .set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, ms);
    });
    let _ = JsFuture::from(promise).await;
}

fn eval(js: &str) -> JsValue {
    js_sys::eval(js).expect("eval")
}

/// Number of playing tracks (held resting values are zero-duration animations).
fn animations(el: &web_sys::Element) -> u32 {
    let count = js_sys::Function::new_with_args(
        "el",
        "return el.getAnimations().filter((a) => a.effect.getTiming().duration > 0).length",
    );
    count.call1(&JsValue::NULL, el).expect("call").as_f64().expect("count") as u32
}

/// Number of held (zero-duration) animations.
fn holds(el: &web_sys::Element) -> u32 {
    let count = js_sys::Function::new_with_args(
        "el",
        "return el.getAnimations().filter((a) => a.effect.getTiming().duration === 0).length",
    );
    count.call1(&JsValue::NULL, el).expect("call").as_f64().expect("count") as u32
}

fn computed(el: &web_sys::Element, property: &str) -> String {
    web_sys::window()
        .expect("window")
        .get_computed_style(el)
        .expect("computed")
        .expect("style")
        .get_property_value(property)
        .expect("value")
        .trim()
        .to_string()
}

fn px(s: &str) -> f32 {
    s.trim_end_matches("px").trim_end_matches("deg").parse().unwrap_or(f32::NAN)
}

fn translate_x(el: &web_sys::Element) -> f32 {
    let raw = computed(el, "translate");
    if raw == "none" || raw.is_empty() {
        return 0.0;
    }
    raw.split_whitespace().next().map_or(f32::NAN, px)
}

fn translate_y(el: &web_sys::Element) -> f32 {
    let raw = computed(el, "translate");
    if raw == "none" || raw.is_empty() {
        return 0.0;
    }
    raw.split_whitespace().nth(1).map_or(0.0, px)
}

#[wasm_bindgen_test]
async fn waapi_driver_plays_interrupts_and_completes_without_raf() {
    eval(
        "window.__nvRaf = 0; const raf = window.requestAnimationFrame.bind(window);\
         window.requestAnimationFrame = (cb) => { window.__nvRaf++; return raf(cb); };",
    );
    let document = web_sys::window().expect("browser").document().expect("browser");
    let root = document.create_element("div").expect("browser");
    let node = NodeId::new(7, 0);
    let el = document.create_element("div").expect("browser");
    el.set_attribute("data-nv-id", &node.raw().to_string()).expect("browser");
    el.set_attribute("style", "width:40px;height:40px").expect("browser");
    root.append_child(&el).expect("browser");
    document.body().expect("browser").append_child(&root).expect("browser");

    let values = MotionValues::new();
    install_motion_value_driver(values, Some(root.clone()));
    let x = values.create(0.0);
    let fade = values.derived(x, ScalarMapping::interpolate(&[0.0, 100.0], &[1.0, 0.2], Extrapolation::Clamp));
    let tint = values.derived_color(
        x,
        ColorMapping::interpolate(&[0.0, 100.0], &[ColorRgba::rgb(0, 0, 0), ColorRgba::rgb(200, 0, 0)], Extrapolation::Clamp),
    );
    values.bind(node, MotionChannel::TranslateX, x);
    values.bind(node, MotionChannel::Opacity, fade);
    values.bind(node, MotionChannel::Background, tint);
    assert_eq!(holds(&el), 3, "3 direct native holds (translate, opacity, backgroundColor — no custom-prop composer)");
    assert_eq!(el.get_attribute("style").as_deref(), Some("width:40px;height:40px"), "inline style untouched");
    let translate = computed(&el, "translate");
    assert!(translate == "0px" || translate == "0px 0px" || translate == "none", "{translate}");

    // Animate: WAAPI tracks play it, the arena follows the clock.
    let done = Arc::new(AtomicU32::new(0));
    let flag = Arc::clone(&done);
    x.animate_with_on_complete(with_timing(100.0, 400, EasingCurve::Linear), move |finished| {
        flag.store(if finished { 1 } else { 2 }, Ordering::SeqCst);
    });
    assert_eq!(animations(&el), 3, "one WAAPI animation per bound channel/group");
    sleep_ms(150).await;
    let presented = translate_x(&el);
    let arena = x.get();
    assert!(presented > 10.0 && presented < 90.0, "mid-flight translate {presented}");
    assert!((presented - arena).abs() < 12.0, "compositor {presented} vs arena {arena}");
    let opacity: f32 = computed(&el, "opacity").parse().expect("browser");
    assert!(opacity < 1.0 && opacity > 0.2, "derived opacity animates: {opacity}");

    // Interrupt with a spring: starts from the presented state, the old tracks are cancelled.
    x.animate(with_spring(0.0, SpringSpec::snappy()));
    assert_eq!(done.load(Ordering::SeqCst), 2, "interrupted animation reports false");
    let start = values.with_arena_ref(|a| a.animation(x.id()).expect("browser").span(0));
    assert!((start.start - presented).abs() < 15.0 && start.start_velocity > 100.0, "{start:?}");
    assert_eq!(animations(&el), 3);
    sleep_ms(1200).await;
    assert_eq!(animations(&el), 0, "finished tracks are released after `finish`");
    assert_eq!(translate_x(&el), 0.0);
    assert_eq!(computed(&el, "background-color"), "rgb(0, 0, 0)");

    // Completion through the `finish` event.
    let flag = Arc::clone(&done);
    x.animate_with_on_complete(with_timing(20.0, 100, EasingCurve::EaseOut), move |finished| {
        flag.store(if finished { 1 } else { 2 }, Ordering::SeqCst);
    });
    sleep_ms(400).await;
    assert_eq!(done.load(Ordering::SeqCst), 1, "completion fires from WAAPI `finish`");
    assert_eq!(translate_x(&el), 20.0);

    // A synchronous set (drag) is held at once.
    x.set(55.0);
    assert_eq!(animations(&el), 0);
    assert_eq!(translate_x(&el), 55.0);

    // Infinite alternate repeat: one iterated track, rests nowhere until cancelled.
    x.animate(with_repeat(with_timing(80.0, 200, EasingCurve::Linear), Repeat::Infinite, true));
    sleep_ms(500).await;
    assert_eq!(animations(&el), 3);
    let looping = translate_x(&el);
    assert!((55.0..=80.0).contains(&looping), "{looping}");
    x.cancel();
    assert_eq!(animations(&el), 0);
    let held = translate_x(&el);
    assert!((held - x.get()).abs() < 8.0, "cancel holds the presented value: {held} vs {}", x.get());

    // Direct native `translate` updates synchronously on `set`.
    x.set(30.0);
    let translate = computed(&el, "translate");
    assert!(translate.starts_with("30px"), "direct native translate: {translate}");

    // Unbinding releases the held value.
    values.unbind(node, MotionChannel::Opacity);
    assert_eq!(computed(&el, "opacity"), "1");
    assert_eq!(holds(&el), 2);
    assert_eq!(el.get_attribute("style").as_deref(), Some("width:40px;height:40px"), "inline style untouched");

    let raf = eval("window.__nvRaf").as_f64().expect("browser");
    assert_eq!(raf, 0.0, "[INV:motion-web-zero-raf]: no requestAnimationFrame during playback");
    root.remove();
}

fn mount(root: &web_sys::Element, node: NodeId, style: &str) -> web_sys::Element {
    let document = web_sys::window().expect("browser").document().expect("browser");
    let el = document.create_element("div").expect("browser");
    el.set_attribute("data-nv-id", &node.raw().to_string()).expect("browser");
    el.set_attribute("style", style).expect("browser");
    root.append_child(&el).expect("browser");
    el
}

#[wasm_bindgen_test]
async fn waapi_driver_handles_later_tracks_transform_groups_missing_nodes_and_disposal() {
    let document = web_sys::window().expect("browser").document().expect("browser");
    let root = document.create_element("div").expect("browser");
    document.body().expect("browser").append_child(&root).expect("browser");
    // The stylesheet-level `translate` a backend rule (e.g. an anchored overlay) would set.
    let node = NodeId::new(11, 0);
    let el = mount(&root, node, "width:40px;height:40px;translate:10px 0px");
    let values = MotionValues::new();
    install_motion_value_driver(values, Some(root.clone()));

    // Binding only a scale composes only `scale`: the authored `translate` is kept.
    let s = values.create(1.5);
    values.bind(node, MotionChannel::ScaleX, s);
    assert_eq!(holds(&el), 1, "direct native scale hold (no custom-prop composer)");
    assert_eq!(computed(&el, "translate"), "10px", "unbound groups keep their stylesheet value");
    assert!(computed(&el, "scale").starts_with("1.5"), "{}", computed(&el, "scale"));
    let x = values.create(25.0);
    values.bind(node, MotionChannel::TranslateX, x);
    assert!(computed(&el, "translate").starts_with("25px"), "{}", computed(&el, "translate"));
    values.unbind(node, MotionChannel::TranslateX);
    assert_eq!(computed(&el, "translate"), "10px", "the translate composition goes with its last binding");
    assert_eq!(holds(&el), 1);

    // Interrupting during a later track reads that track's clock, not the finished first one.
    values.bind(node, MotionChannel::TranslateX, x);
    x.set(0.0);
    x.animate(with_sequence([
        with_timing(50.0, 200, EasingCurve::Linear),
        with_repeat(with_timing(100.0, 200, EasingCurve::Linear), Repeat::Infinite, true),
    ]));
    assert_eq!(animations(&el), 2, "a prefix track and an iterated track");
    sleep_ms(450).await;
    x.animate(with_spring(0.0, SpringSpec::snappy()));
    let start = values.with_arena_ref(|a| a.animation(x.id()).expect("browser").span(0)).start;
    assert!(start > 65.0, "seeded from the repeat track (75..100), not the prefix end (50): {start}");
    x.cancel();

    // A binding whose element is not mounted retries a bounded number of times, then waits.
    let late = NodeId::new(12, 0);
    let fade = values.create(0.4);
    values.bind(late, MotionChannel::Opacity, fade);
    sleep_ms(100).await;
    assert_eq!(debug_microtask_counts().1, 0, "no macrotask retry loop for a missing element (queued browser tasks)");
    let late_el = mount(&root, late, "width:10px;height:10px");
    fade.animate(with_timing(0.8, 50, EasingCurve::Linear));
    sleep_ms(200).await;
    assert_eq!(computed(&late_el, "opacity"), "0.8", "applied on the next trajectory change");

    // Disposing the source of a bound color keeps the frozen color held.
    let t = values.create(100.0);
    let tint = values.derived_color(
        t,
        ColorMapping::interpolate(&[0.0, 100.0], &[ColorRgba::rgb(0, 0, 0), ColorRgba::rgb(0, 0, 200)], Extrapolation::Clamp),
    );
    values.bind(node, MotionChannel::Background, tint);
    assert_eq!(computed(&el, "background-color"), "rgb(0, 0, 200)");
    t.dispose();
    let recycled = values.create(0.0);
    recycled.animate(with_timing(50.0, 50, EasingCurve::Linear));
    sleep_ms(150).await;
    assert_eq!(computed(&el, "background-color"), "rgb(0, 0, 200)", "frozen color, not a scalar");
    assert_eq!(el.get_attribute("style").as_deref(), Some("width:40px;height:40px;translate:10px 0px"));
    root.remove();
}

#[wasm_bindgen_test]
async fn tracks_of_an_element_that_left_the_dom_are_cancelled_on_the_next_change() {
    let document = web_sys::window().expect("browser").document().expect("browser");
    let root = document.create_element("div").expect("browser");
    document.body().expect("browser").append_child(&root).expect("browser");
    let node = NodeId::new(21, 0);
    let el = mount(&root, node, "width:10px;height:10px");
    let values = MotionValues::new();
    install_motion_value_driver(values, Some(root.clone()));
    let fade = values.create(0.0);
    values.bind(node, MotionChannel::Opacity, fade);
    fade.animate(with_timing(1.0, 5_000, EasingCurve::Linear));
    assert_eq!((animations(&el), holds(&el)), (1, 1), "a track over the held resting value");
    // The element leaves the DOM; the next trajectory change finds no element and defers. The
    // replaced run must not keep animating (or keep its `finish` listener on) the detached node.
    el.remove();
    fade.animate(with_timing(0.0, 5_000, EasingCurve::Linear));
    assert_eq!((animations(&el), holds(&el)), (0, 0), "the dropped run cancelled its WAAPI animations");
    sleep_ms(50).await;
    root.remove();
}

#[wasm_bindgen_test]
fn late_binding_replaces_the_committed_axis_on_the_first_frame() {
    use nativeview_abi::hash::HashMap;
    use nativeview_backend_web::WebTableSystem;
    use nativeview_motion_web::MotionWebSystem;
    use nativeview_store::{ChangeSet, NodeStore};
    use nativeview_tables::tables::Transform;
    let document = web_sys::window().unwrap().document().unwrap();
    let root = document.create_element("div").unwrap();
    document.body().unwrap().append_child(&root).unwrap();
    let values = MotionValues::new();
    install_motion_value_driver(values, Some(root.clone()));
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let node = tx.create();
    let plain = tx.create();
    tx.set_children(NodeId::ROOT, &[node, plain]);
    tx.edit::<Transform>(node).translate_x(90.0).translate_y(7.0);
    tx.commit_into(&mut ChangeSet::default());
    let el = mount(&root, node, "transform:translate(90px,7px)");
    let other = mount(&root, plain, "transform:rotate(90deg)");
    let mut live = HashMap::default();
    live.insert(node, el.clone());
    live.insert(plain, other.clone());
    let web = MotionWebSystem::new();
    web.after_live_commit(&store, &live);
    let x = values.create(32.0);
    values.bind(node, MotionChannel::TranslateX, x);
    let first = computed(&el, "transform");
    assert_eq!(first, "matrix(1, 0, 0, 1, 32, 7)");
    web.after_live_commit(&store, &live);
    assert_eq!(computed(&el, "transform"), first);
    values.unbind(node, MotionChannel::TranslateX);
    assert_eq!(computed(&el, "transform"), "matrix(1, 0, 0, 1, 90, 7)");
    let external = computed(&other, "transform");
    values.bind(plain, MotionChannel::Perspective, values.create(500.0));
    web.after_live_commit(&store, &live);
    assert_eq!(computed(&other, "transform"), external);
    assert_eq!(computed(&other, "perspective"), "500px");
    values.close();
    root.remove();
}

#[wasm_bindgen_test]
fn another_surface_cannot_evict_unbound_transform_rows() {
    use nativeview_abi::hash::HashMap;
    use nativeview_backend_web::WebTableSystem;
    use nativeview_motion_web::MotionWebSystem;
    use nativeview_store::{ChangeSet, NodeStore};
    use nativeview_tables::tables::Transform;
    let document = web_sys::window().unwrap().document().unwrap();
    let body = document.body().unwrap();
    let make = |shift, extra| {
        let root = document.create_element("div").unwrap();
        body.append_child(&root).unwrap();
        let values = MotionValues::new();
        install_motion_value_driver(values, Some(root.clone()));
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        if extra { let _ = tx.create(); }
        let node = tx.create();
        tx.set_children(NodeId::ROOT, &[node]);
        tx.edit::<Transform>(node).translate_x(shift).translate_y(7.0);
        tx.commit_into(&mut ChangeSet::default());
        let el = mount(&root, node, &format!("transform:translate({shift}px,7px)"));
        let mut live = HashMap::default();
        live.insert(NodeId::ROOT, root.clone());
        live.insert(node, el.clone());
        MotionWebSystem::new().after_live_commit(&store, &live);
        (root, values, node, el)
    };
    let (a, first, id, el) = make(90.0, true);
    let (b, second, other, _) = make(120.0, false);
    assert_ne!(id, other);
    MotionWebSystem::new().after_live_commit(&NodeStore::new(), &HashMap::default());
    first.bind(id, MotionChannel::TranslateX, first.create(32.0));
    assert_eq!(computed(&el, "transform"), "matrix(1, 0, 0, 1, 32, 7)");
    first.close();
    second.close();
    a.remove();
    b.remove();
}

#[wasm_bindgen_test]
fn remove_node_and_reset_prune_bound_authored_transforms_for_owning_surface_only() {
    use nativeview_abi::hash::HashMap;
    use nativeview_backend_web::WebTableSystem;
    use nativeview_motion_web::MotionWebSystem;
    use nativeview_store::{ChangeSet, NodeStore};
    use nativeview_tables::tables::Transform;
    let document = web_sys::window().unwrap().document().unwrap();
    let body = document.body().unwrap();
    let root_a = document.create_element("div").unwrap();
    let root_b = document.create_element("div").unwrap();
    body.append_child(&root_a).unwrap();
    body.append_child(&root_b).unwrap();
    let values_a = MotionValues::new();
    let values_b = MotionValues::new();
    install_motion_value_driver(values_a, Some(root_a.clone()));
    install_motion_value_driver(values_b, Some(root_b.clone()));
    let sys_a = MotionWebSystem::new();
    let sys_b = MotionWebSystem::new();
    let mut store_a = NodeStore::new();
    let mut tx_a = store_a.tx();
    let node_a = tx_a.create();
    tx_a.set_children(NodeId::ROOT, &[node_a]);
    tx_a.edit::<Transform>(node_a).translate_x(40.0).translate_y(8.0);
    tx_a.commit_into(&mut ChangeSet::default());
    let mut store_b = NodeStore::new();
    let mut tx_b = store_b.tx();
    let node_b = tx_b.create();
    tx_b.set_children(NodeId::ROOT, &[node_b]);
    tx_b.edit::<Transform>(node_b).translate_x(60.0).translate_y(12.0);
    tx_b.commit_into(&mut ChangeSet::default());
    let el_a = mount(&root_a, node_a, "transform:translate(40px,8px)");
    let el_b = mount(&root_b, node_b, "transform:translate(60px,12px)");
    values_a.bind(node_a, MotionChannel::TranslateX, values_a.create(15.0));
    values_b.bind(node_b, MotionChannel::TranslateX, values_b.create(25.0));
    let mut live_a = HashMap::default();
    live_a.insert(NodeId::ROOT, root_a.clone());
    live_a.insert(node_a, el_a.clone());
    let mut live_b = HashMap::default();
    live_b.insert(NodeId::ROOT, root_b.clone());
    live_b.insert(node_b, el_b.clone());
    sys_a.after_live_commit(&store_a, &live_a);
    sys_b.after_live_commit(&store_b, &live_b);
    assert_eq!(computed(&el_a, "transform"), "matrix(1, 0, 0, 1, 15, 8)");
    assert_eq!(computed(&el_b, "transform"), "matrix(1, 0, 0, 1, 25, 12)");
    // Removing node_a from store_a and committing an empty live map prunes surface A only.
    let mut tx_rm = store_a.tx();
    tx_rm.set_children(NodeId::ROOT, &[]);
    tx_rm.remove(node_a);
    tx_rm.commit_into(&mut ChangeSet::default());
    sys_a.after_live_commit(&store_a, &HashMap::default());
    assert!(values_a.with_arena_ref(|a| a.bindings_of(node_a).is_empty()));
    assert!(!values_b.with_arena_ref(|a| a.bindings_of(node_b).is_empty()));
    // Resetting surface B clears surface B's bindings cleanly.
    sys_b.reset();
    assert!(values_b.with_arena_ref(|a| a.bindings().is_empty()));
    values_a.close();
    values_b.close();
    root_a.remove();
    root_b.remove();
}

#[wasm_bindgen_test(async)]
async fn removing_last_bound_node_and_reset_preserve_on_complete_via_unbound_timer() {
    use std::sync::atomic::{AtomicU8, Ordering};
    use std::sync::Arc;
    use nativeview_abi::hash::HashMap;
    use nativeview_backend_web::WebTableSystem;
    use nativeview_motion::value::with_timing;
    use nativeview_motion::EasingCurve;
    use nativeview_motion_web::MotionWebSystem;
    use nativeview_store::{ChangeSet, NodeStore};

    let document = web_sys::window().unwrap().document().unwrap();
    let body = document.body().unwrap();
    for via_reset in [false, true] {
        let root = document.create_element("div").unwrap();
        body.append_child(&root).unwrap();
        let values = MotionValues::new();
        install_motion_value_driver(values, Some(root.clone()));
        let sys = MotionWebSystem::new();
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let node = tx.create();
        tx.set_children(NodeId::ROOT, &[node]);
        tx.commit_into(&mut ChangeSet::default());
        let el = mount(&root, node, "");
        let mv = values.create(0.0);
        values.bind(node, MotionChannel::Opacity, mv);
        let mut live = HashMap::default();
        live.insert(NodeId::ROOT, root.clone());
        live.insert(node, el.clone());
        sys.after_live_commit(&store, &live);

        let completed = Arc::new(AtomicU8::new(0));
        let done = Arc::clone(&completed);
        mv.animate_with_on_complete(with_timing(1.0, 40, EasingCurve::Linear), move |ok| {
            done.store(if ok { 2 } else { 1 }, Ordering::SeqCst);
        });

        if via_reset {
            sys.reset();
        } else {
            let mut tx_rm = store.tx();
            tx_rm.set_children(NodeId::ROOT, &[]);
            tx_rm.remove(node);
            tx_rm.commit_into(&mut ChangeSet::default());
            sys.after_live_commit(&store, &HashMap::default());
        }
        assert!(values.with_arena_ref(|a| a.bindings().is_empty()));

        // Wait past the 40ms finite duration so the handed-off UnboundTimer fires on_complete(true).
        let wait = js_sys::Promise::new(&mut |resolve, _| {
            let _ = web_sys::window()
                .unwrap()
                .set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, 120);
        });
        let _ = wasm_bindgen_futures::JsFuture::from(wait).await;
        assert_eq!(completed.load(Ordering::SeqCst), 2, "UnboundTimer must fire on_complete(true) (via_reset={via_reset})");

        values.close();
        root.remove();
    }
}

#[wasm_bindgen_test]
async fn merged_compositor_transforms_and_animated_spring_followers_play_without_custom_props() {
    let document = web_sys::window().expect("browser").document().expect("browser");
    let root = document.create_element("div").expect("browser");
    document.body().expect("browser").append_child(&root).expect("browser");
    let node_merge = NodeId::new(31, 0);
    let node_follow = NodeId::new(32, 0);
    let el_merge = mount(&root, node_merge, "width:40px;height:40px");
    let el_follow = mount(&root, node_follow, "width:40px;height:40px");

    let values = MotionValues::new();
    install_motion_value_driver(values, Some(root.clone()));

    // Two independent transform axes with different durations merge onto ONE native `translate` track.
    let tx = values.create(0.0);
    let ty = values.create(0.0);
    values.bind(node_merge, MotionChannel::TranslateX, tx);
    values.bind(node_merge, MotionChannel::TranslateY, ty);
    let tx_done = Arc::new(AtomicU32::new(0));
    let tx_flag = Arc::clone(&tx_done);
    tx.animate_with_on_complete(with_timing(100.0, 180, EasingCurve::Linear), move |ok| {
        tx_flag.store(if ok { 1 } else { 2 }, Ordering::SeqCst);
    });
    ty.animate(with_timing(80.0, 420, EasingCurve::Linear));
    assert_eq!(animations(&el_merge), 1, "TranslateX + TranslateY merge onto ONE compositor track");
    let has_custom_prop = js_sys::Function::new_with_args(
        "el",
        "return el.getAnimations().some((a) => a.effect.getKeyframes().some((k) => Object.keys(k).some((p) => p.startsWith('--nv-mv-'))))",
    )
    .call1(&JsValue::NULL, &el_merge)
    .expect("call")
    .as_bool()
    .expect("bool");
    assert!(!has_custom_prop, "merged compositor channels must not animate --nv-mv-* custom props");
    sleep_ms(120).await;
    let mx = translate_x(&el_merge);
    let my = translate_y(&el_merge);
    assert!(mx > 30.0 && my > 10.0 && my < 70.0, "both axes animate on merged translate: ({mx}, {my})");
    sleep_ms(140).await;
    assert_eq!(tx_done.load(Ordering::SeqCst), 1, "shorter concurrent root still fires on_complete promptly");
    sleep_ms(300).await;
    assert!((translate_x(&el_merge) - 100.0).abs() < 1.0);
    assert!((translate_y(&el_merge) - 80.0).abs() < 1.0);

    // Spring follower of an animated source tracks behind the evolving source trajectory.
    let src = values.create(0.0);
    let follower = values.spring(src, SpringSpec::gentle());
    values.bind(node_follow, MotionChannel::TranslateX, follower);
    src.animate(with_timing(200.0, 400, EasingCurve::Linear));
    assert_eq!(animations(&el_follow), 1, "animated spring follower runs as a WAAPI track");
    sleep_ms(180).await;
    let src_now = src.get();
    let follow_now = translate_x(&el_follow);
    assert!(
        follow_now > 5.0 && follow_now < src_now + 5.0 && follow_now < 140.0,
        "follower tracks behind evolving source rather than jumping to 200: follow={follow_now}, src={src_now}"
    );
    sleep_ms(1200).await;
    assert!((translate_x(&el_follow) - 200.0).abs() < 1.5, "follower settles cleanly at 200: {}", translate_x(&el_follow));

    values.close();
    root.remove();
}

#[wasm_bindgen_test]
async fn unbinding_one_channel_from_merged_transform_group_preserves_on_complete() {
    let document = web_sys::window().expect("browser").document().expect("browser");
    let root = document.create_element("div").expect("browser");
    document.body().expect("browser").append_child(&root).expect("browser");
    let node = NodeId::new(41, 0);
    let _el = mount(&root, node, "width:40px;height:40px");

    let values = MotionValues::new();
    install_motion_value_driver(values, Some(root.clone()));

    let tx = values.create(0.0);
    let ty = values.create(0.0);
    values.bind(node, MotionChannel::TranslateX, tx);
    values.bind(node, MotionChannel::TranslateY, ty);

    let tx_done = Arc::new(AtomicU32::new(0));
    let tx_flag = Arc::clone(&tx_done);
    tx.animate_with_on_complete(with_timing(100.0, 80, EasingCurve::Linear), move |ok| {
        tx_flag.store(if ok { 1 } else { 2 }, Ordering::SeqCst);
    });
    ty.animate(with_timing(50.0, 200, EasingCurve::Linear));

    // Unbind ONLY TranslateX mid-flight while TranslateY stays bound in the merged group.
    values.unbind(node, MotionChannel::TranslateX);
    sleep_ms(180).await;
    assert_eq!(
        tx_done.load(Ordering::SeqCst),
        1,
        "dropped root from a merged transform group must still fire on_complete(true)"
    );
    values.close();
    root.remove();
}
