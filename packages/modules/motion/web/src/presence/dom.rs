//! `wasm32` DOM side of [`super::WebPresence`]: `element.animate(...)`, `getAnimations()`,
//! `animation.finished`, and the safety `setTimeout`; no per-frame callbacks.

use js_sys::{Array, Object, Promise, Reflect};
use nativeview_motion::{settle_exit, ExitToken};
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

use super::{PresenceFill, PresenceSegment, PRESENCE_ANIMATION_ID, SAFETY_MARGIN_MS};

#[wasm_bindgen]
extern "C" {
    /// An `Element` viewed through the Web Animations API.
    #[wasm_bindgen(extends = web_sys::Element)]
    type Animatable;

    /// `Element.prototype.animate(keyframes, options)`.
    #[wasm_bindgen(method, catch, js_name = animate)]
    fn animate(this: &Animatable, keyframes: &Array, options: &Object) -> Result<web_sys::Animation, JsValue>;

    /// `Element.prototype.getAnimations()`.
    #[wasm_bindgen(method, js_name = getAnimations)]
    fn get_animations(this: &Animatable) -> Array;

    /// A promise whose `then` takes plain function values.
    #[wasm_bindgen(extends = Promise)]
    type Thenable;

    /// `Promise.prototype.then(onFulfilled, onRejected)`.
    #[wasm_bindgen(method, js_name = then)]
    fn then(this: &Thenable, on_fulfilled: &JsValue, on_rejected: &JsValue) -> Promise;
}

/// Every `Animation` targeting `el`.
fn animations(el: &web_sys::Element) -> impl Iterator<Item = web_sys::Animation> {
    el.unchecked_ref::<Animatable>().get_animations().into_iter().map(JsCast::unchecked_into::<web_sys::Animation>)
}

fn set(obj: &Object, key: &str, value: &JsValue) {
    let _ = Reflect::set(obj, &JsValue::from_str(key), value);
}

/// `el`'s running presence animation.
fn presence_animation(el: &web_sys::Element) -> Option<web_sys::Animation> {
    animations(el).find(|a| a.id() == PRESENCE_ANIMATION_ID)
}

/// `currentTime` of `el`'s presence animation (milliseconds since its start, delay included).
pub(super) fn elapsed_ms(el: &web_sys::Element) -> Option<f64> {
    presence_animation(el)?.current_time()
}

/// `matchMedia("(prefers-reduced-motion: reduce)").matches`.
pub(super) fn prefers_reduced_motion() -> bool {
    web_sys::window()
        .and_then(|w| w.match_media("(prefers-reduced-motion: reduce)").ok().flatten())
        .is_some_and(|m| m.matches())
}

/// Calls `settle_exit(token)` once `promise` settles (either way) and at the latest after
/// `timeout_ms`; the registry ignores the second report.
fn settle_after(token: ExitToken, promise: Option<Promise>, timeout_ms: f64) {
    if let Some(promise) = promise {
        let once = Closure::once_into_js(move |_: JsValue| settle_exit(token));
        let _ = promise.unchecked_ref::<Thenable>().then(&once, &once);
    }
    let timer = Closure::once_into_js(move || settle_exit(token));
    let delay = timeout_ms.clamp(0.0, f64::from(i32::MAX)) as i32;
    let scheduled = web_sys::window().and_then(|w| {
        w.set_timeout_with_callback_and_timeout_and_arguments_0(timer.unchecked_ref(), delay).ok()
    });
    if scheduled.is_none() {
        settle_exit(token);
    }
}

/// Replaces `el`'s presence animation with `segment`; reports `settle` when it finishes.
pub(super) fn animate(el: &web_sys::Element, segment: &PresenceSegment, fill: PresenceFill, settle: Option<ExitToken>) {
    if let Some(old) = presence_animation(el) {
        old.cancel();
    }
    let (frames, easing) = segment.keyframes();
    let keyframes = Array::new();
    for f in &frames {
        let obj = Object::new();
        set(&obj, "offset", &JsValue::from_f64(f64::from(f.offset)));
        for (name, value) in &f.props {
            set(&obj, name, &JsValue::from_str(value));
        }
        keyframes.push(&obj);
    }
    let (duration, delay) = (segment.duration_ms(), segment.delay_ms());
    let options = Object::new();
    set(&options, "id", &JsValue::from_str(PRESENCE_ANIMATION_ID));
    set(&options, "duration", &JsValue::from_f64(duration));
    set(&options, "delay", &JsValue::from_f64(delay));
    set(&options, "easing", &JsValue::from_str(&easing));
    let fill = match fill {
        PresenceFill::Backwards => "backwards",
        PresenceFill::Forwards => "forwards",
    };
    set(&options, "fill", &JsValue::from_str(fill));
    let anim = el.unchecked_ref::<Animatable>().animate(&keyframes, &options).ok();
    if let Some(token) = settle {
        let finished = anim.as_ref().and_then(|a| a.finished().ok());
        settle_after(token, finished, duration + delay + SAFETY_MARGIN_MS);
    }
}

/// Reports `token` once `el`'s finite CSS animations (its keyframe exit) finish, at the latest
/// after `timeout_ms`.
pub(super) fn await_keyframes(el: &web_sys::Element, token: ExitToken, timeout_ms: f64) {
    let finished = Array::new();
    for anim in animations(el) {
        let is_css_animation = Reflect::has(&anim, &JsValue::from_str("animationName")).unwrap_or(false);
        if is_css_animation && let Ok(p) = anim.finished() {
            finished.push(&p);
        }
    }
    let all = (finished.length() > 0).then(|| Promise::all(&finished));
    settle_after(token, all, timeout_ms);
}
