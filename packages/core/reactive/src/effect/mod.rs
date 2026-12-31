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

mod flush;

use std::any::Any;
use std::cell::RefCell;
use std::panic::Location;
use std::rc::Rc;

use crate::ids::{next_gen, DepId, EffectId, EffectSlotId, ObserverId, ScopeId};
use crate::memo::pull_memo;
use crate::runtime::{
    with_pinned_runtime, BatchGuard, ObserverFrame, RuntimeCore, RuntimeInner, UntrackGuard,
};

use flush::flush_inner;

struct PayloadFlushGuard<'a> {
    rt: &'a RuntimeInner,
    prev: Option<bool>,
}

impl Drop for PayloadFlushGuard<'_> {
    fn drop(&mut self) {
        self.rt.flush_has_payload.set(self.prev);
    }
}

pub(crate) fn run_flush(rt: &Rc<RuntimeInner>, payload: Option<&mut dyn Any>) -> FlushResult {
    let prev = rt.flush_has_payload.replace(Some(payload.is_some()));
    let _guard = PayloadFlushGuard { rt, prev };
    flush_inner(rt, payload)
}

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
    pub(crate) dirty_count: u64,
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

/// RAII guard ensuring an effect's `ObserverFrame` is always popped on unwind.
pub(super) struct EffectObserverGuard<'a> {
    rt: &'a RuntimeInner,
    prev_untrack_depth: u32,
    prev_effect: Option<EffectSlotId>,
    committed: bool,
}

impl<'a> EffectObserverGuard<'a> {
    pub(super) fn enter(rt: &'a RuntimeInner, eid: EffectSlotId) -> Self {
        let prev_effect = rt.current_effect.replace(Some(eid));
        let prev_untrack_depth = rt.untrack_depth.replace(0);
        {
            let mut core = rt.core.borrow_mut();
            let scratch = core.take_dep_scratch();
            core.observer_stack.push(ObserverFrame { deps: scratch });
        }
        Self {
            rt,
            prev_untrack_depth,
            prev_effect,
            committed: false,
        }
    }

    pub(super) fn commit(mut self, eid: EffectSlotId) {
        self.committed = true;
        self.rt.current_effect.set(self.prev_effect);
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
        self.rt.current_effect.set(self.prev_effect);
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
    create_effect_raw(
        crate::scope::current_scope_id(),
        EffectFn::WithPayload(Rc::new(RefCell::new(f))),
    )
}

/// Creates a payload-receiving reactive effect owned by an explicit `scope`.
#[inline(always)]
#[cfg_attr(debug_assertions, track_caller)]
pub fn create_effect_with_payload_in_scope(
    scope: ScopeId,
    f: impl FnMut(&mut dyn Any) + 'static,
) -> EffectId {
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
                e.dirty_count = 0;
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
                    dirty_count: 0,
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
pub(crate) fn effect_deps_changed(rt: &Rc<RuntimeInner>, eid: EffectSlotId) -> bool {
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

/// Flushes pending plain effects and post-mount hooks on the active [`crate::ReactiveRuntime`].
/// Payload-receiving effects stay dirty until [`flush_with_payload`] supplies their payload.
#[inline]
pub fn flush() -> FlushResult {
    with_pinned_runtime(|rt| run_flush(rt, None))
}

/// Flushes pending effects on the active [`crate::ReactiveRuntime`], forwarding `payload` to
/// [`create_effect_with_payload`] closures.
#[inline]
pub fn flush_with_payload(payload: &mut dyn Any) -> FlushResult {
    with_pinned_runtime(|rt| run_flush(rt, Some(payload)))
}
