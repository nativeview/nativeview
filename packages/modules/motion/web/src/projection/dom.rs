//! `wasm32` DOM side of [`super::WebProjection`]: `getBoundingClientRect()` measurement,
//! `element.animate(...)` launches, cancellation with `currentTime` read-back, and the `finish`
//! listeners that restore lifted and ghost elements ([`super::lift`]). Event-driven only.
//!
//! Every [`super::WebProjection`] keeps its running state in a thread-local registry under its
//! id, so surfaces never cancel or restore each other's animations. A `finish` listener is owned
//! by its entry and cleared before the animation is cancelled (a cancelled animation never
//! fires it), and checks the launch serial, so a replaced flight is never restored by a stale
//! one.

use std::cell::RefCell;

use js_sys::{Array, Object};
use nativeview_abi::hash::HashMap;
use nativeview_backend_web::performance_now_ms;
use nativeview_engine::LayoutRect;
use nativeview_motion::projection::{read_layout_projection, LayoutAnimMode, ProjectionCommand};
use nativeview_store::{ChangeSet, NodeId, NodeStore};
use nativeview_tables::tables::Transform;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use web_sys::{AddEventListenerOptions, Animation, AnimationPlayState, Document, Element, EventTarget};

use crate::waapi_dom::{call0, element_animate, element_hold, set};
use nativeview_backend_web::table_system::reduce_animations::prefers_reduce_animations as prefers_reduced_motion;

use super::lift::{mark_ghost, unmark_ghost, Lifted};
use super::placeholder::{build_placeholder_spec, nearest_container_ancestor, PlaceholderSpec};
use super::{ProjectionAnimation, WebProjection, PROJECTION_ANIMATION_ID};

/// One launched projection animation.
struct Entry {
    node: NodeId,
    anim: Animation,
    duration_ms: f64,
    /// `fill: "forwards"`: kept until the next commit.
    hold: bool,
    /// Still lifted once finished.
    hold_promote: bool,
    serial: u64,
    on_finish: Option<Closure<dyn FnMut()>>,
}

impl Entry {
    fn cancel(self) {
        if self.on_finish.is_some() {
            self.anim.set_onfinish(None);
        }
        self.anim.cancel();
    }

    /// `currentTime` while the animation is still playing (holds and finished animations carry
    /// no flight time, whatever their quantized `currentTime` says).
    fn playing_ms(&self) -> Option<f64> {
        if self.duration_ms <= 0.0 || self.anim.play_state() != AnimationPlayState::Running {
            return None;
        }
        let t = self.anim.current_time()?;
        // A newly launched WAAPI animation whose startTime is still pending or hasn't ticked a
        // compositor frame reports `currentTime == 0.0`. Returning `None` lets the engine advance
        // by scaled wall time instead of stalling forever under 60fps sibling commits.
        (t.is_finite() && t > 0.0 && t < self.duration_ms).then_some(t)
    }
}

/// Capture-phase passive `scroll` listener on a document, kept alive only while at least one
/// element of this surface is lifted into the top layer (`position: fixed` / `popover`).
struct ScrollListener {
    doc: Document,
    closure: Closure<dyn FnMut()>,
}

impl ScrollListener {
    fn attach(inst: u64, doc: Document) -> Option<Self> {
        let closure: Closure<dyn FnMut()> = Closure::new(move || on_scroll(inst));
        let opts = AddEventListenerOptions::new();
        opts.set_capture(true);
        opts.set_passive(true);
        let target: &EventTarget = doc.as_ref();
        target
            .add_event_listener_with_callback_and_add_event_listener_options(
                "scroll",
                closure.as_ref().unchecked_ref(),
                &opts,
            )
            .ok()?;
        Some(Self { doc, closure })
    }
}

impl Drop for ScrollListener {
    fn drop(&mut self) {
        let target: &EventTarget = self.doc.as_ref();
        let _ = target.remove_event_listener_with_callback_and_bool(
            "scroll",
            self.closure.as_ref().unchecked_ref(),
            true,
        );
    }
}

#[derive(Default)]
struct Running {
    state: std::sync::Weak<std::sync::Mutex<super::State>>,
    serial: u64,
    entries: Vec<Entry>,
    lifted: HashMap<NodeId, Lifted>,
    ghosts: HashMap<NodeId, Element>,
    /// Tracked nodes' elements as of the last commit (scrub / release relaunches target them).
    elements: HashMap<NodeId, Element>,
    /// Pre-computed responsive/state placeholder specs & lifted overrides as of the last commit.
    specs: HashMap<NodeId, PlaceholderSpec>,
    /// Active while `lifted` is non-empty so window and nested scroll containers carry lifted
    /// flights with their in-flow placeholders.
    scroll_listener: Option<ScrollListener>,
}

impl Running {
    /// Cancels every animation; returns the largest `currentTime` (seconds) of those still
    /// playing (`None` when none was: the engine then advances by wall time).
    fn cancel_animations(&mut self) -> Option<f32> {
        let mut elapsed: Option<f64> = None;
        for e in self.entries.drain(..) {
            if let Some(t) = e.playing_ms() {
                elapsed = Some(elapsed.map_or(t, |x| x.max(t)));
            }
            e.cancel();
        }
        elapsed.map(|ms| (ms / 1000.0) as f32)
    }

    fn sync_scroll_listener(&mut self, inst: u64) {
        let desired = self.lifted.values().find_map(Lifted::document);
        match (&self.scroll_listener, desired) {
            (Some(cur), Some(doc)) if cur.doc == doc => {}
            (_, Some(doc)) => {
                self.scroll_listener = ScrollListener::attach(inst, doc);
            }
            (_, None) => {
                self.scroll_listener = None;
            }
        }
    }

    fn restore(&mut self, node: NodeId) {
        if let Some(l) = self.lifted.remove(&node) {
            l.unlift();
        }
        if let Some(g) = self.ghosts.remove(&node) {
            unmark_ghost(&g);
        }
        if self.lifted.is_empty() {
            self.scroll_listener = None;
        }
    }

    fn restore_all(&mut self) {
        self.scroll_listener = None;
        for (_, l) in self.lifted.drain() {
            l.unlift();
        }
        for (_, g) in self.ghosts.drain() {
            unmark_ghost(&g);
        }
    }
}

thread_local! {
    static INSTANCES: RefCell<HashMap<u64, Running>> = RefCell::default();
}

fn take(id: u64) -> Option<Running> {
    INSTANCES.with(|m| m.borrow_mut().remove(&id))
}

/// Stores `r` as instance `id`'s state; state a re-entrant call stored meanwhile is cancelled.
fn put(id: u64, r: Running) {
    if let Some(mut nested) = INSTANCES.with(|m| m.borrow_mut().insert(id, r)) {
        nested.cancel_animations();
        nested.restore_all();
    }
}

/// Runs `f` on instance `id`'s state, taken out of the registry meanwhile: DOM calls that
/// dispatch events synchronously (`showPopover()` fires `beforetoggle`) may re-enter the
/// projection while no borrow is held.
fn with<R>(id: u64, f: impl FnOnce(&mut Running) -> R) -> R {
    let mut r = take(id).unwrap_or_default();
    let out = f(&mut r);
    put(id, r);
    out
}

/// Cancels instance `id`'s animations, restores its elements, and drops its state.
pub(super) fn forget(id: u64) {
    if let Some(mut r) = take(id) {
        r.cancel_animations();
        r.restore_all();
    }
}

fn rect_of(el: &Element) -> Option<LayoutRect> {
    if !el.is_connected() {
        return None;
    }
    let r = el.get_bounding_client_rect();
    let rect = LayoutRect { x: r.left() as f32, y: r.top() as f32, width: r.width() as f32, height: r.height() as f32 };
    (rect.width > 0.0 || rect.height > 0.0).then_some(rect)
}

/// Runs `f` with a measurement of layout boxes: the authored transforms of tracked nodes are
/// held at `none` meanwhile (the engine applies them itself, so a measured box must not include
/// them). Non-shared `layout` / `layout_position` nodes additionally neutralize transformed
/// ancestors (such as sliding `Sheet`s, scaled `SheetPresenter`s, or 3D flip cards) so ancestor
/// transforms never trigger bogus FLIP layout flights, while shared-element (`Hero`) nodes retain
/// their visual viewport boxes across transformed containers.
fn measure_layout<R>(
    proj: &WebProjection,
    store: &NodeStore,
    live: &HashMap<NodeId, Element>,
    f: impl FnOnce(&dyn Fn(NodeId) -> Option<LayoutRect>) -> R,
) -> R {
    let mut neutral: Vec<Animation> = Vec::new();
    let mut shared_nodes: Vec<NodeId> = Vec::new();
    let mut layout_nodes: Vec<NodeId> = Vec::new();
    proj.for_each_tracked(|id, transformed| {
        if transformed && let Some(el) = live.get(&id) {
            let frame = Object::new();
            set(&frame, "transform", &JsValue::from_str("none"));
            neutral.extend(element_hold(el, &frame));
        }
        if read_layout_projection(store, id).is_some_and(|p| p.is_shared()) {
            shared_nodes.push(id);
        } else {
            layout_nodes.push(id);
        }
    });

    let mut rects: HashMap<NodeId, LayoutRect> = HashMap::default();
    for &id in &shared_nodes {
        if let Some(r) = live.get(&id).and_then(rect_of) {
            rects.insert(id, r);
        }
    }

    // Neutralize transformed ancestors while measuring non-shared layout-projection nodes so
    // ancestor transform animations (e.g. Sheet slide-up) match native transform-free layout boxes.
    let mut anc_neutral: Vec<Animation> = Vec::new();
    if !layout_nodes.is_empty() {
        let mut seen_ancs: Vec<NodeId> = Vec::new();
        for &id in &layout_nodes {
            let mut cur = store.parent(id);
            while let Some(anc) = cur {
                if !seen_ancs.contains(&anc) {
                    seen_ancs.push(anc);
                    if store.has::<Transform>(anc) && let Some(el) = live.get(&anc) {
                        let frame = Object::new();
                        set(&frame, "transform", &JsValue::from_str("none"));
                        anc_neutral.extend(element_hold(el, &frame));
                    }
                }
                cur = store.parent(anc).filter(|&p| p != anc);
            }
        }
        for &id in &layout_nodes {
            if let Some(r) = live.get(&id).and_then(rect_of) {
                rects.insert(id, r);
            }
            if read_layout_projection(store, id)
                .is_some_and(|p| p.mode == LayoutAnimMode::LocalPosition)
                && let Some(parent) = store.parent(id)
                && !rects.contains_key(&parent)
                && let Some(r) = live.get(&parent).and_then(rect_of)
            {
                rects.insert(parent, r);
            }
        }
    }

    for a in anc_neutral {
        a.cancel();
    }
    for a in neutral {
        a.cancel();
    }
    f(&|id| rects.get(&id).copied())
}

fn keyframes(a: &ProjectionAnimation) -> Array {
    let out = Array::new();
    // A zero-duration hold has one keyframe: its end (an explicit `offset: 0` would let the
    // browser synthesize the end from the underlying style).
    let frames = if a.duration_ms > 0.0 { &a.frames[..] } else { &a.frames[a.frames.len().saturating_sub(1)..] };
    for f in frames {
        let obj = Object::new();
        if a.duration_ms > 0.0 {
            set(&obj, "offset", &JsValue::from_f64(f64::from(f.offset)));
        }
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
        out.push(&obj);
    }
    out
}

/// Capture-phase `scroll` handler for instance `inst`: re-pins every lifted element's fixed
/// viewport box to its in-flow placeholder so window and nested-container scrolling carry
/// shared-element flights smoothly without snapping on settle.
fn on_scroll(inst: u64) {
    let Some(mut r) = take(inst) else {
        return;
    };
    let mut moved = false;
    for lift in r.lifted.values_mut() {
        moved |= lift.sync_to_placeholder();
    }
    if moved && let Some(state) = r.state.upgrade() {
        // Hold the new layout box and replace its inverse transform in one turn.
        // The current center and spring velocity stay in viewport coordinates.
        let elapsed = r.cancel_animations();
        let animations = {
            let mut st = state.lock().unwrap_or_else(|e| e.into_inner());
            st.set_time_scale(nativeview_motion::MotionValues::global().time_scale());
            st.advance(performance_now_ms(), elapsed);
            st.engine.refresh_rects(|id| r.lifted.get(&id).map(Lifted::rect));
            let _ = st.engine.drain_changed(|_| {});
            st.engine.drain_settled(|_| {});
            super::plan_projection(&st.engine)
        };
        launch_all(inst, &mut r, &animations);
    }
    put(inst, r);
}

/// `finish` of instance `inst`'s animation of `node` launched with `serial`.
fn finished(inst: u64, node: NodeId, serial: u64) {
    let Some(mut r) = take(inst) else {
        return;
    };
    settle_entry(inst, &mut r, node, serial);
    put(inst, r);
}

/// Restores what `node`'s animation launched with `serial` held while it ran.
fn settle_entry(inst: u64, r: &mut Running, node: NodeId, serial: u64) {
    let Some(pos) = r.entries.iter().position(|e| e.node == node && e.serial == serial) else {
        return;
    };
    let (hold, hold_promote) = (r.entries[pos].hold, r.entries[pos].hold_promote);
    if !hold_promote && let Some(l) = r.lifted.remove(&node) {
        l.unlift();
    }
    if hold {
        // The held pose (and a ghost's `inert`) stays until the next commit.
        let e = &mut r.entries[pos];
        e.anim.set_onfinish(None);
        e.on_finish = None;
    } else {
        if let Some(g) = r.ghosts.remove(&node) {
            unmark_ghost(&g);
        }
        r.entries.swap_remove(pos).anim.set_onfinish(None);
    }
    r.sync_scroll_listener(inst);
}

fn launch(inst: u64, serial: u64, r: &mut Running, el: &Element, a: &ProjectionAnimation) {
    if !a.promote {
        if let Some(l) = r.lifted.remove(&a.node) {
            l.unlift();
        }
    } else if !r.lifted.contains_key(&a.node)
        && let Some(rect) = a.layout
    {
        let fallback = PlaceholderSpec::default();
        let spec = r.specs.get(&a.node).unwrap_or(&fallback);
        if let Some(l) = Lifted::lift(el, rect, spec) {
            r.lifted.insert(a.node, l);
        }
    }
    if a.ghost {
        r.ghosts.entry(a.node).or_insert_with(|| mark_ghost(el));
    } else if let Some(g) = r.ghosts.remove(&a.node) {
        unmark_ghost(&g);
    }
    let options = Object::new();
    set(&options, "id", &JsValue::from_str(PROJECTION_ANIMATION_ID));
    set(&options, "duration", &JsValue::from_f64(a.duration_ms.max(0.0)));
    set(&options, "easing", &JsValue::from_str("linear"));
    set(&options, "fill", &JsValue::from_str(if a.hold { "forwards" } else { "none" }));
    let scale = f64::from(nativeview_motion::MotionValues::global().time_scale().max(1e-4));
    let Some(anim) = element_animate(el, &keyframes(a), &options) else {
        r.restore(a.node);
        return;
    };
    if (scale - 1.0).abs() > 1e-6 {
        set(anim.unchecked_ref(), "playbackRate", &JsValue::from_f64(scale));
    }
    if a.hold {
        call0(&anim, "persist");
    }
    let restores = (a.promote && !a.hold_promote) || (a.ghost && !a.hold);
    let on_finish = (a.duration_ms > 0.0 && restores).then(|| {
        let node = a.node;
        let c: Closure<dyn FnMut()> = Closure::new(move || finished(inst, node, serial));
        anim.set_onfinish(Some(c.as_ref().unchecked_ref()));
        c
    });
    r.entries.push(Entry {
        node: a.node,
        anim,
        duration_ms: a.duration_ms,
        hold: a.hold,
        hold_promote: a.hold_promote,
        serial,
        on_finish,
    });
}

/// Launches `animations` on the tracked elements, then restores lifts and ghosts no animation
/// claims any more.
fn launch_all(inst: u64, r: &mut Running, animations: &[ProjectionAnimation]) {
    r.serial += 1;
    let serial = r.serial;
    for a in animations {
        if let Some(el) = r.elements.get(&a.node).cloned() {
            launch(inst, serial, r, &el, a);
        }
    }
    let posed = |n: &NodeId, f: fn(&ProjectionAnimation) -> bool| animations.iter().any(|a| a.node == *n && f(a));
    let stale_lifts: Vec<NodeId> = r.lifted.keys().filter(|n| !posed(n, |a| a.promote)).copied().collect();
    for n in stale_lifts {
        if let Some(l) = r.lifted.remove(&n) {
            l.unlift();
        }
    }
    let stale_ghosts: Vec<NodeId> = r.ghosts.keys().filter(|n| !posed(n, |a| a.ghost)).copied().collect();
    for n in stale_ghosts {
        if let Some(g) = r.ghosts.remove(&n) {
            unmark_ghost(&g);
        }
    }
    r.sync_scroll_listener(inst);
}

/// Frame hook before the DOM changes: cancel projection animations (reading their
/// `currentTime`) and restore lifted and ghost elements, then advance the engine and apply the
/// commit against the previous frame.
pub(crate) fn before_live_commit(proj: &WebProjection, store: &NodeStore, changes: &ChangeSet, live: &HashMap<NodeId, Element>) {
    if proj.try_skip_commit(store, changes) {
        return;
    }
    let elapsed = with(proj.id(), |r| {
        let elapsed = r.cancel_animations();
        r.restore_all();
        elapsed
    });
    proj.set_reduced_motion(prefers_reduced_motion());
    proj.set_time_scale(nativeview_motion::MotionValues::global().time_scale());
    measure_layout(proj, store, live, |m| proj.before_commit(store, changes, performance_now_ms(), elapsed, m));
}

/// Computes an element's content-box `(width, height)` from its `clientWidth`/`clientHeight`
/// minus any authored `Layout` padding on `node`.
fn content_box_size(store: &NodeStore, node: Option<NodeId>, el: &Element, fallback_w: f32) -> (f32, f32) {
    let cw = el.client_width() as f32;
    let ch = el.client_height() as f32;
    let (mut pl, mut pr, mut pt, mut pb) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
    if let Some(nid) = node
        && let Some(l) = store.try_row::<nativeview_tables::tables::Layout>(nid)
    {
        let px_or_pct = |len: nativeview_store::Length| -> f32 {
            if len.is_points() {
                let v = len.value();
                if v.is_finite() { v.max(0.0) } else { 0.0 }
            } else if len.is_percent() {
                let v = len.value();
                if v.is_finite() { (v / 100.0 * fallback_w).max(0.0) } else { 0.0 }
            } else {
                0.0
            }
        };
        pt = px_or_pct(l.padding_top());
        pb = px_or_pct(l.padding_bottom());
        let ex_l = if l.padding_phys_left().is_finite() { l.padding_phys_left().max(0.0) } else { 0.0 };
        let ex_r = if l.padding_phys_right().is_finite() { l.padding_phys_right().max(0.0) } else { 0.0 };
        pl = px_or_pct(l.padding_left()) + ex_l;
        pr = px_or_pct(l.padding_right()) + ex_r;
    }
    ((cw - pl - pr).max(0.0), (ch - pt - pb).max(0.0))
}

fn viewport_size(doc: Option<&Document>) -> (f32, f32) {
    let Some(win) = doc.and_then(Document::default_view).or_else(web_sys::window) else {
        return (0.0, 0.0);
    };
    let vw = win.inner_width().ok().and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
    let vh = win.inner_height().ok().and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
    (if vw.is_finite() { vw.max(0.0) } else { 0.0 }, if vh.is_finite() { vh.max(0.0) } else { 0.0 })
}

/// Frame hook after the DOM is reconciled: measure, plan, and launch before paint.
pub(crate) fn after_live_commit(proj: &WebProjection, store: &NodeStore, live: &HashMap<NodeId, Element>) {
    if proj.take_skipped_commit() {
        return;
    }
    let animations = measure_layout(proj, store, live, |m| proj.after_commit(store, m));
    let inst = proj.id();
    let doc = live.values().next().and_then(|el| el.owner_document());
    let vp = viewport_size(doc.as_ref());
    with(inst, |r| {
        r.state = std::sync::Arc::downgrade(&proj.state);
        r.elements.clear();
        proj.for_each_tracked(|id, _| {
            if let Some(el) = live.get(&id) {
                r.elements.insert(id, el.clone());
            }
        });
        r.specs.clear();
        for a in animations.iter().filter(|a| a.promote) {
            let parent_node = store.parent(a.node);
            let parent_cb_w = live
                .get(&a.node)
                .and_then(|el| el.parent_element())
                .map(|p| {
                    let gp_w = p
                        .parent_element()
                        .map_or(vp.0, |gp| gp.client_width() as f32);
                    content_box_size(store, parent_node, &p, gp_w).0
                })
                .filter(|&w| w > 0.0)
                .or_else(|| a.layout.map(|r| r.width))
                .unwrap_or(0.0);
            let inline_container = nearest_container_ancestor(store, a.node, false)
                .and_then(|cid| live.get(&cid).map(|cel| content_box_size(store, Some(cid), cel, vp.0)));
            let size_container = nearest_container_ancestor(store, a.node, true)
                .and_then(|cid| live.get(&cid).map(|cel| content_box_size(store, Some(cid), cel, vp.0)));
            r.specs.insert(
                a.node,
                build_placeholder_spec(store, a.node, parent_cb_w, inline_container, size_container, vp),
            );
        }
        launch_all(inst, r, &animations);
    });
}

/// Replaces the projection animations from the engine's state after a scrub / release command
/// between commits (lifted elements stay lifted). Returns `false`, touching no animation, when
/// the command's element has no flight yet: the next commit applies it.
pub(crate) fn relaunch(proj: &WebProjection, cmd: ProjectionCommand) -> bool {
    if !proj.has_shared_flight(cmd.layout_id()) {
        proj.defer(cmd, performance_now_ms());
        return false;
    }
    let inst = proj.id();
    let elapsed = with(inst, Running::cancel_animations);
    proj.set_time_scale(nativeview_motion::MotionValues::global().time_scale());
    let applied = proj.advance_and_apply(performance_now_ms(), elapsed, cmd);
    let animations = proj.plan();
    with(inst, |r| launch_all(inst, r, &animations));
    applied
}
