//! `wasm32` DOM side of [`super::WebPresence`]: `element.animate(...)`, `getAnimations()`,
//! `animation.finished`, channel-layered carry tracks, backdrop-safe opacity routing, and the
//! cleared-on-settle safety `setTimeout`; no per-frame callbacks.

use std::cell::RefCell;

use js_sys::{Array, Object, Promise, Reflect};
use nativeview_abi::hash::HashMap;
use nativeview_motion::engine::{Channel, ChannelMask};
use nativeview_motion::{settle_exit, ExitToken, MotionValues};
use nativeview_store::NodeId;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use web_sys::{Animation, AnimationPlayState, Element};

use crate::backdrop::compose::{OpacityCurve, OpacitySegment};
use crate::backdrop::dom::{register_plan_contributions, remove_owner_contributions};
use crate::backdrop::BackdropOpacityPlan;
use crate::waapi_dom::{element_animate, element_animations, on_settled, set};
pub(super) use nativeview_backend_web::table_system::reduce_animations::prefers_reduce_animations as prefers_reduced_motion;

use super::{
    PresenceFill, PresenceSegment, PRESENCE_ANIMATION_ID, PRESENCE_CARRY_ANIMATION_ID,
    PRESENCE_ROUTED_ID, SAFETY_MARGIN_MS,
};

/// Active WAAPI animations owned by a backdrop-routed presence animation on `(inst, node)`.
#[derive(Default)]
struct RoutedAnims {
    primary: Vec<Animation>,
    primary_on_finish: Option<Closure<dyn FnMut()>>,
    carry: Vec<Animation>,
    carry_on_finish: Option<Closure<dyn FnMut()>>,
}

impl RoutedAnims {
    fn cancel_primary(&mut self) {
        if self.primary_on_finish.take().is_some()
            && let Some(first) = self.primary.first()
        {
            first.set_onfinish(None);
        }
        for a in self.primary.drain(..) {
            a.cancel();
        }
    }

    fn cancel_carry(&mut self) {
        if self.carry_on_finish.take().is_some()
            && let Some(first) = self.carry.first()
        {
            first.set_onfinish(None);
        }
        for a in self.carry.drain(..) {
            a.cancel();
        }
    }

    fn cancel_all(&mut self) {
        self.cancel_primary();
        self.cancel_carry();
    }
}

/// A pending safety `setTimeout`: its handle and callback.
type SafetyTimer = (i32, Closure<dyn FnMut()>);

thread_local! {
    /// Safety timers of exits waiting for their animations.
    static TIMERS: RefCell<HashMap<ExitToken, SafetyTimer>> = RefCell::default();
    /// Backdrop-routed opacity animations keyed by `(WebPresence::id, fading ancestor NodeId)`.
    static ROUTED: RefCell<HashMap<(u64, NodeId), RoutedAnims>> = RefCell::default();
}

/// `el`'s running presence animation with `id`.
fn animation_by_id(el: &Element, id: &str) -> Option<Animation> {
    element_animations(el).find(|a| a.id() == id)
}

/// All animations on `el` matching `id`.
fn animations_by_id(el: &Element, id: &str) -> Vec<Animation> {
    element_animations(el).filter(|a| a.id() == id).collect()
}

/// Cancels every presence animation (primary, carry, routed hold, return) owned on `el`.
pub(super) fn cancel_element_animations(el: &Element) {
    for anim in element_animations(el) {
        let id = anim.id();
        if id == PRESENCE_ANIMATION_ID
            || id == PRESENCE_CARRY_ANIMATION_ID
            || id == PRESENCE_ROUTED_ID
            || id == RETURN_ID
        {
            anim.cancel();
        }
    }
}

/// Returns `true` when `node` has a currently running or pending presence animation (primary,
/// carry, or backdrop-routed).
pub(super) fn is_running(inst: u64, node: NodeId, el: &Element) -> bool {
    let active = |a: &Animation| matches!(a.play_state(), AnimationPlayState::Running);
    if animation_by_id(el, PRESENCE_ANIMATION_ID).as_ref().is_some_and(active)
        || animation_by_id(el, PRESENCE_CARRY_ANIMATION_ID).as_ref().is_some_and(active)
    {
        return true;
    }
    ROUTED.with(|r| {
        r.borrow().get(&(inst, node)).is_some_and(|e| {
            e.primary.iter().any(active) || e.carry.iter().any(active)
        })
    })
}

fn tracked_elapsed_ms(inst: u64, node: NodeId, el: &Element, carry: bool) -> Option<f64> {
    let id = if carry { PRESENCE_CARRY_ANIMATION_ID } else { PRESENCE_ANIMATION_ID };
    if let Some(t) = animation_by_id(el, id).and_then(|a| a.current_time()) {
        return Some(t);
    }
    ROUTED.with(|r| {
        r.borrow()
            .get(&(inst, node))
            .and_then(|entry| if carry { entry.carry.first() } else { entry.primary.first() })
            .and_then(Animation::current_time)
    })
}

/// `currentTime` of `node`'s primary presence animation (checking both `el` and backdrop-routed
/// opacity tracks).
pub(super) fn elapsed_ms(inst: u64, node: NodeId, el: &Element) -> Option<f64> {
    tracked_elapsed_ms(inst, node, el, false)
}

/// `currentTime` of `node`'s layered carry-over entry animation.
pub(super) fn carry_elapsed_ms(inst: u64, node: NodeId, el: &Element) -> Option<f64> {
    tracked_elapsed_ms(inst, node, el, true)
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

/// Cancels any backdrop-routed presence animations owned by `(inst, node)`.
pub(super) fn cancel_routed(inst: u64, node: NodeId) {
    ROUTED.with(|r| {
        if let Some(mut entry) = r.borrow_mut().remove(&(inst, node)) {
            entry.cancel_all();
        }
    });
    remove_owner_contributions(inst, node, None);
}

/// Cancels every backdrop-routed presence animation owned by `inst`.
pub(super) fn cancel_routed_instance(inst: u64) {
    let mut cleared = Vec::new();
    ROUTED.with(|r| {
        let mut map = r.borrow_mut();
        let keys: Vec<(u64, NodeId)> = map.keys().copied().filter(|&(i, _)| i == inst).collect();
        for key in keys {
            if let Some(mut entry) = map.remove(&key) {
                entry.cancel_all();
                cleared.push(key.1);
            }
        }
    });
    for node in cleared {
        remove_owner_contributions(inst, node, None);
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
        let callback = Closure::<dyn FnMut()>::new(move || {
            let fired = TIMERS.with(|t| t.borrow_mut().remove(&token));
            drop(fired);
            settle_exit(token);
        });
        let delay = timeout_ms.clamp(0.0, f64::from(i32::MAX)) as i32;
        match window.set_timeout_with_callback_and_timeout_and_arguments_0(
            callback.as_ref().unchecked_ref(),
            delay,
        ) {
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

fn launch_segment_on(
    el: &Element,
    segment: &PresenceSegment,
    id: &str,
    fill: PresenceFill,
    seek_ms: Option<f64>,
    scale: f64,
) -> Option<Animation> {
    if segment.mask.is_empty() {
        return None;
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
    launch_keyframes_with_timing(el, &keyframes, &easing, segment, id, fill, seek_ms, scale)
}

#[allow(clippy::too_many_arguments)]
fn launch_keyframes_with_timing(
    el: &Element,
    keyframes: &Array,
    easing: &str,
    segment: &PresenceSegment,
    id: &str,
    fill: PresenceFill,
    seek_ms: Option<f64>,
    scale: f64,
) -> Option<Animation> {
    let options = Object::new();
    set(&options, "id", &JsValue::from_str(id));
    set(&options, "duration", &JsValue::from_f64(segment.duration_ms()));
    set(&options, "delay", &JsValue::from_f64(segment.delay_ms()));
    set(&options, "easing", &JsValue::from_str(easing));
    let fill = match fill {
        PresenceFill::Backwards => "backwards",
        PresenceFill::Forwards => "forwards",
    };
    set(&options, "fill", &JsValue::from_str(fill));
    let anim = element_animate(el, keyframes, &options)?;
    if (scale - 1.0).abs() > 1e-6 {
        set(anim.unchecked_ref(), "playbackRate", &JsValue::from_f64(scale));
    }
    if let Some(t) = seek_ms {
        anim.set_current_time(Some(t));
    }
    Some(anim)
}

/// `(wrapper/decoration animations, optional backwards-cleanup onfinish closure)`.
type RoutedLaunch = (Vec<Animation>, Option<Closure<dyn FnMut()>>);

/// Launches `segment`'s opacity channel across `plan` via the shared multiplicative composer
/// (keeping `plan.wrappers` at `opacity: 1` so descendant `backdrop-filter` surfaces stay live),
/// returning `(wrapper/decoration animations, optional backwards-cleanup callback)`.
#[allow(clippy::too_many_arguments)]
fn launch_routed_opacity(
    inst: u64,
    node: NodeId,
    is_carry: bool,
    segment: &PresenceSegment,
    plan: &BackdropOpacityPlan,
    live: &HashMap<NodeId, Element>,
    fill: PresenceFill,
    seek_ms: Option<f64>,
    scale: f64,
) -> RoutedLaunch {
    let (stops, _) = segment.opacity_stops();
    let now_ms = nativeview_backend_web::performance_now_ms();
    let curve_easing = if stops.len() == 2 {
        segment.spec.easing
    } else {
        nativeview_motion::EasingCurve::Linear
    };
    let curve = OpacityCurve::single(
        now_ms - seek_ms.unwrap_or(0.0) / scale.max(1e-4),
        scale,
        OpacitySegment {
            delay_ms: segment.delay_ms(),
            duration_ms: segment.duration_ms(),
            iterations: 1.0,
            alternate: false,
            fill_forwards: fill == PresenceFill::Forwards,
            easing: curve_easing,
            stops: stops.iter().map(|&(o, v)| (f64::from(o), v)).collect(),
        },
    );

    let registered_any =
        register_plan_contributions(inst, node, is_carry, plan, |id| live.get(&id).cloned(), &curve);

    let mut anims = Vec::new();
    // Anchor `anims[0]` to `plan.wrappers[0]` (`node` itself) at `opacity: 1` for `segment`'s
    // exact timing so `elapsed_ms` and `settle_after` observe this ancestor's own timeline.
    for &wid in &plan.wrappers {
        let Some(wel) = live.get(&wid) else { continue };
        let keyframes = Array::new();
        for offset in [0.0, 1.0] {
            let obj = Object::new();
            set(&obj, "offset", &JsValue::from_f64(offset));
            set(&obj, "opacity", &JsValue::from_str("1"));
            keyframes.push(&obj);
        }
        if let Some(a) = launch_keyframes_with_timing(
            wel,
            &keyframes,
            "linear",
            segment,
            PRESENCE_ROUTED_ID,
            fill,
            seek_ms,
            scale,
        ) {
            anims.push(a);
        }
    }
    let mut on_finish = None;
    if fill == PresenceFill::Backwards
        && registered_any
        && let Some(sentinel) = anims.first()
    {
        let cb: Closure<dyn FnMut()> = Closure::new(move || {
            remove_owner_contributions(inst, node, Some(is_carry));
        });
        sentinel.set_onfinish(Some(cb.as_ref().unchecked_ref()));
        on_finish = Some(cb);
    }
    if !registered_any {
        for a in anims.drain(..) {
            a.cancel();
        }
        on_finish = None;
    }
    (anims, on_finish)
}

/// Replaces `node`/`el`'s presence animation with `segment` (and optional layered `carry`),
/// optionally routing `Channel::Opacity` through `backdrop_plan` so descendant `backdrop-filter`
/// surfaces stay live; reports `settle` when the primary segment finishes.
#[allow(clippy::too_many_arguments)]
pub(super) fn animate(
    inst: u64,
    node: NodeId,
    el: &Element,
    segment: &PresenceSegment,
    fill: PresenceFill,
    settle: Option<ExitToken>,
    carry: Option<&(PresenceSegment, f64)>,
    backdrop_plan: Option<(&BackdropOpacityPlan, &HashMap<NodeId, Element>)>,
) {
    cancel_return(el);
    let old_primary = animations_by_id(el, PRESENCE_ANIMATION_ID);
    let old_carry = animations_by_id(el, PRESENCE_CARRY_ANIMATION_ID);
    let scale = f64::from(MotionValues::global().time_scale().max(1e-4));

    let op_bit = ChannelMask::of(Channel::Opacity);
    let mut next_routed = RoutedAnims::default();

    // Launch replacements BEFORE cancelling previous animations so no frame flashes unstyled.
    let (primary_el_seg, primary_routed, primary_cb) = match backdrop_plan {
        Some((plan, live)) if segment.mask.contains(Channel::Opacity) => {
            let (routed, cb) =
                launch_routed_opacity(inst, node, false, segment, plan, live, fill, None, scale);
            if routed.is_empty() {
                (*segment, Vec::new(), None)
            } else {
                (PresenceSegment { mask: segment.mask.without(op_bit), ..*segment }, routed, cb)
            }
        }
        _ => (*segment, Vec::new(), None),
    };
    let has_routed_primary = !primary_routed.is_empty();
    next_routed.primary = primary_routed;
    next_routed.primary_on_finish = primary_cb;
    let primary_anim = launch_segment_on(el, &primary_el_seg, PRESENCE_ANIMATION_ID, fill, None, scale);

    let mut has_routed_carry = false;
    if let Some((carry_seg, seek_ms)) = carry {
        let (carry_el_seg, carry_routed, carry_cb) = match backdrop_plan {
            Some((plan, live)) if carry_seg.mask.contains(Channel::Opacity) => {
                let (routed, cb) = launch_routed_opacity(
                    inst,
                    node,
                    true,
                    carry_seg,
                    plan,
                    live,
                    PresenceFill::Backwards,
                    Some(*seek_ms),
                    scale,
                );
                if routed.is_empty() {
                    (*carry_seg, Vec::new(), None)
                } else {
                    (PresenceSegment { mask: carry_seg.mask.without(op_bit), ..*carry_seg }, routed, cb)
                }
            }
            _ => (*carry_seg, Vec::new(), None),
        };
        has_routed_carry = !carry_routed.is_empty();
        next_routed.carry = carry_routed;
        next_routed.carry_on_finish = carry_cb;
        let _ = launch_segment_on(
            el,
            &carry_el_seg,
            PRESENCE_CARRY_ANIMATION_ID,
            PresenceFill::Backwards,
            Some(*seek_ms),
            scale,
        );
    }

    // Cancel prior animations now that replacements are live.
    for old in old_primary.into_iter().chain(old_carry) {
        old.cancel();
    }
    ROUTED.with(|r| {
        let mut map = r.borrow_mut();
        let prev = if next_routed.primary.is_empty() && next_routed.carry.is_empty() {
            map.remove(&(inst, node))
        } else {
            map.insert((inst, node), next_routed)
        };
        if let Some(mut old) = prev {
            old.cancel_all();
        }
    });
    if !has_routed_primary {
        remove_owner_contributions(inst, node, Some(false));
    }
    if !has_routed_carry {
        remove_owner_contributions(inst, node, Some(true));
    }

    if let Some(token) = settle {
        let finished = primary_anim.as_ref().and_then(|a| a.finished().ok()).or_else(|| {
            ROUTED.with(|r| {
                r.borrow()
                    .get(&(inst, node))
                    .and_then(|e| e.primary.first())
                    .and_then(|a| a.finished().ok())
            })
        });
        let (duration, delay) = (segment.duration_ms(), segment.delay_ms());
        settle_after(token, finished, (duration + delay) / scale + SAFETY_MARGIN_MS);
    }
}

const RETURN_ID: &str = "nv-presence-return";

fn cancel_return(el: &Element) {
    for old in element_animations(el).filter(|a| a.id() == RETURN_ID) {
        old.cancel();
    }
}

fn timed_effect(anim: &Animation) -> Option<(web_sys::KeyframeEffect, web_sys::EffectTiming)> {
    if !anim.timeline()?.is_instance_of::<web_sys::DocumentTimeline>() {
        return None;
    }
    let effect = anim.effect()?.dyn_into::<web_sys::KeyframeEffect>().ok()?;
    let timing = effect.get_timing();
    let duration = timing.get_duration().as_f64()?;
    super::active_end(timing.get_delay()?, duration, timing.get_iterations()?)?;
    Some((effect, timing))
}

/// Tag only the finite document-timeline CSS effects emitted by this exit. A scroll
/// track or an unrelated animation on the same element must never delay removal.
pub(super) fn await_keyframes(
    el: &Element,
    token: ExitToken,
    timeout_ms: f64,
    accepts: &impl Fn(&str) -> bool,
) {
    cancel_return(el);
    let scale = f64::from(MotionValues::global().time_scale().max(1e-4));
    let id = format!("nv-presence-exit-{}", token.get());
    let finished = Array::new();
    for anim in element_animations(el) {
        let Some(name) = Reflect::get(&anim, &JsValue::from_str("animationName"))
            .ok()
            .and_then(|n| n.as_string())
        else {
            continue;
        };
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
pub(super) fn reverse_exit(el: &Element, token: ExitToken) {
    cancel_return(el);
    let scale = f64::from(MotionValues::global().time_scale().max(1e-4));
    let id = format!("nv-presence-exit-{}", token.get());
    for old in element_animations(el).filter(|a| a.id() == id) {
        let Some((effect, timing)) = timed_effect(&old) else { continue };
        let Some(time) = old.current_time().and_then(|t| {
            super::return_time(
                t,
                timing.get_delay()?,
                timing.get_duration().as_f64()?,
                timing.get_iterations()?,
            )
        }) else {
            continue;
        };
        let Ok(frames) = effect.get_keyframes() else { continue };
        set(&timing, "fill", &JsValue::from_str("none"));
        set(&timing, "id", &JsValue::from_str(RETURN_ID));
        if let Some(anim) = element_animate(el, &frames, &timing) {
            anim.set_current_time(Some(time));
            anim.set_playback_rate(-scale);
        }
    }
}
