//! Deadlock-free `ParamOverrideStore` wake coalescing, zero-allocation per-node override
//! sampling, rAF idle gating, and shared Canvas2D fallback rendering for `nativeview-shader-web`.
//!
//! Compiled on both `wasm32` (wired into `WebShaderRuntime`) and native host test targets so
//! microtask coalescing, Frame-0 sampling, 0 Hz rAF arm/disarm, and Canvas2D override rendering
//! are verified deterministically without a browser.

use std::cell::RefCell;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use nativeview_abi::NvParamOverride;
use nativeview_engine::ParamOverrideStore;
use nativeview_shader::{
    ShaderPreset, ShaderUniformsView, hash_param_overrides,
    render_preset_rgba_buffer_with_overrides,
};
use nativeview_store::NodeId;

/// Deadlock-free one-shot subscription & microtask coalescer for [`ParamOverrideStore`].
///
/// The registered wake callback NEVER acquires `WebShaderRuntime` or calls `sample_into`; it
/// atomically sets `scheduled` and schedules at most one microtask per burst of notifications.
pub(crate) struct ParamWakeGate {
    scheduled: Arc<AtomicBool>,
    sub_id: Option<u64>,
}

impl Default for ParamWakeGate {
    fn default() -> Self {
        Self {
            scheduled: Arc::new(AtomicBool::new(false)),
            sub_id: None,
        }
    }
}

impl ParamWakeGate {
    /// Subscribes ONCE to `store`. Subsequent calls are no-ops.
    pub(crate) fn ensure_subscribed(
        &mut self,
        store: &ParamOverrideStore,
        schedule_microtask: impl Fn() + Send + Sync + 'static,
    ) {
        if self.sub_id.is_some() {
            return;
        }
        let scheduled = Arc::clone(&self.scheduled);
        let id = store.subscribe_wake(Arc::new(move || {
            if !scheduled.swap(true, Ordering::AcqRel) {
                schedule_microtask();
            }
        }));
        self.sub_id = Some(id);
    }

    /// Clears the coalescing flag at the start of the microtask handler so any subsequent
    /// notifications schedule a fresh microtask.
    #[inline]
    pub(crate) fn clear_scheduled(&self) {
        self.scheduled.store(false, Ordering::Release);
    }

    #[cfg(test)]
    #[inline]
    pub(crate) fn is_scheduled(&self) -> bool {
        self.scheduled.load(Ordering::Acquire)
    }

    #[cfg(test)]
    pub(crate) fn unsubscribe(&mut self, store: &ParamOverrideStore) {
        if let Some(id) = self.sub_id.take() {
            store.unsubscribe_wake(id);
        }
        self.scheduled.store(false, Ordering::Release);
    }
}

/// Per-node live parameter override tracking retained on each mounted shader node.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct NodeParamState {
    /// Last sampled `xxh64` digest of `NvParamOverride`s (`0` when none active).
    pub(crate) last_param_hash: u64,
    /// `true` while at least one sampled parameter override is actively animating.
    pub(crate) param_animating: bool,
}

/// Result of sampling `ParamOverrideStore` for one mounted shader node.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ParamSampleOutcome {
    /// `true` when the sampled parameter overrides differ from the node's last rendered digest.
    pub(crate) changed: bool,
    /// `true` when at least one sampled parameter is still actively animating.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) animating: bool,
}

thread_local! {
    /// Dedicated thread-local override scratch buffer kept outside `WebShaderRuntime` so
    /// `ParamOverrideStore::sample_into` never runs while `RUNTIME` is borrowed and re-entrant
    /// samplers never hit `BorrowMutError` (0 allocations in steady state).
    pub(crate) static PARAM_SCRATCH: RefCell<Vec<NvParamOverride>> =
        const { RefCell::new(Vec::new()) };
}

/// Moves the reusable override scratch buffer out of [`PARAM_SCRATCH`] with zero allocations so
/// no `RefCell` borrow is held across `ParamOverrideStore::sample_into` or painting.
#[inline]
pub(crate) fn take_param_scratch() -> Vec<NvParamOverride> {
    PARAM_SCRATCH.with(|cell| {
        cell.try_borrow_mut()
            .map(|mut buf| std::mem::take(&mut *buf))
            .unwrap_or_default()
    })
}

/// Clears and returns `buf` to [`PARAM_SCRATCH`], retaining the largest capacity without
/// allocating.
#[inline]
pub(crate) fn return_param_scratch(mut buf: Vec<NvParamOverride>) {
    buf.clear();
    PARAM_SCRATCH.with(|cell| {
        if let Ok(mut slot) = cell.try_borrow_mut()
            && buf.capacity() >= slot.capacity()
        {
            *slot = buf;
        }
    });
}

/// Releases heap memory held by [`PARAM_SCRATCH`] when all shader nodes are idle.
#[cfg(target_arch = "wasm32")]
#[inline]
pub(crate) fn clear_param_scratch() {
    PARAM_SCRATCH.with(|cell| {
        if let Ok(mut buf) = cell.try_borrow_mut() {
            buf.clear();
            buf.shrink_to_fit();
        }
    });
}

/// Updates `state` from an already-sampled `(overrides, animating)` snapshot and returns whether
/// the override digest changed.
#[inline]
pub(crate) fn commit_sampled_params(
    overrides: &[NvParamOverride],
    animating: bool,
    state: &mut NodeParamState,
) -> ParamSampleOutcome {
    let hash = hash_param_overrides(overrides);
    let changed = hash != state.last_param_hash;
    state.last_param_hash = hash;
    state.param_animating = animating;
    ParamSampleOutcome { changed, animating }
}

/// Samples live [`NvParamOverride`] records for `node` into reusable `scratch` (0 allocations
/// once warm), updating `state.last_param_hash` and `state.param_animating`.
#[cfg_attr(not(test), allow(dead_code))]
#[inline]
pub(crate) fn sample_node_params(
    store: &ParamOverrideStore,
    node: NodeId,
    state: &mut NodeParamState,
    scratch: &mut Vec<NvParamOverride>,
) -> ParamSampleOutcome {
    let animating = store.sample_into(node, scratch);
    commit_sampled_params(scratch, animating, state)
}

/// Fast-path gate for `on_param_overrides_changed`: returns `true` (0 work) when no samplers are
/// registered and no mounted node tracks a previous override hash or active param animation.
#[inline]
pub(crate) fn should_skip_param_pass(store: &ParamOverrideStore, any_tracked: bool) -> bool {
    !store.has_samplers() && !any_tracked
}

/// Returns `true` when the shared Web `requestAnimationFrame` driver must stay armed.
/// Returning `false` immediately disarms rAF back to 0 Hz idle.
#[inline]
pub(crate) const fn should_keep_raf_armed(
    any_shader_running: bool,
    any_param_animating: bool,
) -> bool {
    any_shader_running || any_param_animating
}

/// Returns `true` when an rAF tick must repaint a shader node: either `iTime` is advancing
/// (`shader_running`) or the sampled parameter overrides changed since the last painted frame.
#[inline]
pub(crate) const fn should_repaint_on_raf(shader_running: bool, params_changed: bool) -> bool {
    shader_running || params_changed
}

/// Renders a built-in preset into reusable `cpu_scratch` honoring live `overrides` before
/// `uniforms`, returning the rendered tightly packed RGBA8 slice on success.
pub(crate) fn render_canvas2d_pixels<'a>(
    preset: ShaderPreset,
    width: u32,
    height: u32,
    time_s: f32,
    uniforms: Option<ShaderUniformsView<'_>>,
    overrides: &[NvParamOverride],
    cpu_scratch: &'a mut Vec<u8>,
) -> Option<&'a [u8]> {
    if !preset.is_builtin() {
        return None;
    }
    let byte_len = (width as usize)
        .checked_mul(height as usize)
        .and_then(|n| n.checked_mul(4))?;
    if cpu_scratch.len() < byte_len {
        cpu_scratch.resize(byte_len, 0);
    }
    let pixels = &mut cpu_scratch[..byte_len];
    if !render_preset_rgba_buffer_with_overrides(
        preset, width, height, time_s, uniforms, overrides, pixels,
    ) {
        return None;
    }
    Some(&cpu_scratch[..byte_len])
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn ensure_param_subscription(rt: &mut crate::webgl::WebShaderRuntime) {
    rt.param_wake
        .ensure_subscribed(ParamOverrideStore::global(), schedule_global_param_wake);
}

#[cfg(target_arch = "wasm32")]
fn schedule_global_param_wake() {
    use wasm_bindgen::closure::Closure;

    thread_local! {
        static PARAM_WAKE_CB: Closure<dyn FnMut()> =
            Closure::new(on_param_overrides_changed);
    }
    PARAM_WAKE_CB.with(|cb| {
        crate::watcher::nv_web_shader_schedule_microtask(cb.as_ref());
    });
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn any_raf_active(rt: &crate::webgl::WebShaderRuntime) -> bool {
    should_keep_raf_armed(
        rt.nodes.values().any(|n| n.flags.is_running()),
        rt.nodes.values().any(|n| n.param_state.param_animating),
    )
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn sync_raf_driver(rt: &mut crate::webgl::WebShaderRuntime) {
    use wasm_bindgen::closure::Closure;

    use crate::watcher::{nv_web_shader_arm_raf, nv_web_shader_disarm_raf};

    if any_raf_active(rt) {
        if rt.raf_closure.is_none() {
            let cb = Closure::<dyn FnMut(f64) -> bool>::new(|_ts: f64| on_raf_tick());
            nv_web_shader_arm_raf(cb.as_ref());
            rt.raf_closure = Some(cb);
        }
    } else if rt.raf_closure.take().is_some() {
        nv_web_shader_disarm_raf();
    }
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn sample_and_paint_keys(
    keys: &[(u64, NodeId)],
    now_ms: f64,
    dpr: f64,
    force_paint: bool,
) {
    use crate::webgl::{RUNTIME, paint_node_by_key};

    let store = ParamOverrideStore::global();
    let mut scratch = take_param_scratch();
    for &(sid, nid) in keys {
        // Sample strictly outside `RUNTIME.borrow_mut()` so re-entrant samplers/callbacks cannot
        // panic with `BorrowMutError` or deadlock on `ParamOverrideStore`.
        let animating = store.sample_into(nid, &mut scratch);
        RUNTIME.with(|cell| {
            let mut rt = cell.borrow_mut();
            let metrics = {
                let Some(entry) = rt.nodes.get_mut(&(sid, nid)) else {
                    return;
                };
                let outcome = commit_sampled_params(&scratch, animating, &mut entry.param_state);
                let should_paint =
                    force_paint || should_repaint_on_raf(entry.flags.is_running(), outcome.changed);
                should_paint
                    .then(|| entry.resolved_connected_metrics(dpr))
                    .flatten()
            };
            if let Some(metrics) = metrics {
                paint_node_by_key(&mut rt, sid, nid, metrics, now_ms, &scratch);
            }
        });
    }
    return_param_scratch(scratch);
}

#[cfg(target_arch = "wasm32")]
fn on_raf_tick() -> bool {
    use nativeview_backend_web::table_system::css_lock::current_clamped_dpr;

    use crate::watcher::{nv_web_shader_disarm_raf, performance_now_ms};
    use crate::webgl::{RUNTIME, prune_disconnected_nodes, release_idle_resources};

    let now_ms = performance_now_ms();
    let dpr = current_clamped_dpr();
    let Some(mut keys) = RUNTIME.with(|cell| {
        let mut rt = cell.borrow_mut();
        prune_disconnected_nodes(&mut rt);
        let mut keys = std::mem::take(&mut rt.tick_scratch);
        keys.clear();
        for (&key, entry) in &rt.nodes {
            if entry.flags.is_running() || entry.param_state.param_animating {
                keys.push(key);
            }
        }
        if keys.is_empty() {
            rt.tick_scratch = keys;
            rt.raf_closure = None;
            nv_web_shader_disarm_raf();
            release_idle_resources(&mut rt);
            return None;
        }
        Some(keys)
    }) else {
        return false;
    };

    sample_and_paint_keys(&keys, now_ms, dpr, false);

    keys.clear();
    RUNTIME.with(|cell| {
        let mut rt = cell.borrow_mut();
        rt.tick_scratch = keys;
        let keep = any_raf_active(&rt);
        if !keep {
            rt.raf_closure = None;
            nv_web_shader_disarm_raf();
        }
        keep
    })
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn on_param_overrides_changed() {
    use nativeview_backend_web::table_system::css_lock::current_clamped_dpr;

    use crate::watcher::performance_now_ms;
    use crate::webgl::{
        RUNTIME, paint_node_by_key, prune_disconnected_nodes, release_idle_resources,
    };

    let store = ParamOverrideStore::global();
    let now_ms = performance_now_ms();
    let dpr = current_clamped_dpr();
    let Some(mut keys) = RUNTIME.with(|cell| {
        let mut rt = cell.borrow_mut();
        rt.param_wake.clear_scheduled();
        let any_tracked = rt
            .nodes
            .values()
            .any(|n| n.param_state.last_param_hash != 0 || n.param_state.param_animating);
        if rt.nodes.is_empty() || should_skip_param_pass(store, any_tracked) {
            return None;
        }
        prune_disconnected_nodes(&mut rt);
        if rt.nodes.is_empty() {
            sync_raf_driver(&mut rt);
            release_idle_resources(&mut rt);
            return None;
        }
        let mut keys = std::mem::take(&mut rt.tick_scratch);
        keys.clear();
        keys.extend(rt.nodes.keys().copied());
        Some(keys)
    }) else {
        return;
    };

    let mut scratch = take_param_scratch();
    for &(sid, nid) in &keys {
        let connected = RUNTIME.with(|cell| {
            cell.borrow()
                .nodes
                .get(&(sid, nid))
                .is_some_and(|e| e.canvas.is_connected())
        });
        if !connected {
            continue;
        }
        let animating = store.sample_into(nid, &mut scratch);
        RUNTIME.with(|cell| {
            let mut rt = cell.borrow_mut();
            let metrics = {
                let Some(entry) = rt.nodes.get_mut(&(sid, nid)) else {
                    return;
                };
                if !entry.canvas.is_connected() {
                    return;
                }
                let outcome = commit_sampled_params(&scratch, animating, &mut entry.param_state);
                outcome
                    .changed
                    .then(|| entry.resolved_connected_metrics(dpr))
                    .flatten()
            };
            if let Some(metrics) = metrics {
                paint_node_by_key(&mut rt, sid, nid, metrics, now_ms, &scratch);
            }
        });
    }
    return_param_scratch(scratch);

    keys.clear();
    RUNTIME.with(|cell| {
        let mut rt = cell.borrow_mut();
        rt.tick_scratch = keys;
        sync_raf_driver(&mut rt);
    });
}
