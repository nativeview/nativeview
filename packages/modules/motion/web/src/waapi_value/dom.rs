//! `wasm32` DOM driver: plays a [`MotionValues`] arena with `Element.animate(...)` only. Nothing
//! runs per frame: every trajectory change (`set`, `animate`, `cancel`, a follower retarget, a
//! finished animation) recompiles the affected bindings once, and completion arrives through the
//! last track's `finish` event.
//!
//! One driver runs per arena (one arena per surface); arena notifications only reach their own
//! driver.
//!
//! The backend owns every mounted element's `style` attribute
//! (`[INV:web-plugin-dom-ownership]`), so the driver never writes inline styles: resting values
//! are held by persisted zero-duration `fill: forwards` animations, which composite above the
//! backend's styles, and the transform composition (`translate` / `scale` / `rotate` over the
//! `--nv-mv-*` custom properties) is one such held animation per node and bound group.

use std::cell::RefCell;

use nativeview_abi::hash::HashMap;
use nativeview_abi::NodeId;
use nativeview_backend_web::microtask::enqueue_macrotask;
use nativeview_motion::value::{MotionChannel, MotionValueArena, MotionValueId, MotionValueObserver, ValueKind};
use nativeview_motion::MotionValues;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{Animation, Element};

use crate::waapi_dom::element_animate;

use super::{
    channel_css, compile_waapi_track, format_channel_value, transform_group, ValueChain, WaapiDirection,
    WaapiFill, WaapiKeyframePlan, WaapiValue, TRANSFORM_PROPERTIES_CSS, TRANSFORM_STYLE,
};

/// Consecutive macrotasks that retry bindings whose element is missing; later retries wait for
/// the next trajectory change, so a binding of a node that never mounts costs nothing.
const RETRY_MACROTASKS: u8 = 2;

/// Its address keys the drivers' deferred binding retries in the macrotask queue.
static RETRY_OWNER: u8 = 0;

struct Running {
    root: MotionValueId,
    /// Compiled tracks (empty while the value rests).
    tracks: Vec<Animation>,
    /// Zero-duration animation holding the resting value.
    hold: Option<Animation>,
    /// `finish` listener of the last track (dropped with it; a cancelled track never fires).
    on_finish: Option<Closure<dyn FnMut()>>,
}

impl Running {
    fn cancel(self) {
        drop(self);
    }
}

/// Dropping a `Running` (cancelled, replaced, or discarded on an early return) detaches its
/// `finish` listener and cancels every WAAPI animation it owns.
impl Drop for Running {
    fn drop(&mut self) {
        if self.on_finish.is_some()
            && let Some(last) = self.tracks.last()
        {
            last.set_onfinish(None);
        }
        for anim in self.tracks.drain(..).chain(self.hold.take()) {
            anim.cancel();
        }
    }
}

struct Driver {
    values: MotionValues,
    root: Option<Element>,
    running: HashMap<(NodeId, MotionChannel), Running>,
    /// Held `translate` / `scale` / `rotate` composition per node and bound
    /// [`transform_group`].
    composers: HashMap<(NodeId, usize), Animation>,
    /// Bindings whose element was not in the DOM yet.
    pending: Vec<(NodeId, MotionChannel)>,
    retry_queued: bool,
    retries_left: u8,
    /// A retry pass is re-applying `pending` (its misses keep the remaining budget).
    retrying: bool,
    css: String,
}

impl Driver {
    fn cancel_all(&mut self) {
        for (_, running) in self.running.drain() {
            running.cancel();
        }
        for (_, composer) in self.composers.drain() {
            composer.cancel();
        }
        self.pending.clear();
    }
}

thread_local! {
    static DRIVERS: RefCell<Vec<Driver>> = const { RefCell::new(Vec::new()) };
}

/// Runs `f` on `values`' driver (`None` while it is busy or not installed).
fn with_driver<R>(values: MotionValues, f: impl FnOnce(&mut Driver) -> R) -> Option<R> {
    DRIVERS.with(|d| {
        let mut drivers = d.try_borrow_mut().ok()?;
        drivers.iter_mut().find(|d| d.values == values).map(f)
    })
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
/// to clock mode (`performance.now()`), so values advance with no frame loop. Install one arena
/// per surface (with that surface's `root`); installing an arena again replaces its driver and
/// cancels the animations the previous one started.
pub fn install_motion_value_driver(values: MotionValues, root: Option<Element>) {
    register_transform_properties();
    let driver = Driver {
        values,
        root,
        running: HashMap::default(),
        composers: HashMap::default(),
        pending: Vec::new(),
        retry_queued: false,
        retries_left: 0,
        retrying: false,
        css: String::new(),
    };
    DRIVERS.with(|d| {
        let mut drivers = d.borrow_mut();
        match drivers.iter_mut().find(|d| d.values == values) {
            Some(existing) => std::mem::replace(existing, driver).cancel_all(),
            None => drivers.push(driver),
        }
    });
    values.with_arena(|a| {
        a.set_clock(now_s, true);
        a.set_observer(Box::new(WebObserver { values }));
        with_driver(values, |d| {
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

/// Forwards arena notifications into the arena's thread-local driver.
struct WebObserver {
    values: MotionValues,
}

impl MotionValueObserver for WebObserver {
    fn trajectory_changed(&mut self, arena: &MotionValueArena, id: MotionValueId) {
        with_driver(self.values, |d| d.refresh_root(arena, id));
    }

    fn binding_changed(&mut self, arena: &MotionValueArena, node: NodeId, channel: MotionChannel, bound: bool) {
        with_driver(self.values, |d| {
            if bound {
                d.apply(arena, node, channel);
            } else {
                d.release(arena, node, channel);
            }
        });
    }

    /// The last track spans the whole animation (its `delay` covers the earlier tracks, and its
    /// `currentTime` keeps advancing after earlier tracks finished).
    fn presentation_elapsed_s(&mut self, _arena: &MotionValueArena, id: MotionValueId) -> Option<f32> {
        with_driver(self.values, |d| {
            d.running
                .values()
                .find(|r| r.root == id)
                .and_then(|r| r.tracks.last())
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
        self.retrying = true;
        for (node, channel) in std::mem::take(&mut self.pending) {
            self.apply(arena, node, channel);
        }
        self.retrying = false;
    }

    fn release(&mut self, arena: &MotionValueArena, node: NodeId, channel: MotionChannel) {
        if let Some(running) = self.running.remove(&(node, channel)) {
            running.cancel();
        }
        self.pending.retain(|&p| p != (node, channel));
        if let Some(group) = transform_group(channel)
            && !arena.bindings_of(node).iter().any(|b| transform_group(b.channel) == Some(group))
            && let Some(composer) = self.composers.remove(&(node, group))
        {
            composer.cancel();
        }
    }

    /// Holds the CSS property of `group` (`translate`, `scale`, or `rotate` over the custom
    /// properties) on `el`; other groups keep their stylesheet values.
    fn compose(&mut self, node: NodeId, group: usize, el: &Element) {
        if self.composers.contains_key(&(node, group)) {
            return;
        }
        let frame = js_sys::Object::new();
        let (property, value) = TRANSFORM_STYLE[group];
        set(&frame, property, &JsValue::from_str(value));
        if let Some(anim) = hold(el, frame) {
            self.composers.insert((node, group), anim);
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
        // Applied now: `refresh_root` must not apply it again from the deferred list.
        self.pending.retain(|&p| p != (node, channel));
        if let Some(group) = transform_group(channel) {
            self.compose(node, group, &el);
        }
        // A frozen color (its source was disposed) is its own root.
        let current = if matches!(arena.kind(root), Some(ValueKind::FrozenColor)) {
            WaapiValue::Color(arena.color(root))
        } else {
            chain.eval(arena.value(root), arena.velocity(root))
        };
        let active = arena.animation(root).filter(|a| !a.is_finished());
        let plan = active.map(|a| compile_waapi_track(a, &chain));
        // The resting value is held underneath the tracks; an infinite repeat rests nowhere, so
        // the live value is held until it is replaced.
        let rest = plan.as_ref().and_then(|p| p.end).unwrap_or(current);
        let frame = self.keyframe(channel, rest);
        let mut running = Running { root, tracks: Vec::new(), hold: hold(&el, frame), on_finish: None };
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
                let (values, serial) = (self.values, arena.animation_serial(root));
                let on_finish: Closure<dyn FnMut()> =
                    Closure::new(move || values.with_arena(|a| a.finish_presented(root, serial)));
                last.set_onfinish(Some(on_finish.as_ref().unchecked_ref()));
                running.on_finish = Some(on_finish);
            }
        }
        self.running.insert((node, channel), running);
    }

    /// Retries `(node, channel)` after the current task, once its element is committed. A newly
    /// missing binding allows [`RETRY_MACROTASKS`] macrotask retries; after that, pending
    /// bindings are retried on the next trajectory change instead of spinning.
    fn defer(&mut self, node: NodeId, channel: MotionChannel) {
        if !self.pending.contains(&(node, channel)) {
            self.pending.push((node, channel));
            if !self.retrying {
                self.retries_left = RETRY_MACROTASKS;
            }
        }
        if self.retry_queued || self.retries_left == 0 {
            return;
        }
        self.retry_queued = true;
        self.retries_left -= 1;
        let values = self.values;
        enqueue_macrotask(std::ptr::from_ref(&RETRY_OWNER) as usize, move || {
            values.with_arena(|a| {
                a.sync_clock();
                with_driver(values, |d| {
                    d.retry_queued = false;
                    d.retry_pending(a);
                });
            });
        });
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
