//! Clock-driven Web `ParamOverrideStore` sampler & observer wiring for [`MotionValues`]
//! parameter bindings (`[INV:motion-web-zero-raf]`: zero per-frame JS loop).
//!
//! Consumers (such as `ShaderWebSystem`) pull live parameter overrides on demand through
//! [`ParamOverrideStore::sample_into`], which advances the arena clock lazily and evaluates
//! springs, timings, decays, and derived chains directly. Wakeups are delivered via
//! [`MotionValueObserver::take_post_unlock_notify`] strictly after the arena mutex is dropped, so
//! wake subscribers can re-entrantly call `sample_into` without deadlocking.

use std::sync::{Arc, Mutex};

use nativeview_abi::NodeId;
use nativeview_engine::{ParamOverrideStore, ParamSamplerFn};
use nativeview_motion::value::{
    lane_count_for_kind, DeferredCompletions, MotionValueArena, MotionValueId,
};
use nativeview_motion::MotionValues;

use super::ValueChain;

struct DeferredCompletionQueue {
    batches: Vec<DeferredCompletions>,
    scheduled: bool,
}

static DEFERRED_COMPLETIONS: Mutex<DeferredCompletionQueue> =
    Mutex::new(DeferredCompletionQueue { batches: Vec::new(), scheduled: false });

/// Runs all animation completion callbacks deferred during `ParamOverrideStore::sample_into`
/// strictly outside both the arena mutex and `ParamOverrideStore::samplers` lock.
pub fn flush_deferred_param_completions() {
    struct UnwindGuard;
    impl Drop for UnwindGuard {
        fn drop(&mut self) {
            let mut q = DEFERRED_COMPLETIONS.lock().unwrap_or_else(|e| e.into_inner());
            q.scheduled = false;
        }
    }
    let guard = UnwindGuard;
    loop {
        let batches = {
            let mut q = DEFERRED_COMPLETIONS.lock().unwrap_or_else(|e| e.into_inner());
            if q.batches.is_empty() {
                q.scheduled = false;
                std::mem::forget(guard);
                return;
            }
            std::mem::take(&mut q.batches)
        };
        for mut batch in batches {
            batch.run();
        }
    }
}

#[cfg(target_arch = "wasm32")]
fn schedule_deferred_completions_flush() {
    static FLUSH_OWNER: u8 = 0;
    nativeview_backend_web::microtask::enqueue_microtask(
        std::ptr::from_ref(&FLUSH_OWNER) as usize,
        flush_deferred_param_completions,
    );
}

#[cfg(not(target_arch = "wasm32"))]
fn schedule_deferred_completions_flush() {}

fn defer_param_completions(deferred: DeferredCompletions) {
    if deferred.is_empty() {
        return;
    }
    let should_schedule = {
        let mut q = DEFERRED_COMPLETIONS.lock().unwrap_or_else(|e| e.into_inner());
        q.batches.push(deferred);
        if q.scheduled {
            false
        } else {
            q.scheduled = true;
            true
        }
    };
    if should_schedule {
        schedule_deferred_completions_flush();
    }
}

/// Notifies all subscribers on the process-wide [`ParamOverrideStore`].
#[inline]
pub(crate) fn notify_param_store() {
    ParamOverrideStore::global().notify_changed();
}

/// Registers a lazy clock-evaluating parameter sampler for `values` on
/// [`ParamOverrideStore::global`], returning its unique owner id.
pub(crate) fn register_param_sampler(values: MotionValues) -> u64 {
    let owner = values.sampler_owner_id();
    if owner == 0 {
        return 0;
    }
    let sampler: ParamSamplerFn = Arc::new(move |node, out| {
        let (animating, deferred) = values.with_arena_deferring_completions(|a| {
            a.sync_clock();
            let animating = a.write_node_param_overrides(node, out);
            // Caller is already sampling the latest state under `samplers.read()`; discard any
            // redundant post-unlock wake triggered by `sync_clock()` finishing an animation here.
            let _ = a.take_post_unlock_notify();
            animating
        });
        if !deferred.is_empty() {
            defer_param_completions(deferred);
        }
        animating
    });
    ParamOverrideStore::global().register_sampler(owner, sampler);
    owner
}

/// Returns `true` when any active parameter binding lane in `arena` resolves via [`ValueChain`]
/// to animated root `id`.
pub(crate) fn param_binding_uses_root(arena: &MotionValueArena, id: MotionValueId) -> bool {
    for b in arena.param_bindings() {
        let lanes = lane_count_for_kind(b.kind);
        for &slot_idx in &b.values[..lanes] {
            if ValueChain::resolve(arena, MotionValueId(slot_idx)).is_some_and(|(r, _)| r == id) {
                return true;
            }
        }
    }
    false
}

/// Invokes `emit` for the resolved animated root of each active lane of `(node, key)`.
#[cfg(target_arch = "wasm32")]
pub(crate) fn for_each_param_binding_root(
    arena: &MotionValueArena,
    node: NodeId,
    key: u64,
    mut emit: impl FnMut(MotionValueId),
) {
    if let Some(b) = arena.param_bindings_of(node).iter().find(|b| b.key == key) {
        let lanes = lane_count_for_kind(b.kind);
        for &slot_idx in &b.values[..lanes] {
            if let Some((root, _)) = ValueChain::resolve(arena, MotionValueId(slot_idx)) {
                emit(root);
            }
        }
    }
}

/// Shared parameter-override notification state owned by the Web arena observer.
pub(crate) struct ParamObserverState {
    owner: u64,
    notify_pending: bool,
}

impl ParamObserverState {
    /// Creates observer state managing the sampler registered under `owner`.
    #[inline]
    pub(crate) const fn new(owner: u64) -> Self {
        Self { owner, notify_pending: false }
    }

    /// Marks the global [`ParamOverrideStore`] dirty when a parameter binding changes.
    #[inline]
    pub(crate) fn on_param_binding_changed(
        &mut self,
        _arena: &MotionValueArena,
        _node: NodeId,
        _key: u64,
        _bound: bool,
    ) {
        self.notify_pending = true;
    }

    /// Marks the global [`ParamOverrideStore`] dirty when `id` feeds any bound parameter lane.
    #[inline]
    pub(crate) fn on_trajectory_changed(&mut self, arena: &MotionValueArena, id: MotionValueId) {
        if param_binding_uses_root(arena, id) {
            self.notify_pending = true;
        }
    }

    /// Marks the global [`ParamOverrideStore`] dirty when `time_scale` changes with active params.
    #[inline]
    pub(crate) fn on_time_scale_changed(&mut self, arena: &MotionValueArena) {
        if !arena.param_bindings().is_empty() {
            self.notify_pending = true;
        }
    }

    /// Returns the post-unlock notification function if any parameter state changed during the
    /// arena lock.
    #[inline]
    pub(crate) fn take_post_unlock_notify(&mut self) -> Option<fn()> {
        std::mem::take(&mut self.notify_pending).then_some(notify_param_store)
    }
}

impl Drop for ParamObserverState {
    fn drop(&mut self) {
        if self.owner != 0 {
            ParamOverrideStore::global().unregister_sampler(self.owner);
            notify_param_store();
        }
    }
}

/// Installs the headless clock-driven parameter-override observer and sampler on `values`
/// (shared with `wasm32`'s `install_motion_value_driver` parameter bridge for native tests).
#[cfg(test)]
pub(crate) fn install_param_driver_with_clock(values: MotionValues, clock: fn() -> f64) {
    use nativeview_motion::value::{MotionChannel, MotionValueObserver};

    struct HeadlessParamObserver {
        params: ParamObserverState,
    }

    impl MotionValueObserver for HeadlessParamObserver {
        fn trajectory_changed(&mut self, arena: &MotionValueArena, id: MotionValueId) {
            self.params.on_trajectory_changed(arena, id);
        }

        fn binding_changed(
            &mut self,
            _arena: &MotionValueArena,
            _node: NodeId,
            _channel: MotionChannel,
            _bound: bool,
        ) {
        }

        fn param_binding_changed(
            &mut self,
            arena: &MotionValueArena,
            node: NodeId,
            key: u64,
            bound: bool,
        ) {
            self.params.on_param_binding_changed(arena, node, key, bound);
        }

        fn time_scale_changed(&mut self, arena: &MotionValueArena, _time_scale: f32) {
            self.params.on_time_scale_changed(arena);
        }

        fn take_post_unlock_notify(&mut self) -> Option<fn()> {
            self.params.take_post_unlock_notify()
        }
    }

    // Drop any previous observer strictly outside the arena mutex before registering the new owner.
    let old = values.with_arena(|a| a.replace_observer(None));
    drop(old);
    let owner = register_param_sampler(values);
    let has_params = values.with_arena(|a| {
        a.set_clock(clock, true);
        a.set_observer(Box::new(HeadlessParamObserver {
            params: ParamObserverState::new(owner),
        }));
        !a.param_bindings().is_empty()
    });
    if has_params {
        notify_param_store();
    }
}
