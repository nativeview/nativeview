//! `wasm32` Web Animations API bindings shared by the presence and `MotionValue` drivers.
//! web-sys gates its typed `Element.animate` / `getAnimations` behind `web_sys_unstable_apis`,
//! so they are declared here.

use js_sys::{Array, Object, Promise};
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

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

/// `el.animate(keyframes, options)` (`None` when the browser rejects them).
pub(crate) fn element_animate(el: &web_sys::Element, keyframes: &Array, options: &Object) -> Option<web_sys::Animation> {
    el.unchecked_ref::<Animatable>().animate(keyframes, options).ok()
}

/// Every `Animation` targeting `el` (`el.getAnimations()`).
pub(crate) fn element_animations(el: &web_sys::Element) -> impl Iterator<Item = web_sys::Animation> {
    el.unchecked_ref::<Animatable>().get_animations().into_iter().map(JsCast::unchecked_into::<web_sys::Animation>)
}

/// `obj[key] = value` (keyframe and option objects).
#[inline]
pub(crate) fn set(obj: &Object, key: &str, value: &JsValue) {
    let _ = js_sys::Reflect::set(obj, &JsValue::from_str(key), value);
}

/// `promise.then(f, f)`: calls the function value `f` once `promise` settles either way.
pub(crate) fn on_settled(promise: &Promise, f: &JsValue) {
    let _ = promise.unchecked_ref::<Thenable>().then(f, f);
}

/// Calls the zero-argument JS method `method` of `target`; `false` when it is missing or throws.
pub(crate) fn call0(target: &JsValue, method: &str) -> bool {
    js_sys::Reflect::get(target, &JsValue::from_str(method))
        .ok()
        .and_then(|f| f.dyn_into::<js_sys::Function>().ok())
        .is_some_and(|f| f.call0(target).is_ok())
}

/// Holds `frame` on `el` until cancelled: a persisted zero-duration `fill: forwards` animation
/// whose single keyframe is its end (persisted so the browser never auto-removes it when another
/// animation replaces the same properties). The backend owns `style`
/// (`[INV:web-plugin-dom-ownership]`), and an animation composites above it.
pub(crate) fn element_hold(el: &web_sys::Element, frame: &Object) -> Option<web_sys::Animation> {
    let options = Object::new();
    set(&options, "duration", &JsValue::from_f64(0.0));
    set(&options, "fill", &JsValue::from_str("forwards"));
    let anim = element_animate(el, &Array::of1(frame), &options)?;
    call0(&anim, "persist");
    Some(anim)
}

/// `matchMedia("(prefers-reduced-motion: reduce)").matches`.
pub(crate) fn prefers_reduced_motion() -> bool {
    web_sys::window()
        .and_then(|w| w.match_media("(prefers-reduced-motion: reduce)").ok().flatten())
        .is_some_and(|m| m.matches())
}
