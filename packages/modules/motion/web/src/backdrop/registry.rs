//! `wasm32` shared multiplicative target opacity registry and WAAPI color/opacity helpers for
//! backdrop-safe ancestor fades.
//!
//! All three Web opacity drivers (`Declarative`, `WebPresence`, `MotionValue`) register their
//! ancestor fade curves per `(surface_id, TargetSlot)` covering frontier targets (`opacity`),
//! solid wrapper scrims (`backgroundColor`/`borderColor`), and merged `[data-nv-glass-layer]`
//! decorations (`opacity`). Each slot receives GPU-composited WAAPI track(s) equal to
//! `own_opacity * prod(active_ancestors)`, so nested fading ancestors never clobber one another
//! with `composite: "replace"`.

use std::cell::RefCell;

use js_sys::{Array, Object};
use nativeview_abi::hash::HashMap;
use nativeview_abi::num::write_f32;
use nativeview_abi::ColorRgba;
use nativeview_backend_web::css::WriteCss;
use nativeview_backend_web::performance_now_ms;
use nativeview_store::NodeId;
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{Animation, Element};

use crate::waapi_dom::{element_animate, element_hold, set};

use super::compose::{compose_opacity_curves, ComposedTrack, OpacityCurve};
use super::{scale_color_alpha, BackdropOpacityPlan, WrapperColorFade};

/// Formats `c` as CSS color text into a new `String`.
pub(crate) fn css_color(c: ColorRgba) -> String {
    let mut s = String::new();
    c.write_css(&mut s);
    s
}

/// Formats `opacity` (clamped `0..=1`) into a `JsValue`.
pub(crate) fn opacity_js(v: f32) -> JsValue {
    let mut s = String::new();
    write_f32(&mut s, if v.is_finite() { v.clamp(0.0, 1.0) } else { 1.0 });
    JsValue::from_str(&s)
}

/// Builds one WAAPI keyframe object for `wc`'s alpha-scaled solid colors at opacity `factor`.
pub(crate) fn wrapper_color_frame(wc: &WrapperColorFade, factor: f32, offset: Option<f64>) -> Object {
    let obj = Object::new();
    if let Some(off) = offset {
        set(&obj, "offset", &JsValue::from_f64(off));
    }
    if let Some(bg) = wc.background {
        set(&obj, "backgroundColor", &JsValue::from_str(&css_color(scale_color_alpha(bg, factor))));
    }
    if let Some(bc) = wc.border_color {
        set(&obj, "borderColor", &JsValue::from_str(&css_color(scale_color_alpha(bc, factor))));
    }
    obj
}

/// Identifies a DOM slot managed by the shared multiplicative fade composer on one surface.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum TargetSlot {
    /// Frontier descendant element receiving composed `opacity`.
    Frontier(NodeId),
    /// Skipped wrapper element receiving composed alpha-scaled `backgroundColor`/`borderColor`.
    WrapperColor(NodeId),
    /// Direct `[data-nv-glass-layer]` decoration `idx` under skipped wrapper `NodeId`.
    GlassLayer(NodeId, usize),
}

impl TargetSlot {
    #[inline]
    fn node(self) -> NodeId {
        match self {
            Self::Frontier(n) | Self::WrapperColor(n) | Self::GlassLayer(n, _) => n,
        }
    }
}

#[derive(Clone, Copy)]
enum SlotMode {
    Opacity { own_opacity: f32 },
    WrapperColor(WrapperColorFade),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ContribKey {
    /// Active fade owned directly by `owner` (`is_carry` distinguishes Presence carry tracks).
    Active { owner: NodeId, is_carry: bool },
    /// Passive intermediate-wrapper opacity (`wrapper`) seeded by outer ancestor `seeder`.
    /// Removed automatically when `seeder` finishes or unmounts, and ignored whenever any
    /// `Active { owner: wrapper, .. }` contribution exists.
    PassiveSeed { seeder: NodeId, seeder_carry: bool, wrapper: NodeId },
}

impl ContribKey {
    #[inline]
    fn matches_owner(self, owner: NodeId, is_carry: Option<bool>) -> bool {
        match self {
            Self::Active { owner: o, is_carry: c } => o == owner && is_carry.is_none_or(|w| c == w),
            Self::PassiveSeed { seeder, seeder_carry, .. } => {
                seeder == owner && is_carry.is_none_or(|w| seeder_carry == w)
            }
        }
    }
}

struct TargetContrib {
    key: ContribKey,
    curve: OpacityCurve,
}

struct TargetFadeState {
    el: Element,
    mode: SlotMode,
    contribs: Vec<TargetContrib>,
    hold: Option<Animation>,
    tracks: Vec<Animation>,
}

impl Drop for TargetFadeState {
    fn drop(&mut self) {
        for a in self.tracks.drain(..).chain(self.hold.take()) {
            a.cancel();
        }
    }
}

impl TargetFadeState {
    fn recomposite(&mut self, now_ms: f64) {
        // Active owners supersede passive seeds for the same wrapper node; duplicate passive seeds
        // for the same wrapper (from multiple outer ancestors) are counted once.
        let mut active_owners: Vec<NodeId> = Vec::with_capacity(self.contribs.len());
        for c in &self.contribs {
            if let ContribKey::Active { owner, .. } = c.key
                && !active_owners.contains(&owner)
            {
                active_owners.push(owner);
            }
        }
        let mut seen_passive: Vec<NodeId> = Vec::new();
        let mut curves: Vec<&OpacityCurve> = Vec::with_capacity(self.contribs.len());
        for c in &self.contribs {
            match c.key {
                ContribKey::Active { .. } => curves.push(&c.curve),
                ContribKey::PassiveSeed { wrapper, .. } => {
                    if !active_owners.contains(&wrapper) && !seen_passive.contains(&wrapper) {
                        seen_passive.push(wrapper);
                        curves.push(&c.curve);
                    }
                }
            }
        }
        let own = match self.mode {
            SlotMode::Opacity { own_opacity } => own_opacity,
            SlotMode::WrapperColor(_) => 1.0,
        };
        let composed = compose_opacity_curves(own, &curves, now_ms);

        // Launch replacements BEFORE cancelling previous animations so no frame flashes.
        let next_hold = composed.hold.and_then(|factor| {
            let frame = match self.mode {
                SlotMode::Opacity { .. } => {
                    let obj = Object::new();
                    set(&obj, "opacity", &opacity_js(factor));
                    obj
                }
                SlotMode::WrapperColor(wc) => wrapper_color_frame(&wc, factor, None),
            };
            element_hold(&self.el, &frame)
        });
        let mut next_tracks = Vec::with_capacity(composed.tracks.len());
        for tr in &composed.tracks {
            if let Some(a) = launch_composed_track(&self.el, self.mode, tr) {
                next_tracks.push(a);
            }
        }
        let prev_hold = std::mem::replace(&mut self.hold, next_hold);
        let prev_tracks = std::mem::replace(&mut self.tracks, next_tracks);
        for a in prev_tracks.into_iter().chain(prev_hold) {
            a.cancel();
        }
    }
}

fn launch_composed_track(el: &Element, mode: SlotMode, tr: &ComposedTrack) -> Option<Animation> {
    let frames = Array::new_with_length(tr.stops.len() as u32);
    for (i, &(off, factor)) in tr.stops.iter().enumerate() {
        let obj = match mode {
            SlotMode::Opacity { .. } => {
                let obj = Object::new();
                set(&obj, "offset", &JsValue::from_f64(off));
                set(&obj, "opacity", &opacity_js(factor));
                obj
            }
            SlotMode::WrapperColor(wc) => wrapper_color_frame(&wc, factor, Some(off)),
        };
        frames.set(i as u32, obj.into());
    }
    let opts = Object::new();
    set(&opts, "duration", &JsValue::from_f64(tr.duration_ms.max(0.0)));
    set(&opts, "delay", &JsValue::from_f64(tr.delay_ms));
    set(&opts, "iterations", &JsValue::from_f64(tr.iterations));
    set(&opts, "easing", &JsValue::from_str(&tr.easing));
    set(&opts, "direction", &JsValue::from_str(if tr.alternate { "alternate" } else { "normal" }));
    set(&opts, "fill", &JsValue::from_str(tr.fill.as_str()));
    let anim = element_animate(el, &frames, &opts)?;
    if (tr.playback_rate - 1.0).abs() > 1e-6 {
        set(anim.unchecked_ref(), "playbackRate", &JsValue::from_f64(tr.playback_rate));
    }
    if tr.seek_ms > 0.0 {
        anim.set_current_time(Some(tr.seek_ms));
    }
    Some(anim)
}

thread_local! {
    static TARGET_REGISTRY: RefCell<HashMap<(u64, TargetSlot), TargetFadeState>> = RefCell::default();
}

fn upsert_slot(
    surface_id: u64,
    slot: TargetSlot,
    el: &Element,
    mode: SlotMode,
    key: ContribKey,
    curve: OpacityCurve,
    now_ms: f64,
) {
    TARGET_REGISTRY.with(|reg| {
        let mut map = reg.borrow_mut();
        let entry = map.entry((surface_id, slot)).or_insert_with(|| TargetFadeState {
            el: el.clone(),
            mode,
            contribs: Vec::new(),
            hold: None,
            tracks: Vec::new(),
        });
        entry.el = el.clone();
        entry.mode = mode;
        if let Some(existing) = entry.contribs.iter_mut().find(|c| c.key == key) {
            existing.curve = curve;
        } else {
            entry.contribs.push(TargetContrib { key, curve });
        }
        entry.recomposite(now_ms);
    });
}

/// Registers an ancestor `owner`'s full [`BackdropOpacityPlan`] (frontier targets, intermediate
/// passive seeds, solid `wrapper_colors`, and `[data-nv-glass-layer]` decorations) into the shared
/// multiplicative registry, returning `true` iff at least one frontier target was mounted.
#[allow(clippy::too_many_arguments)]
pub(crate) fn register_plan_contributions(
    surface_id: u64,
    owner: NodeId,
    is_carry: bool,
    plan: &BackdropOpacityPlan,
    resolve_el: impl Fn(NodeId) -> Option<Element>,
    curve: &OpacityCurve,
) -> bool {
    let now_ms = performance_now_ms();
    remove_owner_contributions(surface_id, owner, Some(is_carry));
    let active_key = ContribKey::Active { owner, is_carry };
    let mut registered_any = false;

    for (idx, &(tid, _)) in plan.targets.iter().enumerate() {
        let Some(tel) = resolve_el(tid) else { continue };
        let mode = SlotMode::Opacity { own_opacity: plan.own_opacity(idx) };
        upsert_slot(surface_id, TargetSlot::Frontier(tid), &tel, mode, active_key, curve.clone(), now_ms);
        for &(wid, wop) in &plan.wrapper_opacities {
            let seed_key = ContribKey::PassiveSeed { seeder: owner, seeder_carry: is_carry, wrapper: wid };
            upsert_slot(
                surface_id,
                TargetSlot::Frontier(tid),
                &tel,
                mode,
                seed_key,
                OpacityCurve::Static(wop),
                now_ms,
            );
        }
        registered_any = true;
    }

    for &wc in &plan.wrapper_colors {
        let Some(wel) = resolve_el(wc.node) else { continue };
        let mode = SlotMode::WrapperColor(wc);
        upsert_slot(surface_id, TargetSlot::WrapperColor(wc.node), &wel, mode, active_key, curve.clone(), now_ms);
        if let Some(&(_, wop)) = plan.wrapper_opacities.iter().find(|&&(w, _)| w == wc.node) {
            let seed_key = ContribKey::PassiveSeed { seeder: owner, seeder_carry: is_carry, wrapper: wc.node };
            upsert_slot(surface_id, TargetSlot::WrapperColor(wc.node), &wel, mode, seed_key, OpacityCurve::Static(wop), now_ms);
        }
    }

    for &wid in &plan.wrappers {
        let Some(wel) = resolve_el(wid) else { continue };
        let Ok(list) = wel.query_selector_all(":scope > [data-nv-glass-layer]") else { continue };
        let wop = plan.wrapper_opacities.iter().find(|&&(w, _)| w == wid).map(|&(_, op)| op);
        for i in 0..list.length() {
            if let Some(layer) = list.item(i).and_then(|n| n.dyn_into::<Element>().ok()) {
                let mode = SlotMode::Opacity { own_opacity: 1.0 };
                let slot = TargetSlot::GlassLayer(wid, i as usize);
                upsert_slot(surface_id, slot, &layer, mode, active_key, curve.clone(), now_ms);
                if let Some(op) = wop {
                    let seed_key = ContribKey::PassiveSeed { seeder: owner, seeder_carry: is_carry, wrapper: wid };
                    upsert_slot(surface_id, slot, &layer, mode, seed_key, OpacityCurve::Static(op), now_ms);
                }
            }
        }
    }

    registered_any
}

/// Removes all contributions owned (or passively seeded) by `(surface_id, owner)`, recompositing
/// remaining contributors or cancelling holds when no contributors remain.
pub(crate) fn remove_owner_contributions(surface_id: u64, owner: NodeId, is_carry: Option<bool>) {
    let now_ms = performance_now_ms();
    TARGET_REGISTRY.with(|reg| {
        let mut map = reg.borrow_mut();
        let mut empty = Vec::new();
        for (&(sid, slot), state) in map.iter_mut() {
            if sid != surface_id {
                continue;
            }
            let before = state.contribs.len();
            state.contribs.retain(|c| !c.key.matches_owner(owner, is_carry));
            if state.contribs.len() != before {
                if state.contribs.is_empty() {
                    empty.push((sid, slot));
                } else {
                    state.recomposite(now_ms);
                }
            }
        }
        for key in empty {
            map.remove(&key);
        }
    });
}

/// Updates `playbackRate` on all active composed animations for `surface_id` (called from
/// `MotionValueObserver::time_scale_changed`).
pub(crate) fn set_surface_time_scale(surface_id: u64, time_scale: f32) {
    let now_ms = performance_now_ms();
    let next_rate = f64::from(time_scale.max(1e-4));
    let rate_js = JsValue::from_f64(next_rate);
    TARGET_REGISTRY.with(|reg| {
        let Ok(mut map) = reg.try_borrow_mut() else { return };
        for (&(sid, _), state) in map.iter_mut() {
            if sid != surface_id {
                continue;
            }
            for c in &mut state.contribs {
                c.curve.rescale_at(now_ms, next_rate);
            }
            for anim in &state.tracks {
                set(anim.unchecked_ref(), "playbackRate", &rate_js);
            }
        }
    });
}

/// Removes all target slots attached to `node` and any contributions owned/seeded by `node`.
pub(crate) fn remove_target_and_owner(surface_id: u64, node: NodeId) {
    TARGET_REGISTRY.with(|reg| {
        reg.borrow_mut().retain(|&(sid, slot), _| sid != surface_id || slot.node() != node);
    });
    remove_owner_contributions(surface_id, node, None);
}

/// Clears all target contributions owned by `surface_id`.
pub(crate) fn reset_targets(surface_id: u64) {
    TARGET_REGISTRY.with(|reg| {
        reg.borrow_mut().retain(|&(sid, _), _| sid != surface_id);
    });
}
