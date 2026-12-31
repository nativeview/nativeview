//! Two-wave effect flushing, post-mount hook draining, and payload-effect deferral.

use std::any::Any;
use std::rc::Rc;

use crate::boundary::{catch_boundary_panic, report_error_in_scope};
use crate::ids::{InlineVec, ScopeId};
use crate::runtime::{RuntimeCore, RuntimeInner, ScopeRefGuard};

use super::{
    effect_deps_changed, EffectFn, EffectObserverGuard, FlushResult, WaveKey, MAX_FLUSH_ROUNDS,
};

/// RAII guard resetting `is_flushing = false` on return or unwind.
struct FlushFlagGuard<'a> {
    rt: &'a RuntimeInner,
}

impl Drop for FlushFlagGuard<'_> {
    fn drop(&mut self) {
        self.rt.core.borrow_mut().is_flushing = false;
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

/// RAII guard re-enqueuing payload-receiving effects deferred during a payload-less [`super::flush`]
/// so the subsequent [`super::flush_with_payload`] runs them with the real transaction payload.
struct DeferredPayloadEffectsGuard<'a> {
    rt: &'a RuntimeInner,
    keys: InlineVec<WaveKey, 16>,
}

impl DeferredPayloadEffectsGuard<'_> {
    fn requeue(&mut self) {
        if self.keys.is_empty() {
            return;
        }
        let mut core_guard = self.rt.core.borrow_mut();
        let core = &mut *core_guard;
        self.keys.drain_fifo(|key| {
            let eid = key.effect_id;
            let Some(e) = core.effects.get_mut(eid.index as usize) else {
                return;
            };
            if !e.live || e.generation != eid.generation {
                return;
            }
            let owner = e.owner_scope;
            if core.scopes.is_disposing_or_dead(owner) {
                e.dirty = false;
                e.queued = false;
                return;
            }
            if !e.dirty || !core.scopes.is_active(owner) || core.scopes.is_faulted(owner) {
                e.queued = false;
                return;
            }
            e.queued = true;
            core.current_wave.push(key);
        });
    }
}

impl Drop for DeferredPayloadEffectsGuard<'_> {
    fn drop(&mut self) {
        self.requeue();
    }
}

/// Runs reactive waves under `is_flushing = true` until none is left.
fn flush_waves(
    rt: &Rc<RuntimeInner>,
    payload: &mut Option<&mut dyn Any>,
    deferred_payload: &mut InlineVec<WaveKey, 16>,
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

        let mut wave_processed = false;

        loop {
            let next_key = {
                let mut core = rt.core.borrow_mut();
                core.current_wave.pop()
            };
            let Some(key) = next_key else {
                break;
            };
            let eid = key.effect_id;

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
                if !e.dirty {
                    e.queued = false;
                    continue;
                }
                let owner = e.owner_scope;
                if core.scopes.is_disposing_or_dead(owner) {
                    e.dirty = false;
                    e.queued = false;
                    continue;
                }
                if !core.scopes.is_active(owner) || core.scopes.is_faulted(owner) {
                    e.queued = false;
                    continue;
                }
                // Payload-bearing effects (e.g. view prop/control-flow commits needing `&mut Transaction`)
                // cannot execute during a payload-less `flush()`. Keep `dirty = true` and `queued = true`
                // so concurrent signal writes do not spin extra waves, then re-enqueue on exit.
                if payload.is_none() && matches!(e.run_fn, Some(EffectFn::WithPayload(_))) {
                    deferred_payload.push(key);
                    continue;
                }
                e.queued = false;
                Some((owner, e.has_run))
            };
            let Some((owner_scope, has_run)) = maybe_run else {
                continue;
            };
            wave_processed = true;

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
                {
                    e.dirty = false;
                    continue;
                }
                if !core.scopes.is_active(owner_scope) || core.scopes.is_faulted(owner_scope) {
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

            let outcome = match run_fn {
                EffectFn::Plain(f) => catch_boundary_panic(move || (f)()),
                EffectFn::WithPayload(f) => {
                    let Some(payload_ref) = payload.as_deref_mut() else {
                        continue;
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

        if wave_processed {
            result.passes += 1;

            // End-of-wave hook (used by `core/view` to flush `dirty_parents`).
            let eow = rt.core.borrow().end_of_wave_hook.as_ref().map(Rc::clone);
            if let Some(hook) = eow {
                hook.borrow_mut()();
            }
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

/// Drops an unexecuted `on_post_mount` hook inside a panic boundary so a panicking destructor
/// cannot abort across sibling hooks. Only live, unfaulted scopes route drop panics to
/// `report_error_in_scope`; dead or already-faulted scopes isolate drop panics silently (matching
/// `dispose_scope`) so they never escalate to outer boundaries or pollute `unhandled_error`.
fn drop_post_mount_hook(
    rt: &Rc<RuntimeInner>,
    owner_scope: ScopeId,
    hook: Box<dyn FnOnce()>,
    report_on_panic: bool,
) {
    let epoch_before = if report_on_panic {
        rt.core.borrow().scopes.fault_epoch(owner_scope)
    } else {
        0
    };
    let _scope_guard = ScopeRefGuard::enter(rt, owner_scope);
    if let Err(captured) = catch_boundary_panic(move || drop(hook))
        && report_on_panic
    {
        let still_reportable = {
            let core = rt.core.borrow();
            core.scopes.is_alive(owner_scope)
                && !core.scopes.is_faulted(owner_scope)
                && core.scopes.fault_epoch(owner_scope) == epoch_before
        };
        if still_reportable {
            report_error_in_scope(rt, owner_scope, captured);
        }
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
    let mut deferred_payload = DeferredPayloadEffectsGuard {
        rt,
        keys: InlineVec::new(),
    };

    let mut result = FlushResult::default();
    flush_waves(rt, &mut payload, &mut deferred_payload.keys, &mut result);
    deferred_payload.requeue();

    // `is_flushing` is now `false`! Run `on_post_mount` hooks FIFO outside runtime borrows,
    // routing any panics to `report_error_in_scope` and looping back to flush any effects queued
    // by post-mount hooks. Deferred payload effects are already back in `current_wave` so a hook
    // invoking `flush_with_payload` executes them immediately.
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
                drop_post_mount_hook(rt, owner_scope, hook, false);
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
            flush_waves(rt, &mut payload, &mut deferred_payload.keys, &mut result);
            deferred_payload.requeue();
        }

        hook_rounds += 1;
        if hook_rounds >= MAX_FLUSH_ROUNDS {
            let dropped_hooks = {
                let mut core = rt.core.borrow_mut();
                if !core.post_mount_hooks.is_empty() {
                    result.cycle_detected = true;
                    core::mem::take(&mut core.post_mount_hooks)
                } else {
                    Vec::new()
                }
            };
            for (owner_scope, hook) in dropped_hooks {
                let should_report = {
                    let core = rt.core.borrow();
                    core.scopes.is_alive(owner_scope) && !core.scopes.is_faulted(owner_scope)
                };
                drop_post_mount_hook(rt, owner_scope, hook, should_report);
            }
            break;
        }
    }

    // Strictly clear staged Frame-0 hydration state after Frame-0 flush completes outside mounts!
    let all_effects_drained = {
        let core = rt.core.borrow();
        core.current_wave.is_empty() && core.next_wave.is_empty()
    };
    if all_effects_drained
        && deferred_payload.keys.is_empty()
        && rt.component_mount_depth.get() == 0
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
