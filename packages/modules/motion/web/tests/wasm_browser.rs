//! Live headless-Chrome check of the WAAPI motion value driver: `animate` launches
//! `Element.animate` tracks the compositor plays, `currentTime` interruption hands the exact
//! state to the replacement, `set` writes inline styles, completion arrives through `finish`,
//! and no `requestAnimationFrame` is ever requested.
//!
//! `CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="node scripts/wasm-browser-test-runner.mjs"
//!   cargo test -p nativeview-motion-web --target wasm32-unknown-unknown --test wasm_browser`

#![cfg(target_arch = "wasm32")]

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

use nativeview_abi::{ColorRgba, NodeId};
use nativeview_motion::value::{
    with_repeat, with_spring, with_timing, ColorMapping, Extrapolation, MotionChannel, Repeat,
    ScalarMapping,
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
    assert_eq!(holds(&el), 4, "3 held channel values + 1 transform composition");
    assert_eq!(el.get_attribute("style").as_deref(), Some("width:40px;height:40px"), "inline style untouched");
    let translate = computed(&el, "translate");
    assert!(translate == "0px" || translate == "0px 0px" || translate == "none", "{translate}");

    // Animate: WAAPI tracks play it, the arena follows the clock.
    let done = Arc::new(AtomicU32::new(0));
    let flag = Arc::clone(&done);
    x.animate_with_on_complete(with_timing(100.0, 400, EasingCurve::Linear), move |finished| {
        flag.store(if finished { 1 } else { 2 }, Ordering::SeqCst);
    });
    assert_eq!(animations(&el), 3, "one WAAPI animation per bound channel");
    sleep_ms(150).await;
    let presented = px(&computed(&el, "--nv-mv-tx"));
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
    assert_eq!(px(&computed(&el, "--nv-mv-tx")), 0.0);
    assert_eq!(computed(&el, "background-color"), "rgb(0, 0, 0)");

    // Completion through the `finish` event.
    let flag = Arc::clone(&done);
    x.animate_with_on_complete(with_timing(20.0, 100, EasingCurve::EaseOut), move |finished| {
        flag.store(if finished { 1 } else { 2 }, Ordering::SeqCst);
    });
    sleep_ms(400).await;
    assert_eq!(done.load(Ordering::SeqCst), 1, "completion fires from WAAPI `finish`");
    assert_eq!(px(&computed(&el, "--nv-mv-tx")), 20.0);

    // A synchronous set (drag) is held at once.
    x.set(55.0);
    assert_eq!(animations(&el), 0);
    assert_eq!(px(&computed(&el, "--nv-mv-tx")), 55.0);

    // Infinite alternate repeat: one iterated track, rests nowhere until cancelled.
    x.animate(with_repeat(with_timing(80.0, 200, EasingCurve::Linear), Repeat::Infinite, true));
    sleep_ms(500).await;
    assert_eq!(animations(&el), 3);
    let looping = px(&computed(&el, "--nv-mv-tx"));
    assert!((55.0..=80.0).contains(&looping), "{looping}");
    x.cancel();
    assert_eq!(animations(&el), 0);
    let held = px(&computed(&el, "--nv-mv-tx"));
    assert!((held - x.get()).abs() < 8.0, "cancel holds the presented value: {held} vs {}", x.get());

    // The composed transform follows the animated custom property.
    x.set(30.0);
    let translate = computed(&el, "translate");
    assert!(translate.starts_with("30px"), "translate composes --nv-mv-tx: {translate}");

    // Unbinding releases the held value.
    values.unbind(node, MotionChannel::Opacity);
    assert_eq!(computed(&el, "opacity"), "1");
    assert_eq!(holds(&el), 3);
    assert_eq!(el.get_attribute("style").as_deref(), Some("width:40px;height:40px"), "inline style untouched");

    let raf = eval("window.__nvRaf").as_f64().expect("browser");
    assert_eq!(raf, 0.0, "[INV:motion-web-zero-raf]: no requestAnimationFrame during playback");
    root.remove();
}
