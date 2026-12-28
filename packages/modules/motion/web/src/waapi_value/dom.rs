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
use nativeview_tables::transform::Transform2D;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{Animation, Element};

use crate::waapi_dom::{element_animate, element_hold, set};

use super::params::{
    for_each_param_binding_root, notify_param_store, register_param_sampler, ParamObserverState,
};
use super::{
    channel_css, compile_waapi_track, format_channel_value, transform_group,
    unbound_timeout_delay_ms, ValueChain, WaapiDirection, WaapiFill, WaapiKeyframePlan,
    WaapiValue, TRANSFORM_PROPERTIES_CSS, TRANSFORM_STYLE,
};

/// Consecutive macrotasks that retry bindings whose element is missing; later retries wait for
/// the next trajectory change, so a binding of a node that never mounts costs nothing.
const RETRY_MACROTASKS: u8 = 2;

/// Its address keys the drivers' deferred binding retries in the macrotask queue.
static RETRY_OWNER: u8 = 0;

pub(super) struct Running {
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

/// `setTimeout` completing an active finite `MotionValue` animation that has no live DOM tracks.
struct UnboundTimer {
    handle: i32,
    _cb: Closure<dyn FnMut()>,
    serial: u32,
    total_ms: f64,
    started_now_ms: f64,
    started_elapsed_ms: f64,
    time_scale: f32,
}

impl Drop for UnboundTimer {
    fn drop(&mut self) {
        if let Some(window) = web_sys::window() {
            window.clear_timeout_with_handle(self.handle);
        }
    }
}

pub(super) struct Driver {
    pub(super) values: MotionValues,
    pub(super) root: Option<Element>,
    pub(super) running: HashMap<(NodeId, MotionChannel), Running>,
    /// Held `translate` / `scale` / `rotate` composition per node and bound
    /// [`transform_group`].
    pub(super) composers: HashMap<(NodeId, usize), Animation>,
    /// Completion timers for finite animations with no live WAAPI tracks.
    unbound_timers: HashMap<MotionValueId, UnboundTimer>,
    pub(super) authored: HashMap<NodeId, (Transform2D, u16)>,
    /// Bindings whose element was not in the DOM yet.
    pub(super) pending: Vec<(NodeId, MotionChannel)>,
    retry_queued: bool,
    retries_left: u8,
    /// A retry pass is re-applying `pending` (its misses keep the remaining budget).
    retrying: bool,
    css: String,
}

impl Driver {
    /// Clears DOM-bound tracks, composers, authored transform cache, and pending retries
    /// while preserving `unbound_timers` armed for still-animating values.
    pub(super) fn clear_bound_dom(&mut self) {
        for (_, running) in self.running.drain() {
            running.cancel();
        }
        for (_, composer) in self.composers.drain() {
            composer.cancel();
        }
        self.authored.clear();
        self.pending.clear();
    }

    pub(super) fn cancel_all(&mut self) {
        self.clear_bound_dom();
        self.unbound_timers.clear();
    }

    /// Cancels and removes all running animations, composers, authored cache entries,
    /// and deferred retries associated with `node`.
    pub(super) fn prune_node(&mut self, node: NodeId) {
        let mut stale = Vec::new();
        for &(n, ch) in self.running.keys() {
            if n == node {
                stale.push((n, ch));
            }
        }
        for key in stale {
            if let Some(running) = self.running.remove(&key) {
                running.cancel();
            }
        }
        self.clear_composition(node);
        self.pending.retain(|&(n, _)| n != node);
    }
}

thread_local! {
    pub(super) static DRIVERS: RefCell<Vec<Driver>> = const { RefCell::new(Vec::new()) };
}

/// Runs `f` on `values`' driver (`None` while it is busy or not installed).
fn with_driver<R>(values: MotionValues, f: impl FnOnce(&mut Driver) -> R) -> Option<R> {
    DRIVERS.with(|d| {
        let mut drivers = d.try_borrow_mut().ok()?;
        drivers.iter_mut().find(|d| d.values == values).map(f)
    })
}

fn now_s() -> f64 {
    nativeview_backend_web::performance_now_ms() / 1000.0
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
        unbound_timers: HashMap::default(),
        authored: HashMap::default(),
        pending: Vec::new(),
        retry_queued: false,
        retries_left: 0,
        retrying: false,
        css: String::new(),
    };
    // Drop any previous observer strictly outside the arena lock before registering the new
    // `ParamOverrideStore` sampler and publishing its replacement driver.
    let old_observer = values.with_arena(|a| a.replace_observer(None));
    drop(old_observer);
    let owner = register_param_sampler(values);
    let has_params = values.with_arena(|a| {
        a.set_clock(now_s, true);
        a.set_observer(Box::new(WebObserver {
            values,
            params: ParamObserverState::new(owner),
        }));
        !a.param_bindings().is_empty()
    });
    DRIVERS.with(|d| {
        let mut drivers = d.borrow_mut();
        match drivers.iter_mut().find(|d| d.values == values) {
            Some(existing) => std::mem::replace(existing, driver).cancel_all(),
            None => drivers.push(driver),
        }
    });
    values.with_arena_ref(|a| {
        with_driver(values, |d| {
            for b in a.bindings() {
                d.apply(a, b.node, b.channel);
            }
            for id in a.ids() {
                d.sync_unbound(a, id);
            }
        });
    });
    if has_params {
        notify_param_store();
    }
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

/// Forwards arena notifications into the arena's thread-local driver and parameter store bridge.
struct WebObserver {
    values: MotionValues,
    params: ParamObserverState,
}

impl Drop for WebObserver {
    fn drop(&mut self) {
        let _ = DRIVERS.try_with(|drivers| {
            let Ok(mut drivers) = drivers.try_borrow_mut() else { return };
            if let Some(i) = drivers.iter().position(|d| d.values == self.values) {
                drivers.swap_remove(i).cancel_all();
            }
        });
    }
}

impl MotionValueObserver for WebObserver {
    fn trajectory_changed(&mut self, arena: &MotionValueArena, id: MotionValueId) {
        self.params.on_trajectory_changed(arena, id);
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

    fn param_binding_changed(&mut self, arena: &MotionValueArena, node: NodeId, key: u64, bound: bool) {
        self.params.on_param_binding_changed(arena, node, key, bound);
        if bound {
            with_driver(self.values, |d| {
                for_each_param_binding_root(arena, node, key, |root| d.sync_unbound(arena, root));
            });
        }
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

    fn time_scale_changed(&mut self, arena: &MotionValueArena, time_scale: f32) {
        self.params.on_time_scale_changed(arena);
        let rate = JsValue::from_f64(f64::from(time_scale));
        let now_ms = nativeview_backend_web::performance_now_ms();
        with_driver(self.values, |d| {
            for running in d.running.values() {
                for anim in &running.tracks {
                    set(anim.unchecked_ref(), "playbackRate", &rate);
                }
            }
            let active: Vec<(MotionValueId, u32, f64, f64)> = d
                .unbound_timers
                .drain()
                .map(|(root, t)| {
                    let wall_elapsed = t.started_elapsed_ms
                        + (now_ms - t.started_now_ms).max(0.0) * f64::from(t.time_scale);
                    let elapsed_ms = arena
                        .animation(root)
                        .map_or(wall_elapsed, |a| (f64::from(a.elapsed_s()) * 1000.0).max(wall_elapsed));
                    (root, t.serial, t.total_ms, elapsed_ms)
                })
                .collect();
            for (root, serial, total_ms, elapsed_ms) in active {
                if arena.animation(root).is_some_and(|a| !a.is_finished())
                    && arena.animation_serial(root) == serial
                {
                    d.schedule_unbound(root, serial, total_ms, elapsed_ms, time_scale, now_ms);
                }
            }
        });
    }

    fn take_post_unlock_notify(&mut self) -> Option<fn()> {
        self.params.take_post_unlock_notify()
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

    fn cancel_unbound(&mut self, root: MotionValueId) {
        self.unbound_timers.remove(&root);
    }

    fn schedule_unbound(
        &mut self,
        root: MotionValueId,
        serial: u32,
        total_ms: f64,
        elapsed_ms: f64,
        time_scale: f32,
        now_ms: f64,
    ) {
        self.cancel_unbound(root);
        let Some(delay_ms) = unbound_timeout_delay_ms(total_ms, elapsed_ms, time_scale) else {
            return;
        };
        let Some(window) = web_sys::window() else {
            return;
        };
        let values = self.values;
        let cb: Closure<dyn FnMut()> = Closure::new(move || {
            let fired = with_driver(values, |d| {
                d.unbound_timers
                    .get(&root)
                    .is_some_and(|t| t.serial == serial)
                    .then(|| d.unbound_timers.remove(&root))
                    .flatten()
            })
            .flatten();
            drop(fired);
            values.with_arena(|a| a.finish_presented(root, serial));
        });
        if let Ok(handle) =
            window.set_timeout_with_callback_and_timeout_and_arguments_0(cb.as_ref().unchecked_ref(), delay_ms)
        {
            self.unbound_timers.insert(
                root,
                UnboundTimer {
                    handle,
                    _cb: cb,
                    serial,
                    total_ms,
                    started_now_ms: now_ms,
                    started_elapsed_ms: elapsed_ms,
                    time_scale,
                },
            );
        }
    }

    fn sync_unbound(&mut self, arena: &MotionValueArena, root: MotionValueId) {
        let Some(active) = arena.animation(root).filter(|a| !a.is_finished()) else {
            self.cancel_unbound(root);
            return;
        };
        let total_ms = f64::from(active.duration_s()) * 1000.0;
        let has_live_tracks = self.running.values().any(|r| r.root == root && !r.tracks.is_empty());
        if !total_ms.is_finite() || has_live_tracks {
            self.cancel_unbound(root);
            return;
        }
        let serial = arena.animation_serial(root);
        let elapsed_ms = f64::from(active.elapsed_s()) * 1000.0;
        let time_scale = arena.time_scale();
        let now_ms = nativeview_backend_web::performance_now_ms();
        self.schedule_unbound(root, serial, total_ms, elapsed_ms, time_scale, now_ms);
    }

    /// Re-applies every binding fed by animated root `root` (and retries pending bindings).
    fn refresh_root(&mut self, arena: &MotionValueArena, root: MotionValueId) {
        for b in arena.bindings() {
            if ValueChain::resolve(arena, MotionValueId(b.value)).is_some_and(|(r, _)| r == root) {
                self.apply(arena, b.node, b.channel);
            }
        }
        self.retry_pending(arena);
        self.sync_unbound(arena, root);
    }

    fn retry_pending(&mut self, arena: &MotionValueArena) {
        self.retrying = true;
        for (node, channel) in std::mem::take(&mut self.pending) {
            self.apply(arena, node, channel);
        }
        self.retrying = false;
    }

    fn release(&mut self, arena: &MotionValueArena, node: NodeId, channel: MotionChannel) {
        let prev_root = self.running.remove(&(node, channel)).map(|running| {
            let root = running.root;
            running.cancel();
            root
        });
        self.pending.retain(|&p| p != (node, channel));
        if channel.is_transform() && let Some(&(tf, _)) = self.authored.get(&node) {
            if let Some(el) = self.element(node) {
                self.compose_authored(arena, node, &el, tf);
            } else {
                self.clear_composition(node);
            }
        } else if let Some(group) = transform_group(channel)
            && !arena.bindings_of(node).iter().any(|b| transform_group(b.channel) == Some(group))
            && let Some(composer) = self.composers.remove(&(node, group))
        {
            composer.cancel();
        }
        if let Some(root) = prev_root {
            self.sync_unbound(arena, root);
        }
    }

    /// Holds the CSS property of `group` (`translate`, `scale`, or `rotate` over the custom
    /// properties) on `el`; other groups keep their stylesheet values.
    pub(super) fn compose(&mut self, node: NodeId, group: usize, el: &Element) {
        if self.composers.contains_key(&(node, group)) {
            return;
        }
        let frame = js_sys::Object::new();
        let (property, value) = TRANSFORM_STYLE[group];
        set(&frame, property, &JsValue::from_str(value));
        if let Some(anim) = element_hold(el, &frame) {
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
        let prev_root = previous.as_ref().map(|r| r.root);
        let Some(binding) = arena.bindings_of(node).iter().find(|b| b.channel == channel) else {
            if let Some(previous) = previous {
                previous.cancel();
            }
            if let Some(r) = prev_root {
                self.sync_unbound(arena, r);
            }
            return;
        };
        let Some((root, chain)) = ValueChain::resolve(arena, MotionValueId(binding.value)) else {
            if let Some(previous) = previous {
                previous.cancel();
            }
            if let Some(r) = prev_root {
                self.sync_unbound(arena, r);
            }
            return;
        };
        let Some(el) = self.element(node) else {
            if let Some(previous) = previous {
                previous.cancel();
            }
            if let Some(r) = prev_root {
                self.sync_unbound(arena, r);
            }
            self.defer(node, channel);
            return;
        };
        // Applied now: `refresh_root` must not apply it again from the deferred list.
        self.pending.retain(|&p| p != (node, channel));
        if let Some(group) = transform_group(channel) {
            if let Some(&(tf, _)) = self.authored.get(&node) {
                self.compose_authored(arena, node, &el, tf);
            } else {
                self.compose(node, group, &el);
            }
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
        let mut running = Running { root, tracks: Vec::new(), hold: element_hold(&el, &frame), on_finish: None };
        // Cancel only after the new hold exists so the property never falls back for a frame.
        if let Some(previous) = previous {
            previous.cancel();
        }
        if let (Some(active), Some(plan)) = (active, plan) {
            let elapsed_ms = f64::from(active.elapsed_s()) * 1000.0;
            let time_scale = arena.time_scale();
            for track in &plan.tracks {
                if let Some(anim) = self.launch(&el, channel, track) {
                    if time_scale != 1.0 {
                        set(anim.unchecked_ref(), "playbackRate", &JsValue::from_f64(f64::from(time_scale)));
                    }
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
        let has_tracks = !running.tracks.is_empty();
        self.running.insert((node, channel), running);
        if has_tracks {
            self.cancel_unbound(root);
        } else {
            self.sync_unbound(arena, root);
        }
        if let Some(r) = prev_root.filter(|&r| r != root) {
            self.sync_unbound(arena, r);
        }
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
