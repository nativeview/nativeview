//! `wasm32` DOM driver: plays a [`MotionValues`] arena with `Element.animate(...)` and inline
//! styles. Nothing runs per frame: every trajectory change (`set`, `animate`, `cancel`, a follower
//! retarget, a finished animation) recompiles the affected bindings once, and completion arrives
//! through the last track's `finish` event.

use std::cell::RefCell;

use nativeview_abi::hash::HashMap;
use nativeview_abi::NodeId;
use nativeview_backend_web::microtask::enqueue_macrotask;
use nativeview_motion::value::{MotionChannel, MotionValueArena, MotionValueId, MotionValueObserver};
use nativeview_motion::MotionValues;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{Animation, Element, HtmlElement};

use super::{
    channel_css, compile_waapi_track, format_channel_value, ValueChain, WaapiDirection, WaapiFill,
    WaapiKeyframePlan, WaapiValue, TRANSFORM_PROPERTIES_CSS, TRANSFORM_STYLE,
};

/// Its address keys the driver's deferred binding retries in the macrotask queue.
static RETRY_OWNER: u8 = 0;

struct Running {
    root: MotionValueId,
    animations: Vec<Animation>,
}

struct Driver {
    values: MotionValues,
    root: Option<Element>,
    running: HashMap<(NodeId, MotionChannel), Running>,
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

/// Plays `values` in the browser: bound channels of elements under `root` (or the whole
/// document) are matched by their `data-nv-id`, animated with WAAPI, and set through inline
/// styles. The arena switches to clock mode (`performance.now()`), so values advance with no
/// frame loop. Call once per page.
pub fn install_motion_value_driver(values: MotionValues, root: Option<Element>) {
    register_transform_properties();
    DRIVER.with(|d| {
        *d.borrow_mut() = Some(Driver {
            values,
            root,
            running: HashMap::default(),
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
                d.release(node, channel);
            }
        });
    }

    fn presentation_elapsed_s(&mut self, _arena: &MotionValueArena, id: MotionValueId) -> Option<f32> {
        with_driver(|d| {
            d.running
                .values()
                .find(|r| r.root == id)
                .and_then(|r| r.animations.first())
                .and_then(Animation::current_time)
                .map(|ms| (ms / 1000.0) as f32)
        })
        .flatten()
    }
}

impl Driver {
    fn element(&self, node: NodeId) -> Option<HtmlElement> {
        let selector = format!("[data-nv-id=\"{}\"]", node.raw());
        let found = match &self.root {
            Some(root) => root.query_selector(&selector).ok().flatten(),
            None => web_sys::window()?.document()?.query_selector(&selector).ok().flatten(),
        };
        found?.dyn_into::<HtmlElement>().ok()
    }

    fn cancel(&mut self, node: NodeId, channel: MotionChannel) {
        if let Some(running) = self.running.remove(&(node, channel)) {
            for anim in running.animations {
                anim.cancel();
            }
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

    fn release(&mut self, node: NodeId, channel: MotionChannel) {
        self.cancel(node, channel);
        self.pending.retain(|&p| p != (node, channel));
        if let Some(el) = self.element(node) {
            let _ = el.style().remove_property(channel_css(channel).property);
        }
    }

    fn apply(&mut self, arena: &MotionValueArena, node: NodeId, channel: MotionChannel) {
        self.cancel(node, channel);
        let Some(binding) = arena.bindings_of(node).iter().find(|b| b.channel == channel) else {
            return;
        };
        let Some((root, chain)) = ValueChain::resolve(arena, MotionValueId(binding.value)) else {
            return;
        };
        let Some(el) = self.element(node) else {
            self.defer(node, channel);
            return;
        };
        let style = el.style();
        if channel.is_transform() {
            for (property, value) in TRANSFORM_STYLE {
                let _ = style.set_property(property, value);
            }
        }
        let current = chain.eval(arena.value(root), arena.velocity(root));
        let Some(active) = arena.animation(root).filter(|a| !a.is_finished()) else {
            self.write_inline(&style, channel, current);
            return;
        };
        let plan = compile_waapi_track(active, &chain);
        // The resting value sits underneath the animations; an infinite repeat rests nowhere, so
        // the live value stays inline until it is replaced.
        self.write_inline(&style, channel, plan.end.unwrap_or(current));
        let elapsed_ms = f64::from(active.elapsed_s()) * 1000.0;
        let mut animations = Vec::with_capacity(plan.tracks.len());
        for track in &plan.tracks {
            if let Some(anim) = self.launch(&el, channel, track) {
                anim.set_current_time(Some(elapsed_ms));
                animations.push(anim);
            }
        }
        if plan.total_ms.is_finite()
            && let Some(last) = animations.last()
        {
            let values = self.values;
            let on_finish = Closure::once_into_js(move || values.with_arena(MotionValueArena::sync_clock));
            last.set_onfinish(Some(on_finish.unchecked_ref()));
        }
        self.running.insert((node, channel), Running { root, animations });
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

    fn write_inline(&mut self, style: &web_sys::CssStyleDeclaration, channel: MotionChannel, value: WaapiValue) {
        self.css.clear();
        format_channel_value(channel, value, &mut self.css);
        let _ = style.set_property(channel_css(channel).property, &self.css);
    }

    fn launch(&mut self, el: &HtmlElement, channel: MotionChannel, track: &WaapiKeyframePlan) -> Option<Animation> {
        let key = JsValue::from_str(channel_css(channel).keyframe_key);
        let frames = js_sys::Array::new_with_length(track.keyframes.len() as u32);
        for (i, kf) in track.keyframes.iter().enumerate() {
            let frame = js_sys::Object::new();
            self.css.clear();
            format_channel_value(channel, kf.value, &mut self.css);
            let _ = js_sys::Reflect::set(&frame, &JsValue::from_str("offset"), &JsValue::from_f64(kf.offset));
            let _ = js_sys::Reflect::set(&frame, &key, &JsValue::from_str(&self.css));
            frames.set(i as u32, frame.into());
        }
        // `Element.animate(keyframes, options)` through `Reflect`: web-sys gates its typed
        // binding behind `web_sys_unstable_apis`.
        let options = js_sys::Object::new();
        let set = |k: &str, v: JsValue| {
            let _ = js_sys::Reflect::set(&options, &JsValue::from_str(k), &v);
        };
        set("duration", JsValue::from_f64(track.duration_ms));
        set("delay", JsValue::from_f64(track.delay_ms));
        set("iterations", JsValue::from_f64(track.iterations));
        set("easing", JsValue::from_str("linear"));
        set(
            "direction",
            JsValue::from_str(match track.direction {
                WaapiDirection::Normal => "normal",
                WaapiDirection::Alternate => "alternate",
            }),
        );
        set(
            "fill",
            JsValue::from_str(match track.fill {
                WaapiFill::None => "none",
                WaapiFill::Forwards => "forwards",
            }),
        );
        js_sys::Reflect::get(el, &JsValue::from_str("animate"))
            .ok()
            .and_then(|f| f.dyn_into::<js_sys::Function>().ok())
            .and_then(|f| f.call2(el, &frames, &options).ok())
            .and_then(|a| a.dyn_into::<Animation>().ok())
    }
}
