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

use crate::backdrop::BackdropOpacityPlan;
use crate::waapi_dom::{element_animate, element_hold, set};

mod groups;
mod opacity;
mod timers;

use self::groups::{RunningGroup, GROUP_AUTHORED};
use self::timers::UnboundTimer;
use super::follower::compile_waapi_value;
use super::params::{
    for_each_param_binding_root, notify_param_store, register_param_sampler, ParamObserverState,
};
use super::{
    channel_css, format_channel_value, ValueChain, WaapiDirection, WaapiFill, WaapiKeyframePlan,
    WaapiValue, TRANSFORM_PROPERTIES_CSS, TRANSFORM_STYLE,
};

/// Consecutive macrotasks that retry bindings whose element is missing; later retries wait for
/// the next trajectory change, so a binding of a node that never mounts costs nothing.
const RETRY_MACROTASKS: u8 = 2;

/// Its address keys the drivers' deferred binding retries in the macrotask queue.
static RETRY_OWNER: u8 = 0;

pub(super) struct Running {
    pub(super) root: MotionValueId,
    /// Compiled tracks (empty while the value rests).
    pub(super) tracks: Vec<Animation>,
    /// Zero-duration animation holding the resting value.
    pub(super) hold: Option<Animation>,
    /// Additional animations owned by backdrop-safe opacity routing.
    pub(super) extra: Vec<Animation>,
    /// Backdrop target composer owner `(surface_id, node)` released on drop unless transferred.
    pub(super) routed_opacity_owner: Option<(u64, NodeId)>,
    /// `finish` listener of the last track (dropped with it; a cancelled track never fires).
    pub(super) on_finish: Option<Closure<dyn FnMut()>>,
}

impl Running {
    pub(super) fn cancel(self) {
        drop(self);
    }
}

/// Dropping a `Running` (cancelled, replaced, or discarded on an early return) detaches its
/// `finish` listener, cancels every WAAPI animation it owns, and removes any routed opacity
/// contribution from the shared multiplicative composer.
impl Drop for Running {
    fn drop(&mut self) {
        if self.on_finish.is_some()
            && let Some(last) = self.tracks.last()
        {
            last.set_onfinish(None);
        }
        for anim in self.tracks.drain(..).chain(self.hold.take()).chain(self.extra.drain(..)) {
            anim.cancel();
        }
        if let Some((sid, node)) = self.routed_opacity_owner.take() {
            crate::backdrop::dom::remove_owner_contributions(sid, node, None);
        }
    }
}

pub(super) struct Driver {
    pub(super) values: MotionValues,
    pub(super) root: Option<Element>,
    /// Surface identity synchronized with `MotionWebSystem` for shared backdrop opacity routing.
    pub(super) surface_id: u64,
    pub(super) running: HashMap<(NodeId, MotionChannel), Running>,
    /// Merged native-property compositor transform animations keyed by `(node, group_key)`.
    pub(super) running_groups: HashMap<(NodeId, u8), RunningGroup>,
    /// Fallback held `translate` / `scale` / `rotate` composition per node and bound
    /// [`transform_group`] (used only when incompatible dual-infinite loops fall back to `--nv-mv-*`).
    pub(super) composers: HashMap<(NodeId, usize), Animation>,
    /// Cached backdrop-safe opacity routing plans for nodes with bound `MotionChannel::Opacity`.
    pub(super) backdrop_routes: HashMap<NodeId, BackdropOpacityPlan>,
    /// Completion timers for finite animations with no live WAAPI tracks.
    pub(super) unbound_timers: HashMap<MotionValueId, UnboundTimer>,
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
    /// Clears DOM-bound tracks, merged groups, composers, authored transform cache, backdrop
    /// routes, and pending retries while preserving `unbound_timers` armed for still-animating values.
    pub(super) fn clear_bound_dom(&mut self) {
        for (_, running) in self.running.drain() {
            running.cancel();
        }
        for (_, group) in self.running_groups.drain() {
            group.cancel();
        }
        for (_, composer) in self.composers.drain() {
            composer.cancel();
        }
        self.backdrop_routes.clear();
        self.authored.clear();
        self.pending.clear();
    }

    pub(super) fn cancel_all(&mut self) {
        self.clear_bound_dom();
        self.unbound_timers.clear();
    }

    /// Cancels and removes all running animations, merged groups, composers, authored cache
    /// entries, backdrop routes, and deferred retries associated with `node`.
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
        for g in 0..=GROUP_AUTHORED {
            if let Some(rg) = self.running_groups.remove(&(node, g)) {
                rg.cancel();
            }
        }
        self.backdrop_routes.remove(&node);
        self.clear_composition(node);
        self.pending.retain(|&(n, _)| n != node);
    }
}

thread_local! {
    pub(super) static DRIVERS: RefCell<Vec<Driver>> = const { RefCell::new(Vec::new()) };
}

/// Runs `f` on `values`' driver (`None` while it is busy or not installed).
pub(super) fn with_driver<R>(values: MotionValues, f: impl FnOnce(&mut Driver) -> R) -> Option<R> {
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
        surface_id: 0,
        running: HashMap::default(),
        running_groups: HashMap::default(),
        composers: HashMap::default(),
        backdrop_routes: HashMap::default(),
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
                .find(|r| r.root == id && !r.tracks.is_empty())
                .and_then(|r| r.tracks.last())
                .and_then(Animation::current_time)
                .map(|ms| (ms / 1000.0) as f32)
                .or_else(|| d.group_presentation_elapsed_s(id))
        })
        .flatten()
    }

    fn time_scale_changed(&mut self, arena: &MotionValueArena, time_scale: f32) {
        self.params.on_time_scale_changed(arena);
        let rate = JsValue::from_f64(f64::from(time_scale));
        let now_ms = nativeview_backend_web::performance_now_ms();
        with_driver(self.values, |d| {
            for running in d.running.values() {
                for anim in running.tracks.iter().chain(running.extra.iter()) {
                    set(anim.unchecked_ref(), "playbackRate", &rate);
                }
            }
            for rg in d.running_groups.values() {
                for anim in &rg.tracks {
                    set(anim.unchecked_ref(), "playbackRate", &rate);
                }
            }
            crate::backdrop::dom::set_surface_time_scale(d.surface_id, time_scale);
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
    pub(super) fn element(&self, node: NodeId) -> Option<Element> {
        let selector = format!("[data-nv-id=\"{}\"]", node.raw());
        match &self.root {
            Some(root) => root.query_selector(&selector).ok().flatten(),
            None => web_sys::window()?.document()?.query_selector(&selector).ok().flatten(),
        }
    }

    /// Re-applies every binding fed by animated root `root` (and retries pending bindings).
    fn refresh_root(&mut self, arena: &MotionValueArena, root: MotionValueId) {
        let mut seen_groups: Vec<(NodeId, u8)> = Vec::new();
        for b in arena.bindings() {
            if ValueChain::resolve(arena, MotionValueId(b.value)).is_some_and(|(r, _)| r == root) {
                if let Some(gk) = self.group_key_for(b.node, b.channel) {
                    if !seen_groups.contains(&(b.node, gk)) {
                        seen_groups.push((b.node, gk));
                        self.apply_transform_group(arena, b.node, gk);
                    }
                } else {
                    self.apply_single(arena, b.node, b.channel);
                }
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
        self.pending.retain(|&p| p != (node, channel));
        if let Some(gk) = self.group_key_for(node, channel) {
            self.apply_transform_group(arena, node, gk);
            return;
        }
        let prev_root = self.running.remove(&(node, channel)).map(|running| {
            let root = running.root;
            running.cancel();
            root
        });
        if let Some(root) = prev_root {
            self.sync_unbound(arena, root);
        }
    }

    /// Holds the CSS property of `group` (`translate`, `scale`, or `rotate` over the custom
    /// properties) on `el`; used only for the `--nv-mv-*` fallback on incompatible dual-infinite loops.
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

    pub(super) fn apply(&mut self, arena: &MotionValueArena, node: NodeId, channel: MotionChannel) {
        if let Some(gk) = self.group_key_for(node, channel) {
            self.apply_transform_group(arena, node, gk);
        } else {
            self.apply_single(arena, node, channel);
        }
    }

    /// Applies one non-transform channel (or one `--nv-mv-*` fallback transform channel).
    pub(super) fn apply_single(&mut self, arena: &MotionValueArena, node: NodeId, channel: MotionChannel) {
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
        self.pending.retain(|&p| p != (node, channel));
        let current = if matches!(arena.kind(root), Some(ValueKind::FrozenColor)) {
            WaapiValue::Color(arena.color(root))
        } else {
            chain.eval(arena.value(root), arena.velocity(root))
        };
        let compiled = compile_waapi_value(arena, root, &chain);
        let rest = compiled.as_ref().and_then(|(p, _)| p.end).unwrap_or(current);

        // Backdrop-safe opacity routing: route `MotionChannel::Opacity` past transparent/scrim
        // wrappers onto backdrop-filter leaves while keeping wrappers at `opacity: 1`.
        if channel == MotionChannel::Opacity
            && let Some(backdrop_plan) = self.backdrop_routes.get(&node).cloned()
        {
            let rest_op = match rest {
                WaapiValue::Scalar(v) => v,
                WaapiValue::Color(_) => 1.0,
            };
            let running = self.apply_opacity_routed(arena, node, root, rest_op, compiled.as_ref(), &backdrop_plan);
            if let Some(mut previous) = previous {
                // Only transfer ownership when `running` replaced the exact same `(surface_id, node)`.
                if running.routed_opacity_owner.is_some()
                    && previous.routed_opacity_owner == running.routed_opacity_owner
                {
                    previous.routed_opacity_owner = None;
                }
                previous.cancel();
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
            return;
        }

        let frame = self.keyframe(channel, rest);
        let mut running = Running {
            root,
            tracks: Vec::new(),
            hold: element_hold(&el, &frame),
            extra: Vec::new(),
            routed_opacity_owner: None,
            on_finish: None,
        };
        // Cancel only after the new hold exists so the property never falls back for a frame.
        if let Some(previous) = previous {
            previous.cancel();
        }
        if let Some((plan, seek_ms)) = compiled {
            let time_scale = arena.time_scale();
            for track in &plan.tracks {
                if let Some(anim) = self.launch(&el, channel, track) {
                    if (time_scale - 1.0).abs() > 1e-6 {
                        set(anim.unchecked_ref(), "playbackRate", &JsValue::from_f64(f64::from(time_scale)));
                    }
                    if seek_ms > 0.0 {
                        anim.set_current_time(Some(seek_ms));
                    }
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

    pub(super) fn defer(&mut self, node: NodeId, channel: MotionChannel) {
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
