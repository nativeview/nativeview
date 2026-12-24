//! Glitch-free Push-Pull `Memo<T>` (`Clean | Check | Dirty | Evaluating`) with monotonic
//! `version: u64` and unwind/fault-safe RAII `EvalGuard`.

use core::fmt;
use core::hash::{Hash, Hasher};
use core::marker::PhantomData;
use core::panic::Location;
use std::any::{Any, TypeId};
use std::cell::RefCell;
use std::rc::Rc;

use crate::ids::{
    next_gen, DepId, InlineSubSet, MemoId, ObserverId, ReactiveError, RuntimeId, ScopeId,
};
use crate::runtime::{
    try_with_owned_runtime, try_with_pinned_owned_runtime, with_pinned_runtime, ObserverFrame,
    RuntimeCore, RuntimeInner, ScopeRefGuard,
};
use crate::signal::ReadSignal;

/// Evaluation state of a Push-Pull [`Memo<T>`].
///
/// The discriminant is the devtools wire byte ([`crate::ReactiveMemoInfo::state`]).
#[derive(Clone, Copy, PartialEq, Eq, Debug, nativeview_abi::ReprEnum)]
#[repr(u8)]
pub enum MemoState {
    /// Cached value is up to date with all upstream dependencies.
    Clean = 0,
    /// An upstream dependency may have changed; verify before recomputing.
    Check = 1,
    /// At least one upstream dependency changed; recomputation is required on next read.
    Dirty = 2,
    /// Currently executing its compute closure (used to detect cyclic memo reads).
    Evaluating = 3,
}

pub(crate) trait MemoEvaluator: Any {
    /// Evaluates the memo closure, compares with cached `T`, updates cache iff changed,
    /// drops previous `T` outside internal borrows, and returns `true` iff value changed
    /// (or was computed for the first time).
    fn eval_and_update(&self) -> bool;
    /// Borrows the cached `&T` as `*const ()` after verifying `TypeId::of::<T>() == expected_type`.
    fn with_cached_erased(
        &self,
        expected_type: TypeId,
        f: &mut dyn FnMut(*const ()),
    ) -> Result<(), ReactiveError>;
}

struct TypedMemoEval<T: 'static> {
    compute: Box<dyn Fn() -> T>,
    eq_fn: fn(&T, &T) -> bool,
    cached: RefCell<Option<T>>,
}

impl<T: 'static> MemoEvaluator for TypedMemoEval<T> {
    fn eval_and_update(&self) -> bool {
        let next = (self.compute)();
        let mut slot = self.cached.borrow_mut();
        match slot.as_ref() {
            Some(prev) if (self.eq_fn)(prev, &next) => false,
            _ => {
                let old = slot.replace(next);
                drop(slot);
                drop(old);
                true
            }
        }
    }

    fn with_cached_erased(
        &self,
        expected_type: TypeId,
        f: &mut dyn FnMut(*const ()),
    ) -> Result<(), ReactiveError> {
        if TypeId::of::<T>() != expected_type {
            return Err(ReactiveError::TypeMismatch);
        }
        let guard = self
            .cached
            .try_borrow()
            .map_err(|_| ReactiveError::BorrowConflict)?;
        let val = guard.as_ref().ok_or(ReactiveError::Disposed)?;
        f(core::ptr::from_ref(val).cast::<()>());
        Ok(())
    }
}

pub(crate) struct MemoSlot {
    pub(crate) generation: u32,
    pub(crate) live: bool,
    pub(crate) owner_scope: ScopeId,
    pub(crate) state: MemoState,
    pub(crate) version: u64,
    pub(crate) visit_epoch: u64,
    pub(crate) subs: InlineSubSet,
    pub(crate) deps: Vec<(DepId, u64)>,
    pub(crate) evaluator: Option<Rc<dyn MemoEvaluator>>,
}

impl RuntimeCore {
    pub(crate) fn dispose_memo_slot(&mut self, id: MemoId) -> Option<Rc<dyn Any>> {
        let (old_deps, eval_rc) = {
            let m = self.memos.get_mut(id.index as usize)?;
            if !m.live || m.generation != id.generation {
                return None;
            }
            m.live = false;
            m.generation = next_gen(m.generation);
            m.state = MemoState::Dirty;
            m.visit_epoch = 0;
            m.subs.clear();
            let deps = core::mem::take(&mut m.deps);
            let eval = m.evaluator.take();
            self.free_memos.push_back(id.index);
            (deps, eval)
        };
        let obs = ObserverId::Memo(id);
        for &(dep, _) in &old_deps {
            self.unsubscribe_dep(dep, obs);
        }
        self.return_dep_scratch(old_deps);
        eval_rc.map(|rc| rc as Rc<dyn Any>)
    }
}

/// RAII guard protecting `Memo` evaluation against panics and non-unwinding `throw_error` faults.
///
/// On drop without `commit()`, ALWAYS pops `ObserverStack` and resets `Evaluating -> Dirty`,
/// preserving previously recorded dependencies intact (never poisoning `Evaluating` or marking
/// a failed evaluation `Clean`).
struct EvalGuard<'a> {
    rt: &'a RuntimeInner,
    memo_id: MemoId,
    prev_untrack_depth: u32,
    committed: bool,
}

impl<'a> EvalGuard<'a> {
    fn enter(rt: &'a RuntimeInner, memo_id: MemoId) -> Self {
        let prev_untrack_depth = rt.untrack_depth.replace(0);
        {
            let mut core = rt.core.borrow_mut();
            let scratch = core.take_dep_scratch();
            if let Some(m) = core.memos.get_mut(memo_id.index as usize)
                && m.live
                && m.generation == memo_id.generation
            {
                m.state = MemoState::Evaluating;
            }
            core.observer_stack.push(ObserverFrame { deps: scratch });
        }
        Self {
            rt,
            memo_id,
            prev_untrack_depth,
            committed: false,
        }
    }

    fn commit(mut self, changed: bool) {
        self.committed = true;
        self.rt.untrack_depth.set(self.prev_untrack_depth);
        let mut core = self.rt.core.borrow_mut();
        let new_deps = core
            .observer_stack
            .pop()
            .map(|f| f.deps)
            .unwrap_or_default();
        let idx = self.memo_id.index as usize;
        let alive = core
            .memos
            .get(idx)
            .is_some_and(|m| m.live && m.generation == self.memo_id.generation);
        if !alive {
            core.return_dep_scratch(new_deps);
            return;
        }
        let mut old_deps = core::mem::take(&mut core.memos[idx].deps);
        core.commit_observer_deps(ObserverId::Memo(self.memo_id), &mut old_deps, new_deps);
        let m = &mut core.memos[idx];
        m.deps = old_deps;
        if changed {
            m.version = m.version.wrapping_add(1).max(1);
        }
        m.state = MemoState::Clean;
    }
}

impl Drop for EvalGuard<'_> {
    fn drop(&mut self) {
        if self.committed {
            return;
        }
        self.rt.untrack_depth.set(self.prev_untrack_depth);
        let mut core = self.rt.core.borrow_mut();
        if let Some(frame) = core.observer_stack.pop() {
            core.return_dep_scratch(frame.deps);
        }
        if let Some(m) = core.memos.get_mut(self.memo_id.index as usize)
            && m.live
            && m.generation == self.memo_id.generation
            && m.state == MemoState::Evaluating
        {
            // Reset `Evaluating -> Dirty`, preserving `m.deps` intact!
            m.state = MemoState::Dirty;
        }
    }
}

/// Pulls `mid` up to date (`Clean`), resolving upstream `Check`/`Dirty` dependencies in order.
pub(crate) fn pull_memo(rt: &Rc<RuntimeInner>, mid: MemoId) -> Result<(), ReactiveError> {
    let state = {
        let core = rt.core.borrow();
        let m = core
            .memos
            .get(mid.index as usize)
            .filter(|m| m.live && m.generation == mid.generation)
            .ok_or(ReactiveError::Disposed)?;
        m.state
    };

    match state {
        MemoState::Clean => return Ok(()),
        MemoState::Evaluating => return Err(ReactiveError::CycleDetected),
        MemoState::Check => {
            // Pull recorded upstream deps in order; recompute only if some dep's version changed.
            let dep_count = {
                let core = rt.core.borrow();
                let m = core
                    .memos
                    .get(mid.index as usize)
                    .filter(|m| m.live && m.generation == mid.generation)
                    .ok_or(ReactiveError::Disposed)?;
                m.deps.len()
            };
            let mut any_changed = false;
            for i in 0..dep_count {
                let (dep, observed_ver) = {
                    let core = rt.core.borrow();
                    let m = core
                        .memos
                        .get(mid.index as usize)
                        .filter(|m| m.live && m.generation == mid.generation)
                        .ok_or(ReactiveError::Disposed)?;
                    if i >= m.deps.len() {
                        break;
                    }
                    m.deps[i]
                };
                if let DepId::Memo(up_mid) = dep {
                    pull_memo(rt, up_mid)?;
                }
                let cur_ver = rt.core.borrow().dep_version(dep);
                if cur_ver != observed_ver {
                    any_changed = true;
                    break;
                }
            }
            if !any_changed {
                let mut core = rt.core.borrow_mut();
                if let Some(m) = core.memos.get_mut(mid.index as usize)
                    && m.live
                    && m.generation == mid.generation
                    && m.state == MemoState::Check
                {
                    m.state = MemoState::Clean;
                }
                return Ok(());
            }
        }
        MemoState::Dirty => {}
    }

    // Recompute under RAII `ScopeGuard` + `EvalGuard`.
    let (owner_scope, evaluator) = {
        let core = rt.core.borrow();
        let m = core
            .memos
            .get(mid.index as usize)
            .filter(|m| m.live && m.generation == mid.generation)
            .ok_or(ReactiveError::Disposed)?;
        if !core.scopes.is_alive(m.owner_scope) {
            return Err(ReactiveError::Disposed);
        }
        let eval = m.evaluator.as_ref().ok_or(ReactiveError::Disposed)?;
        (m.owner_scope, Rc::clone(eval))
    };

    let _scope_guard = ScopeRefGuard::enter(rt, owner_scope);
    let eval_guard = EvalGuard::enter(rt, mid);

    let changed = evaluator.eval_and_update();

    // If `throw_error` faulted `owner_scope` during computation, drop `eval_guard` uncommitted
    // so `Evaluating -> Dirty` resets cleanly and recorded deps stay intact!
    if rt.core.borrow().scopes.is_faulted(owner_scope) {
        drop(eval_guard);
        return Err(ReactiveError::Disposed);
    }

    eval_guard.commit(changed);
    Ok(())
}

#[cfg_attr(target_arch = "wasm32", inline(never))]
fn register_memo_slot(scope: ScopeId, eval: Rc<dyn MemoEvaluator>) -> (MemoId, RuntimeId) {
    with_pinned_runtime(|rt| {
        let mut core = rt.core.borrow_mut();
        assert!(
            core.scopes.is_alive(scope),
            "cannot create Memo on disposed scope"
        );
        let id = if let Some(idx) = core.free_memos.pop_front() {
            let m = &mut core.memos[idx as usize];
            let generation = m.generation;
            m.live = true;
            m.owner_scope = scope;
            m.state = MemoState::Dirty;
            m.version = 0;
            m.visit_epoch = 0;
            m.subs.clear();
            m.deps.clear();
            m.evaluator = Some(eval);
            MemoId::new(idx, generation)
        } else {
            let idx = u32::try_from(core.memos.len()).expect("Memo limit exceeded");
            core.memos.push(MemoSlot {
                generation: 1,
                live: true,
                owner_scope: scope,
                state: MemoState::Dirty,
                version: 0,
                visit_epoch: 0,
                subs: InlineSubSet::new(),
                deps: Vec::new(),
                evaluator: Some(eval),
            });
            MemoId::new(idx, 1)
        };
        core.scopes.records[scope.index as usize].owned_memos.push(id);
        (id, rt.id)
    })
}

#[cfg_attr(target_arch = "wasm32", inline(never))]
pub(crate) fn memo_is_alive(runtime_id: RuntimeId, index: u32, generation: u32) -> bool {
    try_with_owned_runtime(runtime_id, |rt| {
        let core = rt.core.borrow();
        core.memos
            .get(index as usize)
            .is_some_and(|m| m.live && m.generation == generation)
    })
    .unwrap_or(false)
}

#[cfg_attr(target_arch = "wasm32", inline(never))]
fn memo_state(runtime_id: RuntimeId, index: u32, generation: u32) -> Option<MemoState> {
    try_with_owned_runtime(runtime_id, |rt| {
        let core = rt.core.borrow();
        core.memos
            .get(index as usize)
            .filter(|m| m.live && m.generation == generation)
            .map(|m| m.state)
    })
    .ok()
    .flatten()
}

/// Non-generic core implementation of `Memo<T>::try_with`: resolves the memo evaluator (fast path
/// when already `Clean`, otherwise pulling upstream deps), tracks dependency on the active
/// observer, verifies `expected_type`, and invokes `f` with the cached `*const T` (0 allocs).
#[cfg_attr(target_arch = "wasm32", inline(never))]
pub(crate) fn read_memo_erased(
    runtime_id: RuntimeId,
    mid: MemoId,
    expected_type: TypeId,
    caller: &'static Location<'static>,
    f: &mut dyn FnMut(*const ()),
) -> Result<(), ReactiveError> {
    // Fast path: if already Clean, zero user code runs so avoid Rc::clone on RuntimeInner.
    let fast_eval = try_with_owned_runtime(runtime_id, |rt| {
        let eval = {
            let core = rt.core.borrow();
            let m = core
                .memos
                .get(mid.index as usize)
                .filter(|m| m.live && m.generation == mid.generation)
                .ok_or(ReactiveError::Disposed)?;
            if m.state != MemoState::Clean {
                return Ok(None);
            }
            let eval = m.evaluator.as_ref().ok_or(ReactiveError::Disposed)?;
            Rc::clone(eval)
        };
        rt.maybe_track_read(DepId::Memo(mid), caller);
        Ok(Some(eval))
    })??;

    let eval_rc = match fast_eval {
        Some(eval) => eval,
        None => try_with_pinned_owned_runtime(runtime_id, |rt| {
            pull_memo(rt, mid)?;
            rt.maybe_track_read(DepId::Memo(mid), caller);
            let core = rt.core.borrow();
            let m = core
                .memos
                .get(mid.index as usize)
                .filter(|m| m.live && m.generation == mid.generation)
                .ok_or(ReactiveError::Disposed)?;
            let eval = m.evaluator.as_ref().ok_or(ReactiveError::Disposed)?;
            Ok(Rc::clone(eval))
        })??,
    };

    eval_rc.with_cached_erased(expected_type, f)
}

/// Owner-qualified `Copy` glitch-free Push-Pull derived computation handle.
#[repr(C)]
pub struct Memo<T: 'static> {
    pub(crate) index: u32,
    pub(crate) generation: u32,
    pub(crate) runtime_id: RuntimeId,
    _marker: PhantomData<fn() -> T>,
}

impl<T: 'static> Clone for Memo<T> {
    #[inline(always)]
    fn clone(&self) -> Self {
        *self
    }
}
impl<T: 'static> Copy for Memo<T> {}
impl<T: 'static> PartialEq for Memo<T> {
    #[inline(always)]
    fn eq(&self, other: &Self) -> bool {
        self.runtime_id == other.runtime_id
            && self.index == other.index
            && self.generation == other.generation
    }
}
impl<T: 'static> Eq for Memo<T> {}
impl<T: 'static> Hash for Memo<T> {
    #[inline(always)]
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.runtime_id.hash(state);
        self.index.hash(state);
        self.generation.hash(state);
    }
}
impl<T: 'static> fmt::Debug for Memo<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Memo({}@{}#r{})",
            self.index,
            self.generation,
            self.runtime_id.get()
        )
    }
}

impl<T: 'static> Memo<T> {
    #[inline(always)]
    pub(crate) const fn from_raw(id: MemoId, runtime_id: RuntimeId) -> Self {
        Self {
            index: id.index,
            generation: id.generation,
            runtime_id,
            _marker: PhantomData,
        }
    }

    #[inline(always)]
    pub(crate) const fn memo_id(self) -> MemoId {
        MemoId::new(self.index, self.generation)
    }

    /// Creates a lazy Push-Pull [`Memo<T>`] owned by the current scope.
    pub fn new(compute: impl Fn() -> T + 'static) -> Self
    where
        T: PartialEq,
    {
        let scope = crate::scope::current_scope_id();
        Self::new_in_scope(scope, compute)
    }

    /// Creates a lazy Push-Pull [`Memo<T>`] owned by an explicit `scope`.
    pub fn new_in_scope(scope: ScopeId, compute: impl Fn() -> T + 'static) -> Self
    where
        T: PartialEq,
    {
        let eval: Rc<dyn MemoEvaluator> = Rc::new(TypedMemoEval {
            compute: Box::new(compute),
            eq_fn: PartialEq::eq,
            cached: RefCell::new(None),
        });
        let (id, runtime_id) = register_memo_slot(scope, eval);
        Self::from_raw(id, runtime_id)
    }

    /// Returns `true` if this memo's owning scope is still alive on its owning runtime.
    #[inline(always)]
    pub fn is_alive(self) -> bool {
        memo_is_alive(self.runtime_id, self.index, self.generation)
    }

    /// Returns this memo's current Push-Pull [`MemoState`] (useful for diagnostics/tests).
    #[inline(always)]
    pub fn state(self) -> Option<MemoState> {
        memo_state(self.runtime_id, self.index, self.generation)
    }

    /// Pulls the memo up to date (if needed), tracks dependency on the active observer, and
    /// borrows the cached `&T` inside `f` (0 clones!).
    #[track_caller]
    #[inline(always)]
    pub fn try_with<R>(self, f: impl FnOnce(&T) -> R) -> Result<R, ReactiveError> {
        let mut f = Some(f);
        let mut out: Option<R> = None;
        read_memo_erased(
            self.runtime_id,
            self.memo_id(),
            TypeId::of::<T>(),
            Location::caller(),
            &mut |ptr| {
                if let Some(func) = f.take() {
                    // SAFETY: `read_memo_erased` verified `TypeId::of::<T>()`.
                    out = Some(func(unsafe { &*ptr.cast::<T>() }));
                }
            },
        )?;
        out.ok_or(ReactiveError::Disposed)
    }

    /// Returns a type-erased read handle for zero-monomorphization prop dispatch.
    #[doc(hidden)]
    #[inline(always)]
    pub const fn erased(self) -> crate::signal::ErasedReadHandle {
        crate::signal::ErasedReadHandle::from_memo(self.runtime_id, self.index, self.generation)
    }

    /// Pulls the memo up to date, tracks it on the active observer, and borrows `&T` inside `f`.
    #[track_caller]
    #[inline]
    pub fn with<R>(self, f: impl FnOnce(&T) -> R) -> R {
        self.try_with(f).expect("Memo::with failed")
    }

    /// Pulls the memo up to date, tracks it on the active observer, and returns a cloned `T`.
    #[track_caller]
    #[inline]
    pub fn get(self) -> T
    where
        T: Clone,
    {
        self.with(Clone::clone)
    }

    /// Fallible variant of [`Self::get`] returning `Err(ReactiveError)` if disposed or cyclic.
    #[track_caller]
    #[inline]
    pub fn try_read(self) -> Result<T, ReactiveError>
    where
        T: Clone,
    {
        self.try_with(Clone::clone)
    }

    /// Reads and clones the memo's value without subscribing the active observer.
    #[inline]
    pub fn peek(self) -> T
    where
        T: Clone,
    {
        crate::effect::untrack(|| self.get())
    }

    /// Erases this memo into a read-only [`ReadSignal<T>`] handle.
    #[inline]
    pub fn read_only(self) -> ReadSignal<T> {
        ReadSignal::from(self)
    }
}

impl<T: fmt::Display + 'static> fmt::Display for Memo<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        crate::signal::fmt_display_with(f, |cb| self.try_with(cb))
    }
}

const _: () = {
    assert!(size_of::<Memo<i32>>() == 16);
    assert!(size_of::<Option<Memo<i32>>>() == 16);
};
