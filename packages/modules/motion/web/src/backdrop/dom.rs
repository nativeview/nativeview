//! `wasm32` declarative `Visual::opacity` router for backdrop-safe ancestor fades.

use std::cell::RefCell;

use js_sys::{Array, Object};
use nativeview_abi::hash::HashMap;
use nativeview_backend_web::performance_now_ms;
use nativeview_backend_web::table_system::has_registered_backdrop_probes;
use nativeview_motion::{
    resolve_transition_for, EasingCurve, Motion, MotionValues, SpringState, TransitionProperty,
    TransitionSpec, Transitions,
};
use nativeview_physics::{sample_spring_waapi_stops, WaapiStop};
use nativeview_store::{NodeId, NodeStore};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{Animation, Element};

use crate::waapi_dom::{element_animate, element_hold, set};

use super::compose::{OpacityCurve, OpacitySegment};
pub(crate) use super::registry::{
    register_plan_contributions, remove_owner_contributions, remove_target_and_owner,
    reset_targets, set_surface_time_scale,
};
use super::{authored_opacity, plan_backdrop_opacity_route, BackdropOpacityPlan};

const MAX_STOPS: usize = 64;

thread_local! {
    static DECLARATIVE: RefCell<HashMap<u64, HashMap<NodeId, RoutedDeclarative>>> = RefCell::default();
    static DECL_SERIAL: RefCell<u64> = const { RefCell::new(0) };
}

fn next_serial() -> u64 {
    DECL_SERIAL.with(|s| {
        let mut v = s.borrow_mut();
        *v = v.wrapping_add(1);
        *v
    })
}

struct RoutedDeclarative {
    serial: u64,
    opacity: f32,
    plan: BackdropOpacityPlan,
    /// Active curve so mid-flight retargets or plan changes sample live opacity instead of snapping.
    curve: OpacityCurve,
    wrapper_holds: Vec<Animation>,
    /// Sentinel timing track on `root_el` (`opacity: 1 -> 1`, `fill: "backwards"`) firing cleanup
    /// once a declarative fade-in back to `1.0` completes.
    sentinel: Option<Animation>,
    on_finish: Option<Closure<dyn FnMut()>>,
}

impl Drop for RoutedDeclarative {
    fn drop(&mut self) {
        if self.on_finish.is_some()
            && let Some(sentinel) = self.sentinel.as_ref()
        {
            sentinel.set_onfinish(None);
        }
        for a in self.sentinel.take().into_iter().chain(self.wrapper_holds.drain(..)) {
            a.cancel();
        }
    }
}

fn build_transition_curve(
    from: f32,
    to: f32,
    spec: TransitionSpec,
    reduced: bool,
    fill_forwards: bool,
    now_ms: f64,
) -> Option<(OpacityCurve, f64, f64)> {
    let spec = if reduced && spec.reduced_motion_instant {
        TransitionSpec::new(spec.property, 0).easing(EasingCurve::Linear)
    } else {
        spec
    };
    let scale = f64::from(MotionValues::global().time_scale().max(1e-4));
    let (duration_ms, easing, stops) = if let EasingCurve::Spring(s) = spec.easing {
        let state = SpringState::new(0.0, 1.0);
        let mut buf = [WaapiStop::default(); MAX_STOPS];
        let (n, dur_s) = sample_spring_waapi_stops(&state, &s, &mut buf);
        let stops = buf[..n.max(2)]
            .iter()
            .map(|st| (f64::from(st.offset), (from + (to - from) * st.value).clamp(0.0, 1.0)))
            .collect();
        (f64::from(dur_s) * 1000.0, EasingCurve::Linear, stops)
    } else {
        (f64::from(spec.duration_ms.0), spec.easing, vec![(0.0, from), (1.0, to)])
    };
    let delay_ms = f64::from(spec.delay_ms.0);
    if duration_ms <= 0.0 && delay_ms <= 0.0 {
        return None;
    }
    let curve = OpacityCurve::single(
        now_ms,
        scale,
        OpacitySegment {
            delay_ms,
            duration_ms,
            iterations: 1.0,
            alternate: false,
            fill_forwards,
            easing,
            stops,
        },
    );
    Some((curve, duration_ms, delay_ms))
}

fn launch_sentinel(el: &Element, duration_ms: f64, delay_ms: f64) -> Option<Animation> {
    if duration_ms <= 0.0 && delay_ms <= 0.0 {
        return None;
    }
    let frames = Array::new_with_length(2);
    for (i, off) in [0.0, 1.0].into_iter().enumerate() {
        let obj = Object::new();
        set(&obj, "offset", &JsValue::from_f64(off));
        set(&obj, "opacity", &JsValue::from_str("1"));
        frames.set(i as u32, obj.into());
    }
    let opts = Object::new();
    set(&opts, "duration", &JsValue::from_f64(duration_ms));
    set(&opts, "delay", &JsValue::from_f64(delay_ms));
    set(&opts, "easing", &JsValue::from_str("linear"));
    set(&opts, "fill", &JsValue::from_str("backwards"));
    let scale = f64::from(MotionValues::global().time_scale().max(1e-4));
    let anim = element_animate(el, &frames, &opts)?;
    if (scale - 1.0).abs() > 1e-6 {
        set(anim.unchecked_ref(), "playbackRate", &JsValue::from_f64(scale));
    }
    Some(anim)
}

fn hold_wrappers(plan: &BackdropOpacityPlan, live: &HashMap<NodeId, Element>) -> Vec<Animation> {
    let mut holds = Vec::with_capacity(plan.wrappers.len());
    for &wid in &plan.wrappers {
        if let Some(wel) = live.get(&wid) {
            let one = Object::new();
            set(&one, "opacity", &JsValue::from_str("1"));
            if let Some(h) = element_hold(wel, &one) {
                holds.push(h);
            }
        }
    }
    holds
}

fn finish_declarative_fade_in(inst: u64, node: NodeId, serial: u64) {
    let mut should_clear = false;
    let _ = DECLARATIVE.try_with(|m| {
        let Ok(mut map) = m.try_borrow_mut() else { return };
        if let Some(state) = map.get_mut(&inst)
            && state.get(&node).is_some_and(|r| r.serial == serial)
        {
            state.remove(&node);
            should_clear = true;
            if state.is_empty() {
                map.remove(&inst);
            }
        }
    });
    if should_clear {
        remove_owner_contributions(inst, node, None);
    }
}

/// Synchronizes declarative `Visual::opacity` fades on ancestors containing backdrop-filter
/// descendants (skipping nodes whose opacity is driven by `WebPresence` or `MotionValue`).
pub(crate) fn sync_declarative(
    inst: u64,
    store: &NodeStore,
    live: &HashMap<NodeId, Element>,
    skip: impl Fn(NodeId) -> bool,
) {
    let has_any_active = DECLARATIVE.with(|m| m.borrow().get(&inst).is_some_and(|s| !s.is_empty()));
    if !has_any_active
        && !nativeview_tables::usage::filter_used()
        && !has_registered_backdrop_probes()
    {
        return;
    }
    let reduced = nativeview_backend_web::table_system::reduce_animations::prefers_reduce_animations();
    let now_ms = performance_now_ms();
    let mut stale_owners: Vec<NodeId> = Vec::new();

    DECLARATIVE.with(|m| {
        let mut map = m.borrow_mut();
        let state = map.entry(inst).or_default();
        state.retain(|&node, _| {
            let keep = store.is_live(node) && live.contains_key(&node) && !skip(node);
            if !keep {
                stale_owners.push(node);
            }
            keep
        });
        let mut candidates: Vec<NodeId> = Vec::new();
        for &node in live.keys() {
            if store.is_live(node)
                && !skip(node)
                && (authored_opacity(store, node) < 1.0 - 1e-4 || state.contains_key(&node))
            {
                candidates.push(node);
            }
        }
        for node in candidates {
            let target_op = authored_opacity(store, node);
            let Some(plan) = plan_backdrop_opacity_route(store, node) else {
                if state.remove(&node).is_some() {
                    stale_owners.push(node);
                }
                continue;
            };
            // Keep unchanged active fades (including in-flight `0 -> 1` fade-ins whose `on_finish`
            // removes the entry on settle) alive across unrelated commits.
            if let Some(prev) = state.get(&node)
                && (prev.opacity - target_op).abs() < 1e-4
                && prev.plan == plan
            {
                continue;
            }
            let Some(root_el) = live.get(&node) else {
                if state.remove(&node).is_some() {
                    stale_owners.push(node);
                }
                continue;
            };
            let trans_spec = store
                .try_row::<Motion>(node)
                .and_then(|m| store.resource::<Transitions>(m.transitions()))
                .and_then(|specs| resolve_transition_for(specs.iter(), TransitionProperty::Opacity));
            let from_op = state.get(&node).map_or(1.0, |r| r.curve.eval_at(now_ms));
            let serial = next_serial();

            if target_op >= 1.0 - 1e-4 {
                if let Some(spec) = trans_spec
                    && (from_op - 1.0).abs() > 1e-4
                    && let Some((curve, dur_ms, delay_ms)) =
                        build_transition_curve(from_op, 1.0, spec, reduced, false, now_ms)
                    && let Some(sentinel) = launch_sentinel(root_el, dur_ms, delay_ms)
                {
                    let wrapper_holds = hold_wrappers(&plan, live);
                    register_plan_contributions(inst, node, false, &plan, |id| live.get(&id).cloned(), &curve);
                    let cb: Closure<dyn FnMut()> =
                        Closure::new(move || finish_declarative_fade_in(inst, node, serial));
                    sentinel.set_onfinish(Some(cb.as_ref().unchecked_ref()));
                    state.insert(
                        node,
                        RoutedDeclarative {
                            serial,
                            opacity: 1.0,
                            plan,
                            curve,
                            wrapper_holds,
                            sentinel: Some(sentinel),
                            on_finish: Some(cb),
                        },
                    );
                } else {
                    state.remove(&node);
                    remove_owner_contributions(inst, node, None);
                }
                continue;
            }

            let wrapper_holds = hold_wrappers(&plan, live);
            let curve = trans_spec
                .filter(|_| (from_op - target_op).abs() > 1e-4)
                .and_then(|spec| build_transition_curve(from_op, target_op, spec, reduced, true, now_ms))
                .map_or(OpacityCurve::Static(target_op), |(c, _, _)| c);
            register_plan_contributions(inst, node, false, &plan, |id| live.get(&id).cloned(), &curve);
            state.insert(
                node,
                RoutedDeclarative {
                    serial,
                    opacity: target_op,
                    plan,
                    curve,
                    wrapper_holds,
                    sentinel: None,
                    on_finish: None,
                },
            );
        }
        if state.is_empty() {
            map.remove(&inst);
        }
    });

    for node in stale_owners {
        remove_owner_contributions(inst, node, None);
    }
}

pub(crate) fn remove_node(inst: u64, node: NodeId) {
    DECLARATIVE.with(|m| {
        if let Some(state) = m.borrow_mut().get_mut(&inst) {
            state.remove(&node);
        }
    });
    remove_target_and_owner(inst, node);
}

pub(crate) fn reset(inst: u64) {
    DECLARATIVE.with(|m| {
        m.borrow_mut().remove(&inst);
    });
    reset_targets(inst);
}
