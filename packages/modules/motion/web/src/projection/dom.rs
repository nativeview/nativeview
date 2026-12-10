//! `wasm32` DOM side of [`super::WebProjection`]: `getBoundingClientRect()` measurement,
//! `element.animate(...)` launches, cancellation with `currentTime` read-back, top-layer lifting
//! (`popover="manual"` / `position: fixed` + placeholder), and ghost marking. Event-driven only.

use std::cell::RefCell;

use js_sys::{Array, Function, Object, Reflect};
use nativeview_abi::hash::HashMap;
use nativeview_engine::LayoutRect;
use nativeview_store::{ChangeSet, NodeId, NodeStore};
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

use crate::waapi_dom::{element_animate, on_settled, prefers_reduced_motion};

use super::{ProjectionAnimation, WebProjection, PROJECTION_ANIMATION_ID};

/// An element lifted into the top layer for a shared-element flight.
struct Lifted {
    el: web_sys::HtmlElement,
    placeholder: web_sys::Element,
    style: Option<String>,
    popover: bool,
}

#[derive(Default)]
struct Running {
    animations: Vec<(NodeId, web_sys::Element, web_sys::Animation)>,
    lifted: HashMap<NodeId, Lifted>,
    ghosts: Vec<(web_sys::Element, Option<String>)>,
}

thread_local! {
    static RUNNING: RefCell<Running> = RefCell::new(Running::default());
}

/// Computed properties copied inline when an element is lifted, so the UA `[popover]` styles
/// (border, padding, Canvas colors, `overflow: auto`) never show through.
const KEEP: [&str; 21] = [
    "background-color", "background-image", "color", "padding-top", "padding-right",
    "padding-bottom", "padding-left", "border-top-width", "border-right-width",
    "border-bottom-width", "border-left-width", "border-top-style", "border-right-style",
    "border-bottom-style", "border-left-style", "border-top-color", "border-right-color",
    "border-bottom-color", "border-left-color", "overflow-x", "overflow-y",
];
/// Placement properties the in-flow placeholder copies.
const PLACE: [&str; 6] = ["margin", "flex", "grid-area", "align-self", "justify-self", "order"];

fn set(obj: &Object, key: &str, value: &JsValue) {
    let _ = Reflect::set(obj, &JsValue::from_str(key), value);
}

fn rect_of(el: &web_sys::Element) -> Option<LayoutRect> {
    if !el.is_connected() {
        return None;
    }
    let r = el.get_bounding_client_rect();
    let rect = LayoutRect { x: r.left() as f32, y: r.top() as f32, width: r.width() as f32, height: r.height() as f32 };
    (rect.width > 0.0 || rect.height > 0.0).then_some(rect)
}

fn now_ms() -> f64 {
    web_sys::window().and_then(|w| w.performance()).map_or(0.0, |p| p.now())
}

fn computed(el: &web_sys::Element) -> Option<web_sys::CssStyleDeclaration> {
    web_sys::window()?.get_computed_style(el).ok().flatten()
}

fn call0(target: &JsValue, method: &str) -> bool {
    Reflect::get(target, &JsValue::from_str(method))
        .ok()
        .and_then(|f| f.dyn_into::<Function>().ok())
        .is_some_and(|f| f.call0(target).is_ok())
}

fn lift(node: NodeId, el: &web_sys::Element, rect: LayoutRect, running: &mut Running) {
    let (Some(html), Some(parent), Some(doc)) =
        (el.dyn_ref::<web_sys::HtmlElement>(), el.parent_node(), el.owner_document())
    else {
        return;
    };
    let Some(cs) = computed(el) else {
        return;
    };
    let Ok(placeholder) = doc.create_element("div") else {
        return;
    };
    let mut ph = format!(
        "box-sizing:border-box;width:{}px;height:{}px;visibility:hidden;pointer-events:none;",
        rect.width, rect.height
    );
    for p in PLACE {
        if let Ok(v) = cs.get_property_value(p) {
            ph.push_str(&format!("{p}:{v};"));
        }
    }
    let _ = placeholder.set_attribute("style", &ph);
    let _ = placeholder.set_attribute("aria-hidden", "true");
    let _ = parent.insert_before(&placeholder, Some(el));
    let saved = el.get_attribute("style");
    let mut style = saved.clone().unwrap_or_default();
    for p in KEEP {
        if let Ok(v) = cs.get_property_value(p) {
            style.push_str(&format!(";{p}:{v}"));
        }
    }
    style.push_str(&format!(
        ";position:fixed;left:{}px;top:{}px;right:auto;bottom:auto;width:{}px;height:{}px;margin:0;box-sizing:border-box;max-width:none;max-height:none",
        rect.x, rect.y, rect.width, rect.height
    ));
    let _ = el.set_attribute("style", &style);
    let popover = Reflect::has(el, &JsValue::from_str("showPopover")).unwrap_or(false)
        && el.set_attribute("popover", "manual").is_ok()
        && call0(el, "showPopover");
    if !popover {
        let _ = el.set_attribute("style", &format!("{style};z-index:2147483647"));
    }
    running.lifted.insert(node, Lifted { el: html.clone(), placeholder, style: saved, popover });
}

fn unlift(l: Lifted) {
    if l.popover {
        call0(&l.el, "hidePopover");
        let _ = l.el.remove_attribute("popover");
    }
    match l.style {
        Some(s) => drop(l.el.set_attribute("style", &s)),
        None => drop(l.el.remove_attribute("style")),
    }
    l.placeholder.remove();
}

fn mark_ghost(el: &web_sys::Element, running: &mut Running) {
    running.ghosts.push((el.clone(), el.get_attribute("aria-hidden")));
    let _ = el.set_attribute("aria-hidden", "true");
    if let Some(h) = el.dyn_ref::<web_sys::HtmlElement>() {
        let _ = h.style().set_property("pointer-events", "none");
    }
}

/// Cancels every projection animation, restores lifted and ghost elements, and returns the
/// largest `currentTime` (seconds) among them.
fn stop_all() -> Option<f32> {
    RUNNING.with(|r| {
        let mut r = r.borrow_mut();
        let mut elapsed: Option<f64> = None;
        for (_, _, anim) in r.animations.drain(..) {
            if let Some(t) = anim.current_time() {
                elapsed = Some(elapsed.map_or(t, |e: f64| e.max(t)));
            }
            anim.cancel();
        }
        for (_, l) in r.lifted.drain() {
            unlift(l);
        }
        for (el, aria) in r.ghosts.drain(..) {
            match aria {
                Some(a) => drop(el.set_attribute("aria-hidden", &a)),
                None => drop(el.remove_attribute("aria-hidden")),
            }
            if let Some(h) = el.dyn_ref::<web_sys::HtmlElement>() {
                let _ = h.style().remove_property("pointer-events");
            }
        }
        elapsed.map(|ms| (ms / 1000.0) as f32)
    })
}

fn launch(el: &web_sys::Element, a: &ProjectionAnimation, running: &mut Running) {
    if a.promote
        && let Some(rect) = rect_of(el)
    {
        lift(a.node, el, rect, running);
    }
    if a.ghost {
        mark_ghost(el, running);
    }
    let keyframes = Array::new();
    for f in &a.frames {
        let obj = Object::new();
        set(&obj, "offset", &JsValue::from_f64(f64::from(f.offset)));
        set(&obj, "transform", &JsValue::from_str(&f.transform));
        set(&obj, "transformOrigin", &JsValue::from_str("50% 50%"));
        if let Some(r) = &f.border_radius {
            set(&obj, "borderRadius", &JsValue::from_str(r));
        }
        if let Some(o) = f.opacity {
            set(&obj, "opacity", &JsValue::from_f64(f64::from(o)));
        }
        if let Some(c) = &f.clip_path {
            set(&obj, "clipPath", &JsValue::from_str(c));
        }
        keyframes.push(&obj);
    }
    let options = Object::new();
    set(&options, "id", &JsValue::from_str(PROJECTION_ANIMATION_ID));
    set(&options, "duration", &JsValue::from_f64(a.duration_ms.max(1.0)));
    set(&options, "easing", &JsValue::from_str("linear"));
    set(&options, "fill", &JsValue::from_str(if a.hold { "forwards" } else { "none" }));
    let Some(anim) = element_animate(el, &keyframes, &options) else {
        return;
    };
    if !a.hold
        && (a.promote || a.ghost)
        && let Ok(finished) = anim.finished()
    {
        let node = a.node;
        let el = el.clone();
        let done = Closure::once_into_js(move |_: JsValue| restore_one(node, &el));
        on_settled(&finished, &done);
    }
    running.animations.push((a.node, el.clone(), anim));
}

/// Restores `node` after its animation finished (a cancelled animation was already restored).
fn restore_one(node: NodeId, el: &web_sys::Element) {
    RUNNING.with(|r| {
        let mut r = r.borrow_mut();
        if let Some(l) = r.lifted.remove(&node) {
            unlift(l);
        }
        if let Some(pos) = r.ghosts.iter().position(|(g, _)| g == el) {
            let (g, aria) = r.ghosts.swap_remove(pos);
            match aria {
                Some(a) => drop(g.set_attribute("aria-hidden", &a)),
                None => drop(g.remove_attribute("aria-hidden")),
            }
            if let Some(h) = g.dyn_ref::<web_sys::HtmlElement>() {
                let _ = h.style().remove_property("pointer-events");
            }
        }
        r.animations.retain(|(n, _, _)| *n != node);
    });
}

fn launch_all(animations: &[ProjectionAnimation], element: impl Fn(NodeId) -> Option<web_sys::Element>) {
    RUNNING.with(|r| {
        let mut r = r.borrow_mut();
        for a in animations {
            if let Some(el) = element(a.node) {
                launch(&el, a, &mut r);
            }
        }
    });
}

/// Frame hook before the DOM changes: stop projection animations (reading their
/// `currentTime`), then advance the engine and apply the commit against the previous frame.
pub(crate) fn before_live_commit(proj: &WebProjection, store: &NodeStore, changes: &ChangeSet, live: &HashMap<NodeId, web_sys::Element>) {
    let elapsed = stop_all();
    proj.set_reduced_motion(prefers_reduced_motion());
    proj.before_commit(store, changes, now_ms(), elapsed, &|id| live.get(&id).and_then(rect_of));
}

/// Frame hook after the DOM is reconciled: measure, plan, and launch before paint.
pub(crate) fn after_live_commit(proj: &WebProjection, store: &NodeStore, live: &HashMap<NodeId, web_sys::Element>) {
    let animations = proj.after_commit(store, &|id| live.get(&id).and_then(rect_of));
    launch_all(&animations, |id| live.get(&id).cloned());
}

/// Relaunches every projection animation from the engine's current state on the elements
/// already animating (scrub / release commands between commits).
pub(crate) fn relaunch(proj: &WebProjection, cmd: nativeview_motion::projection::ProjectionCommand) -> bool {
    let elements: Vec<(NodeId, web_sys::Element)> =
        RUNNING.with(|r| r.borrow().animations.iter().map(|(n, e, _)| (*n, e.clone())).collect());
    let elapsed = stop_all();
    let applied = proj.advance_and_apply(now_ms(), elapsed, cmd);
    let animations = proj.plan();
    launch_all(&animations, |id| elements.iter().find(|(n, _)| *n == id).map(|(_, e)| e.clone()));
    applied
}
