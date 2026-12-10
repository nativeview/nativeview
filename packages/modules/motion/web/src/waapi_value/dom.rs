//! `wasm32` DOM driver: plays a [`MotionValues`] arena with `Element.animate(...)` only. Nothing
//! runs per frame: every trajectory change (`set`, `animate`, `cancel`, a follower retarget, a
//! finished animation) recompiles the affected bindings once, and completion arrives through the
//! last track's `finish` event.
//!
//! The backend owns every mounted element's `style` attribute
//! (`[INV:web-plugin-dom-ownership]`), so the driver never writes inline styles: resting values
//! are held by persisted zero-duration `fill: forwards` animations, which composite above the
//! backend's styles, and the transform composition (`translate` / `scale` / `rotate` over the
//! `--nv-mv-*` custom properties) is one such held animation per node.

use std::cell::RefCell;

use nativeview_abi::hash::HashMap;
use nativeview_abi::NodeId;
use nativeview_backend_web::microtask::enqueue_macrotask;
use nativeview_motion::value::{MotionChannel, MotionValueArena, MotionValueId, MotionValueObserver};
use nativeview_motion::MotionValues;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{Animation, Element};

use crate::waapi_dom::element_animate;

use super::{
    channel_css, compile_waapi_track, format_channel_value, ValueChain, WaapiDirection, WaapiFill,
    WaapiKeyframePlan, WaapiValue, TRANSFORM_PROPERTIES_CSS, TRANSFORM_STYLE,
};

/// Its address keys the driver's deferred binding retries in the macrotask queue.
static RETRY_OWNER: u8 = 0;

struct Running {
    root: MotionValueId,
    /// Compiled tracks (empty while the value rests).
    tracks: Vec<Animation>,
    /// Zero-duration animation holding the resting value.
    hold: Option<Animation>,
}

impl Running {
    fn cancel(self) {
        for anim in self.tracks.into_iter().chain(self.hold) {
            anim.cancel();
        }
    }
}

struct Driver {
    values: MotionValues,
    root: Option<Element>,
    running: HashMap<(NodeId, MotionChannel), Running>,
    /// Held `translate` / `scale` / `rotate` composition of nodes with transform bindings.
    composers: HashMap<NodeId, Animation>,
    /// Bindings whose element was not in the DOM yet.
    pending: Vec<(NodeId, MotionChannel)>,
    retry_queued: bool,
    css: String,
}

thread_local! {
    static DRIVER: RefCell<Option<Driver>> = const { RefCell::new(None) };
}

fn with_driver<R>(f: impl FnOnce(&mut Driver) -> R) -> Option<R> {
    DRIVER.with(|d| d.try_borrow_mut().ok().and_then(|mut g| g.as_mut().map(f)))
}

fn now_s() -> f64 {
    web_sys::window().and_then(|w| w.performance()).map_or(0.0, |p| p.now() / 1000.0)
}

#[inline]
fn set(obj: &js_sys::Object, key: &str, value: &JsValue) {
    let _ = js_sys::Reflect::set(obj, &JsValue::from_str(key), value);
}

/// Holds `frame` indefinitely: a persisted zero-duration `fill: forwards` animation (persisted so
/// the browser never auto-removes it when another animation replaces the same property).
fn hold(el: &Element, frame: js_sys::Object) -> Option<Animation> {
    let options = js_sys::Object::new();
    set(&options, "duration", &JsValue::from_f64(0.0));
    set(&options, "fill", &JsValue::from_str("forwards"));
    let anim = element_animate(el, &js_sys::Array::of1(&frame), &options)?;
    if let Ok(persist) = js_sys::Reflect::get(&anim, &JsValue::from_str("persist"))
        && let Ok(persist) = persist.dyn_into::<js_sys::Function>()
    {
        let _ = persist.call0(&anim);
    }
    Some(anim)
}

/// Plays `values` in the browser: bound channels of elements under `root` (or the whole
/// document) are matched by their `data-nv-id` and driven by Web Animations. The arena switches
/// to clock mode (`performance.now()`), so values advance with no frame loop. Call once per page.
pub fn install_motion_value_driver(values: MotionValues, root: Option<Element>) {
    register_transform_properties();
    DRIVER.with(|d| {
        *d.borrow_mut() = Some(Driver {
            values,
            root,
            running: HashMap::default(),
            composers: HashMap::default(),
            pending: Vec::new(),
            retry_queued: false,
            css: String::new(),
        });
    });
    values.with_arena(|a| {
        a.set_clock(now_s, true);
        a.set_observer(Box::new(WebObserver));
        with_driver(|d| {
            for b in a.bindings() {
                d.apply(a, b.node, b.channel);
            }
        });
    });
}

fn register_transform_properties() {
    let Some(doc) = web_sys::window().and_then(|w| w.document()) else {
        return;
    };
    if doc.get_element_by_id("nv-motion-value-properties").is_some() {
        return;
    }
    if let (Ok(style), Some(head)) = (doc.create_element("style"), doc.head()) {
        style.set_id("nv-motion-value-properties");
        style.set_text_content(Some(TRANSFORM_PROPERTIES_CSS));
        let _ = head.append_child(&style);
    }
}

/// Forwards arena notifications into the thread-local driver.
struct WebObserver;

impl MotionValueObserver for WebObserver {
    fn trajectory_changed(&mut self, arena: &MotionValueArena, id: MotionValueId) {
        with_driver(|d| d.refresh_root(arena, id));
    }

    fn binding_changed(&mut self, arena: &MotionValueArena, node: NodeId, channel: MotionChannel, bound: bool) {
        with_driver(|d| {
            if bound {
                d.apply(arena, node, channel);
            } else {
                d.release(arena, node, channel);
            }
        });
    }

    fn presentation_elapsed_s(&mut self, _arena: &MotionValueArena, id: MotionValueId) -> Option<f32> {
        with_driver(|d| {
            d.running
                .values()
                .find(|r| r.root == id)
                .and_then(|r| r.tracks.first())
                .and_then(Animation::current_time)
                .map(|ms| (ms / 1000.0) as f32)
        })
        .flatten()
    }
}

impl Driver {
    fn element(&self, node: NodeId) -> Option<Element> {
        let selector = format!("[data-nv-id=\"{}\"]", node.raw());
        match &self.root {
            Some(root) => root.query_selector(&selector).ok().flatten(),
            None => web_sys::window()?.document()?.query_selector(&selector).ok().flatten(),
        }
    }

    /// Re-applies every binding fed by animated root `root` (and retries pending bindings).
    fn refresh_root(&mut self, arena: &MotionValueArena, root: MotionValueId) {
        for b in arena.bindings() {
            if ValueChain::resolve(arena, MotionValueId(b.value)).is_some_and(|(r, _)| r == root) {
                self.apply(arena, b.node, b.channel);
            }
        }
        self.retry_pending(arena);
    }

    fn retry_pending(&mut self, arena: &MotionValueArena) {
        for (node, channel) in std::mem::take(&mut self.pending) {
            self.apply(arena, node, channel);
        }
    }

    fn release(&mut self, arena: &MotionValueArena, node: NodeId, channel: MotionChannel) {
        if let Some(running) = self.running.remove(&(node, channel)) {
            running.cancel();
        }
        self.pending.retain(|&p| p != (node, channel));
        let transforms_left = arena.bindings_of(node).iter().any(|b| b.channel.is_transform());
        if !transforms_left && let Some(composer) = self.composers.remove(&node) {
            composer.cancel();
        }
    }

    /// Holds the `translate` / `scale` / `rotate` composition of the custom properties on `el`.
    fn compose(&mut self, node: NodeId, el: &Element) {
        if self.composers.contains_key(&node) {
            return;
        }
        let frame = js_sys::Object::new();
        for (property, value) in TRANSFORM_STYLE {
            set(&frame, property, &JsValue::from_str(value));
        }
        if let Some(anim) = hold(el, frame) {
            self.composers.insert(node, anim);
        }
    }

    fn keyframe(&mut self, channel: MotionChannel, value: WaapiValue) -> js_sys::Object {
        let frame = js_sys::Object::new();
        self.css.clear();
        format_channel_value(channel, value, &mut self.css);
        set(&frame, channel_css(channel).keyframe_key, &JsValue::from_str(&self.css));
        frame
    }

    fn apply(&mut self, arena: &MotionValueArena, node: NodeId, channel: MotionChannel) {
        let previous = self.running.remove(&(node, channel));
        let Some(binding) = arena.bindings_of(node).iter().find(|b| b.channel == channel) else {
            if let Some(previous) = previous {
                previous.cancel();
            }
            return;
        };
        let Some((root, chain)) = ValueChain::resolve(arena, MotionValueId(binding.value)) else {
            return;
        };
        let Some(el) = self.element(node) else {
            self.defer(node, channel);
            return;
        };
        if channel.is_transform() {
            self.compose(node, &el);
        }
        let current = chain.eval(arena.value(root), arena.velocity(root));
        let active = arena.animation(root).filter(|a| !a.is_finished());
        let plan = active.map(|a| compile_waapi_track(a, &chain));
        // The resting value is held underneath the tracks; an infinite repeat rests nowhere, so
        // the live value is held until it is replaced.
        let rest = plan.as_ref().and_then(|p| p.end).unwrap_or(current);
        let frame = self.keyframe(channel, rest);
        let mut running = Running { root, tracks: Vec::new(), hold: hold(&el, frame) };
        // Cancel only after the new hold exists so the property never falls back for a frame.
        if let Some(previous) = previous {
            previous.cancel();
        }
        if let (Some(active), Some(plan)) = (active, plan) {
            let elapsed_ms = f64::from(active.elapsed_s()) * 1000.0;
            for track in &plan.tracks {
                if let Some(anim) = self.launch(&el, channel, track) {
                    anim.set_current_time(Some(elapsed_ms));
                    running.tracks.push(anim);
                }
            }
            if plan.total_ms.is_finite()
                && let Some(last) = running.tracks.last()
            {
                let values = self.values;
                let on_finish = Closure::once_into_js(move || values.with_arena(MotionValueArena::sync_clock));
                last.set_onfinish(Some(on_finish.unchecked_ref()));
            }
        }
        self.running.insert((node, channel), running);
    }

    /// Retries `(node, channel)` after the current task, once its element is committed.
    fn defer(&mut self, node: NodeId, channel: MotionChannel) {
        if !self.pending.contains(&(node, channel)) {
            self.pending.push((node, channel));
        }
        if !self.retry_queued {
            self.retry_queued = true;
            let values = self.values;
            enqueue_macrotask(std::ptr::from_ref(&RETRY_OWNER) as usize, move || {
                values.with_arena(|a| {
                    with_driver(|d| {
                        d.retry_queued = false;
                        d.retry_pending(a);
                    });
                });
            });
        }
    }

    fn launch(&mut self, el: &Element, channel: MotionChannel, track: &WaapiKeyframePlan) -> Option<Animation> {
        let frames = js_sys::Array::new_with_length(track.keyframes.len() as u32);
        for (i, kf) in track.keyframes.iter().enumerate() {
            let frame = self.keyframe(channel, kf.value);
            set(&frame, "offset", &JsValue::from_f64(kf.offset));
            frames.set(i as u32, frame.into());
        }
        let options = js_sys::Object::new();
        set(&options, "duration", &JsValue::from_f64(track.duration_ms));
        set(&options, "delay", &JsValue::from_f64(track.delay_ms));
        set(&options, "iterations", &JsValue::from_f64(track.iterations));
        set(&options, "easing", &JsValue::from_str("linear"));
        let direction = match track.direction {
            WaapiDirection::Normal => "normal",
            WaapiDirection::Alternate => "alternate",
        };
        set(&options, "direction", &JsValue::from_str(direction));
        let fill = match track.fill {
            WaapiFill::None => "none",
            WaapiFill::Forwards => "forwards",
        };
        set(&options, "fill", &JsValue::from_str(fill));
        element_animate(el, &frames, &options)
    }
}
