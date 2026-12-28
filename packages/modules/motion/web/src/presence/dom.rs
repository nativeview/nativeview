//! `wasm32` DOM side of [`super::WebPresence`]: `element.animate(...)`, `getAnimations()`,
//! `animation.finished`, and the cleared-on-settle safety `setTimeout`; no per-frame callbacks.

use std::cell::RefCell;

use js_sys::{Array, Object, Promise, Reflect};
use nativeview_abi::hash::HashMap;
use nativeview_motion::{settle_exit, ExitToken, MotionValues};
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

use crate::waapi_dom::{element_animate, element_animations, on_settled, set};
pub(super) use nativeview_backend_web::table_system::reduce_animations::prefers_reduce_animations as prefers_reduced_motion;

use super::{PresenceFill, PresenceSegment, PRESENCE_ANIMATION_ID, SAFETY_MARGIN_MS};

/// `el`'s running presence animation.
fn presence_animation(el: &web_sys::Element) -> Option<web_sys::Animation> {
    element_animations(el).find(|a| a.id() == PRESENCE_ANIMATION_ID)
}

/// `currentTime` of `el`'s presence animation (milliseconds since its start, delay included).
pub(super) fn elapsed_ms(el: &web_sys::Element) -> Option<f64> {
    presence_animation(el)?.current_time()
}


/// A pending safety `setTimeout`: its handle and callback.
type SafetyTimer = (i32, Closure<dyn FnMut()>);

thread_local! {
    /// Safety timers of exits waiting for their animations.
    static TIMERS: RefCell<HashMap<ExitToken, SafetyTimer>> = RefCell::default();
}

/// Number of exits with a pending safety timer (tests and diagnostics).
pub(super) fn pending_safety_timers() -> usize {
    TIMERS.with(|t| t.borrow().len())
}

/// Clears `token`'s safety timer (its animation settled, the exit was replaced, or the node was
/// removed).
pub(super) fn cancel_wait(token: ExitToken) {
    let timer = TIMERS.with(|t| t.borrow_mut().remove(&token));
    if let Some((handle, callback)) = timer {
        if let Some(window) = web_sys::window() {
            window.clear_timeout_with_handle(handle);
        }
        drop(callback);
    }
}

/// Calls `settle_exit(token)` once `promise` settles (either way) and at the latest after
/// `timeout_ms`; the registry ignores the second report. Without a promise (no animation runs,
/// e.g. under `display: none`) the exit is over at once.
fn settle_after(token: ExitToken, promise: Option<Promise>, timeout_ms: f64) {
    let Some(promise) = promise else {
        settle_exit(token);
        return;
    };
    cancel_wait(token);
    if let Some(window) = web_sys::window() {
        // A fired timer drops its own entry (wasm-bindgen defers freeing a closure dropped
        // while it runs), so an exit whose promise never settles leaks nothing.
        let callback = Closure::<dyn FnMut()>::new(move || {
            let fired = TIMERS.with(|t| t.borrow_mut().remove(&token));
            drop(fired);
            settle_exit(token);
        });
        let delay = timeout_ms.clamp(0.0, f64::from(i32::MAX)) as i32;
        match window.set_timeout_with_callback_and_timeout_and_arguments_0(callback.as_ref().unchecked_ref(), delay) {
            Ok(handle) => TIMERS.with(|t| t.borrow_mut().insert(token, (handle, callback))),
            Err(_) => None,
        };
    }
    let once = Closure::once_into_js(move |_: JsValue| {
        cancel_wait(token);
        settle_exit(token);
    });
    on_settled(&promise, &once);
}

/// Replaces `el`'s presence animation with `segment`; reports `settle` when it finishes.
pub(super) fn animate(el: &web_sys::Element, segment: &PresenceSegment, fill: PresenceFill, settle: Option<ExitToken>) {
    cancel_return(el);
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
    let scale = f64::from(MotionValues::global().time_scale().max(1e-4));
    let anim = element_animate(el, &keyframes, &options);
    if (scale - 1.0).abs() > 1e-6
        && let Some(a) = anim.as_ref()
    {
        set(a.unchecked_ref(), "playbackRate", &JsValue::from_f64(scale));
    }
    if let Some(token) = settle {
        let finished = anim.as_ref().and_then(|a| a.finished().ok());
        settle_after(token, finished, (duration + delay) / scale + SAFETY_MARGIN_MS);
    }
}

const RETURN_ID: &str = "nv-presence-return";

fn cancel_return(el: &web_sys::Element) {
    for old in element_animations(el).filter(|a| a.id() == RETURN_ID) {
        old.cancel();
    }
}

fn timed_effect(anim: &web_sys::Animation) -> Option<(web_sys::KeyframeEffect, web_sys::EffectTiming)> {
    if !anim.timeline()?.is_instance_of::<web_sys::DocumentTimeline>() { return None; }
    let effect = anim.effect()?.dyn_into::<web_sys::KeyframeEffect>().ok()?;
    let timing = effect.get_timing();
    let duration = timing.get_duration().as_f64()?;
    super::active_end(timing.get_delay()?, duration, timing.get_iterations()?)?;
    Some((effect, timing))
}

/// Tag only the finite document-timeline CSS effects emitted by this exit. A scroll
/// track or an unrelated animation on the same element must never delay removal.
pub(super) fn await_keyframes(
    el: &web_sys::Element, token: ExitToken, timeout_ms: f64, accepts: &impl Fn(&str) -> bool,
) {
    cancel_return(el);
    let scale = f64::from(MotionValues::global().time_scale().max(1e-4));
    let id = format!("nv-presence-exit-{}", token.get());
    let finished = Array::new();
    for anim in element_animations(el) {
        let Some(name) = Reflect::get(&anim, &JsValue::from_str("animationName")).ok().and_then(|n| n.as_string()) else { continue };
        if accepts(&name) && timed_effect(&anim).is_some() {
            if (scale - 1.0).abs() > 1e-6 {
                set(anim.unchecked_ref(), "playbackRate", &JsValue::from_f64(scale));
            }
            if let Ok(p) = anim.finished() {
                anim.set_id(&id);
                finished.push(&p);
            }
        }
    }
    let all = (finished.length() > 0).then(|| Promise::all(&finished));
    let scaled_timeout = ((timeout_ms - SAFETY_MARGIN_MS).max(0.0) / scale) + SAFETY_MARGIN_MS;
    settle_after(token, all, scaled_timeout);
}

/// Snapshot only this exit's effects before the class swap cancels them.
pub(super) fn reverse_exit(el: &web_sys::Element, token: ExitToken) {
    cancel_return(el);
    let scale = f64::from(MotionValues::global().time_scale().max(1e-4));
    let id = format!("nv-presence-exit-{}", token.get());
    for old in element_animations(el).filter(|a| a.id() == id) {
        let Some((effect, timing)) = timed_effect(&old) else { continue };
        let Some(time) = old.current_time().and_then(|t| super::return_time(
            t, timing.get_delay()?, timing.get_duration().as_f64()?, timing.get_iterations()?,
        )) else { continue };
        let Ok(frames) = effect.get_keyframes() else { continue };
        set(&timing, "fill", &JsValue::from_str("none"));
        set(&timing, "id", &JsValue::from_str(RETURN_ID));
        if let Some(anim) = element_animate(el, &frames, &timing) {
            anim.set_current_time(Some(time));
            anim.set_playback_rate(-scale);
        }
    }
}
