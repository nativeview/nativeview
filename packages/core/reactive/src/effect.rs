//! Deterministic two-wave ping-pong `Effect` scheduler, `batch`, and `untrack`.
//!
//! Wave placement rules:
//! 1. **Newly created effects** enqueue into `current_wave` (ordered by immutable
//!    `(scope_depth, creation_order)` — strictly after parent effects, in the same wave on deep trees).
//! 2. **Re-dirtied existing effects** (from `Signal::set` during a flush) enqueue into
//!    `next_wave`.
//!
//! A flush ends because each effect runs at most [`MAX_FLUSH_ROUNDS`] times in it. One that would run
//! more often changes what it reads itself. It is stopped and reported, and all others go on: a long
//! way from one effect to the next is no loop.

use std::any::Any;
use std::cell::RefCell;
use std::panic::Location;
use std::rc::Rc;

use crate::boundary::{catch_boundary_panic, report_error_in_scope};
use crate::ids::{next_gen, DepId, EffectId, EffectSlotId, ObserverId, ScopeId};
use crate::memo::pull_memo;
use crate::runtime::{
    with_pinned_runtime, BatchGuard, ObserverFrame, RuntimeCore, RuntimeInner, ScopeRefGuard,
    UntrackGuard,
};

/// How often something can start over in one `flush()` before it counts as a loop: the runs of one
/// effect, and the rounds of hooks that wait for further hooks.
pub const MAX_FLUSH_ROUNDS: usize = 16;

/// Deterministic priority key for `current_wave` min-heap: parent scopes (`scope_depth`) always
/// execute before deeper child scopes, breaking ties by monotonic `creation_order`.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub(crate) struct WaveKey {
    pub(crate) scope_depth: u32,
    pub(crate) creation_order: u64,
    pub(crate) effect_id: EffectSlotId,
}

pub(crate) type PayloadEffectCallback = Rc<RefCell<dyn FnMut(&mut dyn Any)>>;

/// Stored effect closure representation (0 extra heap wrapper allocations on create or teardown).
#[derive(Clone)]
pub(crate) enum EffectFn {
    Plain(Rc<dyn Fn()>),
    WithPayload(PayloadEffectCallback),
}

pub(crate) struct EffectSlot {
    pub(crate) generation: u32,
    pub(crate) live: bool,
    pub(crate) owner_scope: ScopeId,
    pub(crate) scope_depth: u32,
    pub(crate) creation_order: u64,
    pub(crate) dirty: bool,
    pub(crate) queued: bool,
    pub(crate) has_run: bool,
    /// The flush it ran in last, and how often it did there.
    pub(crate) flush: u32,
    pub(crate) runs: u8,
    pub(crate) deps: Vec<(DepId, u64)>,
    pub(crate) run_fn: Option<EffectFn>,
    /// Where it was made.
    #[cfg(debug_assertions)]
    pub(crate) place: &'static Location<'static>,
}

/// Summary returned by [`flush`] / [`crate::ReactiveRuntime::flush`].
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct FlushResult {
    /// Number of synchronous waves executed. As many as the longest way from one effect to the next.
    pub passes: usize,
    /// Total number of effect executions that actually ran (excluding early-cutoff skips).
    pub effects_run: usize,
    /// Something started over more than [`MAX_FLUSH_ROUNDS`] times and was stopped. Everything else ran.
    pub cycle_detected: bool,
    /// Where the first effect was made that was stopped. Only in builds with debug assertions.
    pub cycle_at: Option<&'static Location<'static>>,
}

impl RuntimeCore {
    pub(crate) fn dispose_effect_slot(&mut self, id: EffectSlotId) -> Option<EffectFn> {
        let (old_deps, run_fn) = {
            let e = self.effects.get_mut(id.index as usize)?;
            if !e.live || e.generation != id.generation {
                return None;
            }
            e.live = false;
            e.dirty = false;
            e.queued = false;
            e.generation = next_gen(e.generation);
            let deps = core::mem::take(&mut e.deps);
            let run = e.run_fn.take();
            self.free_effects.push_back(id.index);
            #[cfg(feature = "devtools")]
            self.devtools.dispose_effect(id.index);
            (deps, run)
        };
        let obs = ObserverId::Effect(id);
        for &(dep, _) in &old_deps {
            self.unsubscribe_dep(dep, obs);
        }
        self.return_dep_scratch(old_deps);
        run_fn
    }
}

/// RAII guard resetting `is_flushing = false` on return or unwind.
struct FlushFlagGuard<'a> {
    rt: &'a RuntimeInner,
}

impl Drop for FlushFlagGuard<'_> {
    fn drop(&mut self) {
        self.rt.core.borrow_mut().is_flushing = false;
    }
}

/// RAII guard ensuring an effect's `ObserverFrame` is always popped on unwind.
struct EffectObserverGuard<'a> {
    rt: &'a RuntimeInner,
    prev_untrack_depth: u32,
    committed: bool,
}

impl<'a> EffectObserverGuard<'a> {
    fn enter(rt: &'a RuntimeInner, _eid: EffectSlotId) -> Self {
        let prev_untrack_depth = rt.untrack_depth.replace(0);
        {
            let mut core = rt.core.borrow_mut();
            let scratch = core.take_dep_scratch();
            core.observer_stack.push(ObserverFrame { deps: scratch });
        }
        Self {
            rt,
            prev_untrack_depth,
            committed: false,
        }
    }

    fn commit(mut self, eid: EffectSlotId) {
        self.committed = true;
        self.rt.untrack_depth.set(self.prev_untrack_depth);
        let mut core = self.rt.core.borrow_mut();
        let new_deps = core
            .observer_stack
            .pop()
            .map(|f| f.deps)
            .unwrap_or_default();
        let idx = eid.index as usize;
        let alive = core
            .effects
            .get(idx)
            .is_some_and(|e| e.live && e.generation == eid.generation);
        if !alive {
            core.return_dep_scratch(new_deps);
            return;
        }
        let mut old_deps = core::mem::take(&mut core.effects[idx].deps);
        core.commit_observer_deps(ObserverId::Effect(eid), &mut old_deps, new_deps);
        let self_mutated = old_deps
            .iter()
            .any(|&(dep, observed_ver)| core.dep_version(dep) != observed_ver);
        let e = &mut core.effects[idx];
        e.deps = old_deps;
        e.has_run = true;
        if self_mutated {
            core.mark_effect_dirty(eid, false);
        }
    }
}

impl Drop for EffectObserverGuard<'_> {
    fn drop(&mut self) {
        if self.committed {
            return;
        }
        self.rt.untrack_depth.set(self.prev_untrack_depth);
        let mut core = self.rt.core.borrow_mut();
        if let Some(frame) = core.observer_stack.pop() {
            core.return_dep_scratch(frame.deps);
        }
    }
}

/// Creates a reactive effect owned by the current scope.
#[inline(always)]
#[cfg_attr(debug_assertions, track_caller)]
pub fn create_effect(f: impl Fn() + 'static) -> EffectId {
    create_effect_raw(crate::scope::current_scope_id(), EffectFn::Plain(Rc::new(f)))
}

/// Creates a reactive effect owned by an explicit `scope`.
#[inline(always)]
#[cfg_attr(debug_assertions, track_caller)]
pub fn create_effect_in_scope(scope: ScopeId, f: impl Fn() + 'static) -> EffectId {
    create_effect_raw(scope, EffectFn::Plain(Rc::new(f)))
}

/// Creates a payload-receiving reactive effect owned by the current scope.
#[inline(always)]
#[cfg_attr(debug_assertions, track_caller)]
pub fn create_effect_with_payload(f: impl FnMut(&mut dyn Any) + 'static) -> EffectId {
    create_effect_raw(crate::scope::current_scope_id(), EffectFn::WithPayload(Rc::new(RefCell::new(f))))
}

/// Creates a payload-receiving reactive effect owned by an explicit `scope`.
#[inline(always)]
#[cfg_attr(debug_assertions, track_caller)]
pub fn create_effect_with_payload_in_scope(scope: ScopeId, f: impl FnMut(&mut dyn Any) + 'static) -> EffectId {
    create_effect_raw(scope, EffectFn::WithPayload(Rc::new(RefCell::new(f))))
}

#[inline(never)]
#[cfg_attr(debug_assertions, track_caller)]
fn create_effect_raw(scope: ScopeId, run_fn: EffectFn) -> EffectId {
    #[cfg(feature = "origins")]
    let run_fn = crate::origins::keep_writer(run_fn);
    #[cfg(debug_assertions)]
    let place = Location::caller();
    with_pinned_runtime(|rt| {
        let id = {
            let mut core = rt.core.borrow_mut();
            assert!(
                core.scopes.is_alive(scope),
                "cannot create Effect on disposed scope"
            );
            let depth = core.scopes.depth(scope);
            let order = core.next_creation_order;
            core.next_creation_order = order.wrapping_add(1);
            let id = if let Some(idx) = core.free_effects.pop_front() {
                let e = &mut core.effects[idx as usize];
                let generation = e.generation;
                e.live = true;
                e.owner_scope = scope;
                e.scope_depth = depth;
                e.creation_order = order;
                e.dirty = false;
                e.queued = false;
                e.has_run = false;
                e.runs = 0;
                e.deps.clear();
                e.run_fn = Some(run_fn);
                #[cfg(debug_assertions)]
                {
                    e.place = place;
                }
                EffectSlotId::new(idx, generation)
            } else {
                let idx = u32::try_from(core.effects.len()).expect("Effect limit exceeded");
                core.effects.push(EffectSlot {
                    generation: 1,
                    live: true,
                    owner_scope: scope,
                    scope_depth: depth,
                    creation_order: order,
                    dirty: false,
                    queued: false,
                    has_run: false,
                    flush: 0,
                    runs: 0,
                    deps: Vec::new(),
                    run_fn: Some(run_fn),
                    #[cfg(debug_assertions)]
                    place,
                });
                EffectSlotId::new(idx, 1)
            };
            core.scopes.records[scope.index as usize].owned_effects.push(id);
            core.mark_effect_dirty(id, true);
            EffectId::new(id.index, id.generation, rt.id)
        };
        rt.maybe_auto_flush();
        id
    })
}

/// Checks whether an already-executed effect still needs to re-run after pulling any `Memo` deps.
fn effect_deps_changed(rt: &Rc<RuntimeInner>, eid: EffectSlotId) -> bool {
    let dep_count = {
        let core = rt.core.borrow();
        let Some(e) = core
            .effects
            .get(eid.index as usize)
            .filter(|e| e.live && e.generation == eid.generation)
        else {
            return false;
        };
        if !e.has_run {
            return true;
        }
        e.deps.len()
    };

    for i in 0..dep_count {
        let (dep, observed_ver) = {
            let core = rt.core.borrow();
            let Some(e) = core
                .effects
                .get(eid.index as usize)
                .filter(|e| e.live && e.generation == eid.generation)
            else {
                return false;
            };
            if i >= e.deps.len() {
                return true;
            }
            e.deps[i]
        };
        if let DepId::Memo(mid) = dep {
            // If pulling a memo fails (e.g. faulted/disposed), skip running or let effect see it.
            if pull_memo(rt, mid).is_err() {
                return true;
            }
        }
        let cur_ver = rt.core.borrow().dep_version(dep);
        if cur_ver != observed_ver {
            return true;
        }
    }
    false
}

/// Runs reactive waves under `is_flushing = true` until none is left.
fn flush_waves(
    rt: &Rc<RuntimeInner>,
    payload: &mut Option<&mut dyn Any>,
    result: &mut FlushResult,
) {
    {
        let mut core = rt.core.borrow_mut();
        if core.is_flushing {
            return;
        }
        core.is_flushing = true;
    }
    let _flush_guard = FlushFlagGuard { rt };
    #[cfg(all(feature = "devtools", not(target_arch = "wasm32")))]
    let flush_started_at = std::time::Instant::now();

    loop {
        let wave_empty = rt.core.borrow().current_wave.is_empty();
        if wave_empty {
            // Promote any pending `next_wave` entries before exiting.
            let mut core = rt.core.borrow_mut();
            if core.next_wave.is_empty() {
                break;
            }
            let RuntimeCore {
                current_wave,
                next_wave,
                ..
            } = &mut *core;
            current_wave.promote_from(next_wave);
        }

        result.passes += 1;

        loop {
            let next_id = {
                let mut core = rt.core.borrow_mut();
                core.current_wave.pop().map(|k| k.effect_id)
            };
            let Some(eid) = next_id else {
                break;
            };

            // Validate `(generation, dirty, !scope_is_disposing_or_faulted)`.
            let maybe_run = {
                let mut core_guard = rt.core.borrow_mut();
                let core = &mut *core_guard;
                let Some(e) = core.effects.get_mut(eid.index as usize) else {
                    continue;
                };
                if !e.live || e.generation != eid.generation {
                    continue;
                }
                e.queued = false;
                if !e.dirty {
                    continue;
                }
                let owner = e.owner_scope;
                if core.scopes.is_disposing_or_dead(owner) || core.scopes.is_faulted(owner) {
                    e.dirty = false;
                    continue;
                }
                if !core.scopes.is_active(owner) {
                    continue;
                }
                Some((owner, e.has_run))
            };
            let Some((owner_scope, has_run)) = maybe_run else {
                continue;
            };

            // Glitch-free early cutoff: pull Memo deps inside panic boundary before running.
            if has_run {
                let dep_check = {
                    let _scope_guard = ScopeRefGuard::enter(rt, owner_scope);
                    catch_boundary_panic(|| effect_deps_changed(rt, eid))
                };
                match dep_check {
                    Ok(false) => {
                        let mut core = rt.core.borrow_mut();
                        if let Some(e) = core.effects.get_mut(eid.index as usize)
                            && e.live
                            && e.generation == eid.generation
                        {
                            e.dirty = false;
                        }
                        continue;
                    }
                    Ok(true) => {}
                    Err(captured) => {
                        {
                            let mut core = rt.core.borrow_mut();
                            if let Some(e) = core.effects.get_mut(eid.index as usize)
                                && e.live
                                && e.generation == eid.generation
                            {
                                e.dirty = false;
                            }
                        }
                        report_error_in_scope(rt, owner_scope, captured);
                        continue;
                    }
                }
            }

            // Re-verify alive & clone `run_fn` before releasing borrow.
            let run_fn = {
                let mut core_guard = rt.core.borrow_mut();
                let core = &mut *core_guard;
                let Some(e) = core.effects.get_mut(eid.index as usize) else {
                    continue;
                };
                if !e.live
                    || e.generation != eid.generation
                    || core.scopes.is_disposing_or_dead(owner_scope)
                    || core.scopes.is_faulted(owner_scope)
                {
                    e.dirty = false;
                    continue;
                }
                if !core.scopes.is_active(owner_scope) {
                    continue;
                }
                e.dirty = false;
                if e.flush != core.flush {
                    (e.flush, e.runs) = (core.flush, 0);
                }
                if usize::from(e.runs) == MAX_FLUSH_ROUNDS {
                    result.cycle_detected = true;
                    #[cfg(debug_assertions)]
                    result.cycle_at.get_or_insert(e.place);
                    continue;
                }
                e.runs += 1;
                e.run_fn.clone()
            };
            let Some(run_fn) = run_fn else {
                continue;
            };

            let _scope_guard = ScopeRefGuard::enter(rt, owner_scope);
            let obs_guard = EffectObserverGuard::enter(rt, eid);

            let mut fallback_unit: () = ();
            let outcome = match run_fn {
                EffectFn::Plain(f) => catch_boundary_panic(move || (f)()),
                EffectFn::WithPayload(f) => {
                    let payload_ref: &mut dyn Any = match payload.as_deref_mut() {
                        Some(p) => p,
                        None => &mut fallback_unit,
                    };
                    catch_boundary_panic(move || (f.borrow_mut())(payload_ref))
                }
            };
            result.effects_run += 1;
            #[cfg(feature = "devtools")]
            rt.core.borrow_mut().devtools.bump_effect_run(eid.index);

            match outcome {
                Ok(()) => {
                    if rt.core.borrow().scopes.is_faulted(owner_scope) {
                        drop(obs_guard);
                    } else {
                        obs_guard.commit(eid);
                    }
                }
                Err(captured) => {
                    drop(obs_guard);
                    report_error_in_scope(rt, owner_scope, captured);
                }
            }
        }

        // End-of-wave hook (used by `core/view` to flush `dirty_parents`).
        let eow = rt.core.borrow().end_of_wave_hook.as_ref().map(Rc::clone);
        if let Some(hook) = eow {
            hook.borrow_mut()();
        }

        // Move `next_wave` -> `current_wave` (O(1) buffer swap, 0 allocs!).
        let has_next = {
            let mut core = rt.core.borrow_mut();
            let any = !core.next_wave.is_empty();
            if any {
                let RuntimeCore {
                    current_wave,
                    next_wave,
                    ..
                } = &mut *core;
                current_wave.promote_from(next_wave);
            }
            any
        };
        if !has_next {
            break;
        }
    }

    #[cfg(feature = "devtools")]
    if result.effects_run > 0 || result.cycle_detected {
        #[cfg(not(target_arch = "wasm32"))]
        let duration_us = flush_started_at
            .elapsed()
            .as_micros()
            .min(u128::from(u32::MAX)) as u32;
        #[cfg(target_arch = "wasm32")]
        let duration_us = 0u32;
        rt.core.borrow_mut().devtools.finish_flush(
            result.passes.min(usize::from(u16::MAX)) as u16,
            result.effects_run.min(u32::MAX as usize) as u32,
            result.cycle_detected,
            duration_us,
        );
    }
}

/// RAII guard ensuring flush-deferred scoped snapshots are drained when `flush_inner` exits
/// (normally or on unwind).
struct DeferredScopedSnapshotDrainGuard<'a> {
    rt: &'a RuntimeInner,
}

impl Drop for DeferredScopedSnapshotDrainGuard<'_> {
    fn drop(&mut self) {
        crate::state_slab::scoped::drain_deferred_scoped_snapshots_inner(self.rt);
    }
}

/// Executes the synchronous two-wave ping-pong effect flush, end-of-wave hooks, post-mount hooks,
/// and Frame-0 hot-reload finalization.
pub(crate) fn flush_inner(
    rt: &Rc<RuntimeInner>,
    mut payload: Option<&mut dyn Any>,
) -> FlushResult {
    {
        let mut core = rt.core.borrow_mut();
        if core.is_flushing {
            return FlushResult::default();
        }
        core.flush = core.flush.wrapping_add(1);
    }
    let _deferred_snap_guard = DeferredScopedSnapshotDrainGuard { rt };

    let mut result = FlushResult::default();
    flush_waves(rt, &mut payload, &mut result);

    // `is_flushing` is now `false`! Run `on_post_mount` hooks FIFO outside runtime borrows,
    // routing any panics to `report_error_in_scope` and looping back to flush any effects queued
    // by post-mount hooks.
    let mut hook_rounds = 0usize;
    loop {
        let hooks = {
            let mut core = rt.core.borrow_mut();
            if core.post_mount_hooks.is_empty() {
                break;
            }
            core::mem::take(&mut core.post_mount_hooks)
        };
        for (owner_scope, hook) in hooks {
            let should_run = {
                let core = rt.core.borrow();
                core.scopes.is_alive(owner_scope) && !core.scopes.is_faulted(owner_scope)
            };
            if !should_run {
                continue;
            }
            let _scope_guard = ScopeRefGuard::enter(rt, owner_scope);
            if let Err(captured) = catch_boundary_panic(hook) {
                report_error_in_scope(rt, owner_scope, captured);
            }
        }

        let has_more_effects = {
            let core = rt.core.borrow();
            !core.current_wave.is_empty() || !core.next_wave.is_empty()
        };
        if has_more_effects {
            flush_waves(rt, &mut payload, &mut result);
        }

        hook_rounds += 1;
        if hook_rounds >= MAX_FLUSH_ROUNDS {
            let mut core = rt.core.borrow_mut();
            if !core.post_mount_hooks.is_empty() {
                result.cycle_detected = true;
                core.post_mount_hooks.clear();
            }
            break;
        }
    }

    // Strictly clear staged Frame-0 hydration state after Frame-0 flush completes outside mounts!
    if rt.component_mount_depth.get() == 0
        && rt
            .state_slab
            .try_borrow()
            .is_ok_and(|s| s.has_pending_hydration())
    {
        let had_remap = if let Ok(mut slab) = rt.state_slab.try_borrow_mut() {
            let remap = slab.active_place_remap().is_some();
            slab.finish_frame_zero();
            remap
        } else {
            false
        };
        if had_remap {
            rt.core.borrow_mut().scopes.clear_stale_old_path_hashes();
        }
    }

    result
}

/// Runs `f` with dependency tracking suspended.
#[inline]
pub fn untrack<R>(f: impl FnOnce() -> R) -> R {
    let _guard = UntrackGuard::enter();
    f()
}

/// Batches reactive writes, deferring `FlushMode::Auto` flush until the outermost `batch` exits
/// normally (skipping auto-flush if unwinding).
#[inline]
pub fn batch<R>(f: impl FnOnce() -> R) -> R {
    let _guard = BatchGuard::enter();
    f()
}

/// Flushes pending effects on the active [`crate::ReactiveRuntime`].
#[inline]
pub fn flush() -> FlushResult {
    with_pinned_runtime(|rt| flush_inner(rt, None))
}

/// Flushes pending effects on the active [`crate::ReactiveRuntime`], forwarding `payload` to
/// [`create_effect_with_payload`] closures.
#[inline]
pub fn flush_with_payload(payload: &mut dyn Any) -> FlushResult {
    with_pinned_runtime(|rt| flush_inner(rt, Some(payload)))
}
