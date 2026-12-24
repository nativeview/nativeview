//! Zero-payload `Trigger` and scope-owned re-entrancy-safe `Callback<In, Out>`.

use core::fmt;
use core::hash::{Hash, Hasher};
use core::marker::PhantomData;
use core::panic::Location;
use std::any::Any;
use std::rc::Rc;

use crate::ids::{CallbackId, DepId, InlineSubSet, ReactiveError, RuntimeId, ScopeId, TriggerId};
use crate::runtime::{RuntimeInner, 
    try_with_owned_runtime, try_with_pinned_owned_runtime, try_with_pinned_runtime,
    try_with_runtime, with_pinned_runtime, with_runtime, CallbackSlot, ScopeGuard, TriggerSlot,
};

/// Owner-qualified `Copy` zero-payload reactive dependency (`InlineSubSet` only, 0 allocs on
/// notify). Always carries `runtime_id` in both debug and release builds to prevent cross-runtime
/// interference.
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Trigger {
    pub(crate) index: u32,
    pub(crate) generation: u32,
    pub(crate) runtime_id: RuntimeId,
}

impl fmt::Debug for Trigger {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Trigger({}@{}#r{})",
            self.index,
            self.generation,
            self.runtime_id.get()
        )
    }
}

impl Trigger {
    #[inline(always)]
    pub(crate) const fn trigger_id(self) -> TriggerId {
        TriggerId::new(self.index, self.generation)
    }

    /// Creates a [`Trigger`] owned by the current reactive scope.
    pub fn new() -> Self {
        with_runtime(|rt| Self::new_in_scope(rt.current_scope.get()))
    }

    /// Creates a [`Trigger`] owned by `scope`.
    pub fn new_in_scope(scope: ScopeId) -> Self {
        with_runtime(|rt| {
            let mut core = rt.core.borrow_mut();
            assert!(
                core.scopes.is_alive(scope),
                "cannot create Trigger on disposed scope"
            );
            let id = Self::alloc_slot(&mut core, scope);
            core.scopes.records[scope.index as usize]
                .owned_triggers
                .push(id);
            Self {
                index: id.index,
                generation: id.generation,
                runtime_id: rt.id,
            }
        })
    }

    /// Allocates a `Trigger` managed explicitly via [`Self::dispose`] (not pushed onto a scope's
    /// `owned_triggers` Vec), used by reactive bridges (`SharedAtomBridge`, `SyncBridge`,
    /// `QueryBridge`) so repeated mount/unmount cycles recycle slots with zero `owned_triggers`
    /// growth.
    pub fn new_detached() -> Self {
        with_runtime(|rt| {
            let mut core = rt.core.borrow_mut();
            let id = Self::alloc_slot(&mut core, ScopeId::ROOT);
            Self {
                index: id.index,
                generation: id.generation,
                runtime_id: rt.id,
            }
        })
    }

    fn alloc_slot(core: &mut crate::runtime::RuntimeCore, owner_scope: ScopeId) -> TriggerId {
        if let Some(idx) = core.free_triggers.pop_front() {
            let t = &mut core.triggers[idx as usize];
            let generation = t.generation;
            t.live = true;
            t.version = t.version.wrapping_add(1).max(1);
            t.subs.clear();
            t.owner_scope = owner_scope;
            TriggerId::new(idx, generation)
        } else {
            let idx = u32::try_from(core.triggers.len()).expect("Trigger limit exceeded");
            core.triggers.push(TriggerSlot {
                generation: 1,
                live: true,
                version: 1,
                subs: InlineSubSet::new(),
                owner_scope,
            });
            TriggerId::new(idx, 1)
        }
    }

    /// Explicitly disposes this trigger slot and recycles its index into `free_triggers`.
    #[inline]
    pub fn dispose(self) {
        let _ = try_with_runtime(|rt| {
            if self.runtime_id != rt.id {
                debug_assert_eq!(
                    self.runtime_id, rt.id,
                    "Trigger::dispose called on a different ReactiveRuntime than the one that created it"
                );
                return;
            }
            rt.core.borrow_mut().dispose_trigger_slot(self.trigger_id());
        });
    }

    /// Fallible variant of [`Self::dispose`] returning `Err(ReactiveError::WrongRuntime)` on a
    /// foreign runtime.
    #[inline]
    pub fn try_dispose(self) -> Result<(), ReactiveError> {
        try_with_owned_runtime(self.runtime_id, |rt| {
            rt.core.borrow_mut().dispose_trigger_slot(self.trigger_id());
        })
    }

    /// Returns `true` if this trigger slot has not been disposed on its owning runtime.
    #[inline]
    pub fn is_alive(self) -> bool {
        try_with_owned_runtime(self.runtime_id, |rt| {
            let core = rt.core.borrow();
            core.triggers
                .get(self.index as usize)
                .is_some_and(|t| t.live && t.generation == self.generation)
        })
        .unwrap_or(false)
    }

    /// Subscribes the currently executing `Effect` or `Memo` to this trigger.
    #[track_caller]
    #[inline]
    pub fn track(self) {
        self.track_at(Location::caller());
    }

    pub(crate) fn track_at(self, caller: &'static Location<'static>) {
        let _ = try_with_runtime(|rt| {
            if self.runtime_id != rt.id {
                debug_assert_eq!(
                    self.runtime_id, rt.id,
                    "Trigger::track called on a different ReactiveRuntime than the one that created it"
                );
                return;
            }
            if rt
                .core
                .borrow()
                .triggers
                .get(self.index as usize)
                .is_some_and(|t| t.live && t.generation == self.generation)
            {
                rt.maybe_track_read(DepId::Trigger(self.trigger_id()), caller);
            }
        });
    }

    /// Fallible variant of [`Self::track`] returning `Err(ReactiveError::WrongRuntime)` on a
    /// foreign runtime.
    #[track_caller]
    #[inline]
    pub fn try_track(self) -> Result<(), ReactiveError> {
        let caller = Location::caller();
        try_with_owned_runtime(self.runtime_id, |rt| {
            if rt
                .core
                .borrow()
                .triggers
                .get(self.index as usize)
                .is_some_and(|t| t.live && t.generation == self.generation)
            {
                rt.maybe_track_read(DepId::Trigger(self.trigger_id()), caller);
                Ok(())
            } else {
                Err(ReactiveError::Disposed)
            }
        })?
    }

    /// Marks all subscribers of this trigger dirty and triggers auto-flush if enabled.
    #[inline]
    pub fn notify(self) {
        let _ = try_with_pinned_runtime(|rt| {
            if self.runtime_id != rt.id {
                debug_assert_eq!(
                    self.runtime_id, rt.id,
                    "Trigger::notify called on a different ReactiveRuntime than the one that created it"
                );
                return;
            }
            let id = self.trigger_id();
            let notified = {
                let mut core = rt.core.borrow_mut();
                if let Some(t) = core.triggers.get_mut(id.index as usize)
                    && t.live
                    && t.generation == id.generation
                {
                    t.version = t.version.wrapping_add(1);
                    core.push_dirty_from_dep(DepId::Trigger(id));
                    true
                } else {
                    false
                }
            };
            if notified {
                rt.maybe_auto_flush();
            }
        });
    }

    /// Fallible variant of [`Self::notify`] returning `Err(ReactiveError::WrongRuntime)` on a
    /// foreign runtime.
    #[inline]
    pub fn try_notify(self) -> Result<(), ReactiveError> {
        try_with_pinned_owned_runtime(self.runtime_id, |rt| {
            let id = self.trigger_id();
            let notified = {
                let mut core = rt.core.borrow_mut();
                if let Some(t) = core.triggers.get_mut(id.index as usize)
                    && t.live
                    && t.generation == id.generation
                {
                    t.version = t.version.wrapping_add(1);
                    core.push_dirty_from_dep(DepId::Trigger(id));
                    true
                } else {
                    false
                }
            };
            if notified {
                rt.maybe_auto_flush();
                Ok(())
            } else {
                Err(ReactiveError::Disposed)
            }
        })?
    }
}

impl Default for Trigger {
    fn default() -> Self {
        Self::new()
    }
}

/// A live callback: its runtime, the scope that owns it, and its function.
type ResolvedCallback<In, Out> = (Rc<RuntimeInner>, ScopeId, Rc<dyn Fn(In) -> Out>);

/// Owner-qualified `Copy` scope-owned callback handle backed by `Rc<dyn Fn(In) -> Out>`.
///
/// On `call(arg)`: verifies `(runtime_id, index, generation)`, clones the `Rc` (0 allocs), reads
/// `owner_scope`, **releases all runtime borrows**, enters RAII `ScopeGuard(owner_scope)`, invokes
/// the closure, and drops the `Rc`. Safe against self-disposal, re-entrancy, and unwinds.
#[repr(C)]
pub struct Callback<In: 'static, Out: 'static = ()> {
    index: u32,
    generation: u32,
    runtime_id: RuntimeId,
    _marker: PhantomData<fn(In) -> Out>,
}

impl<In: 'static, Out: 'static> Clone for Callback<In, Out> {
    #[inline(always)]
    fn clone(&self) -> Self {
        *self
    }
}
impl<In: 'static, Out: 'static> Copy for Callback<In, Out> {}
impl<In: 'static, Out: 'static> PartialEq for Callback<In, Out> {
    #[inline(always)]
    fn eq(&self, other: &Self) -> bool {
        self.runtime_id == other.runtime_id
            && self.index == other.index
            && self.generation == other.generation
    }
}
impl<In: 'static, Out: 'static> Eq for Callback<In, Out> {}
impl<In: 'static, Out: 'static> Hash for Callback<In, Out> {
    #[inline(always)]
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.runtime_id.hash(state);
        self.index.hash(state);
        self.generation.hash(state);
    }
}
impl<In: 'static, Out: 'static> fmt::Debug for Callback<In, Out> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Callback({}@{}#r{})",
            self.index,
            self.generation,
            self.runtime_id.get()
        )
    }
}

impl<In: 'static, Out: 'static, F: Fn(In) -> Out + 'static> From<F> for Callback<In, Out> {
    #[inline]
    fn from(f: F) -> Self {
        Self::new(f)
    }
}

#[cfg_attr(target_arch = "wasm32", inline(never))]
fn register_callback_slot(scope: ScopeId, erased: Rc<dyn Any>) -> (CallbackId, RuntimeId) {
    with_pinned_runtime(|rt| {
        let mut core = rt.core.borrow_mut();
        assert!(
            core.scopes.is_alive(scope),
            "cannot create Callback on disposed scope"
        );
        let id = if let Some(idx) = core.free_callbacks.pop_front() {
            let s = &mut core.callbacks[idx as usize];
            let generation = s.generation;
            s.live = true;
            s.owner_scope = scope;
            s.func = Some(erased);
            CallbackId::new(idx, generation)
        } else {
            let idx = u32::try_from(core.callbacks.len()).expect("Callback limit exceeded");
            core.callbacks.push(CallbackSlot {
                generation: 1,
                live: true,
                owner_scope: scope,
                func: Some(erased),
            });
            CallbackId::new(idx, 1)
        };
        core.scopes.records[scope.index as usize]
            .owned_callbacks
            .push(id);
        (id, rt.id)
    })
}

#[cfg_attr(target_arch = "wasm32", inline(never))]
fn callback_is_alive(runtime_id: RuntimeId, index: u32, generation: u32) -> bool {
    try_with_owned_runtime(runtime_id, |rt| {
        let core = rt.core.borrow();
        core.callbacks.get(index as usize).is_some_and(|s| {
            s.live && s.generation == generation && core.scopes.is_alive(s.owner_scope)
        })
    })
    .unwrap_or(false)
}

impl<In: 'static, Out: 'static> Callback<In, Out> {
    /// Creates a scope-owned [`Callback`] anchored to the current reactive scope.
    pub fn new(f: impl Fn(In) -> Out + 'static) -> Self {
        let scope = crate::scope::current_scope_id();
        Self::new_in_scope(scope, f)
    }

    /// Creates a scope-owned [`Callback`] anchored to `scope`.
    pub fn new_in_scope(scope: ScopeId, f: impl Fn(In) -> Out + 'static) -> Self {
        let typed: Rc<dyn Fn(In) -> Out> = Rc::new(f);
        let erased: Rc<dyn Any> = Rc::new(typed);
        let (id, runtime_id) = register_callback_slot(scope, erased);
        Self {
            index: id.index,
            generation: id.generation,
            runtime_id,
            _marker: PhantomData,
        }
    }

    /// Returns `true` if this callback and its owning scope are still alive on its owning runtime.
    #[inline(always)]
    pub fn is_alive(self) -> bool {
        callback_is_alive(self.runtime_id, self.index, self.generation)
    }

    /// The runtime, owning scope, and function, unless disposed or foreign.
    fn resolve(self) -> Option<ResolvedCallback<In, Out>> {
        try_with_pinned_owned_runtime(self.runtime_id, |rt| {
            let core = rt.core.borrow();
            let slot = core
                .callbacks
                .get(self.index as usize)
                .filter(|s| s.live && s.generation == self.generation)?;
            if !core.scopes.is_alive(slot.owner_scope) {
                return None;
            }
            let any = slot.func.as_ref()?;
            #[expect(
                clippy::disallowed_methods,
                reason = "CallbackSlot stores type-erased Rc<dyn Any> so dispose_scope drops closures without knowing (In, Out)"
            )]
            let typed = any.downcast_ref::<Rc<dyn Fn(In) -> Out>>()?;
            Some((Rc::clone(rt), slot.owner_scope, Rc::clone(typed)))
        })
        .ok()?
    }

    /// Invokes this callback inside its owning scope, returning `None` if disposed or foreign.
    pub fn try_call(self, arg: In) -> Option<Out> {
        let (rt, owner_scope, func) = self.resolve()?;
        let _guard = ScopeGuard::enter_on(rt, owner_scope);
        Some(func(arg))
    }

    /// Invokes this callback inside its owning scope, panicking if disposed.
    #[inline]
    pub fn call(self, arg: In) -> Out {
        self.try_call(arg)
            .expect("Callback::call on disposed callback")
    }

    /// Invokes this callback in the current scope instead of its own, returning `None` if
    /// disposed or foreign.
    ///
    /// For callbacks that build a view: the signals, effects, and cleanups the view creates then
    /// belong to the place it is mounted in and go away with it. Under [`Self::try_call`] they
    /// would pile up in the scope that created the callback. Context is also read from the
    /// place it is mounted in.
    pub fn try_render(self, arg: In) -> Option<Out> {
        let (_, _, func) = self.resolve()?;
        Some(func(arg))
    }

    /// [`Self::try_render`], panicking if disposed.
    #[inline]
    pub fn render(self, arg: In) -> Out {
        self.try_render(arg)
            .expect("Callback::render on disposed callback")
    }
}

#[cfg(all(test, debug_assertions))]
mod tests {
    use super::Trigger;
    use crate::ReactiveRuntime;

    #[test]
    #[should_panic(expected = "Trigger::dispose called on a different ReactiveRuntime")]
    fn trigger_dispose_cross_runtime_panics_in_debug() {
        let rt1 = ReactiveRuntime::new();
        let rt2 = ReactiveRuntime::new();
        let trig = rt1.run(Trigger::new_detached);
        rt2.run(|| trig.dispose());
    }

    #[test]
    #[should_panic(expected = "Trigger::track called on a different ReactiveRuntime")]
    fn trigger_track_cross_runtime_panics_in_debug() {
        let rt1 = ReactiveRuntime::new();
        let rt2 = ReactiveRuntime::new();
        let trig = rt1.run(Trigger::new_detached);
        rt2.run(|| trig.track());
    }

    #[test]
    #[should_panic(expected = "Trigger::notify called on a different ReactiveRuntime")]
    fn trigger_notify_cross_runtime_panics_in_debug() {
        let rt1 = ReactiveRuntime::new();
        let rt2 = ReactiveRuntime::new();
        let trig = rt1.run(Trigger::new_detached);
        rt2.run(|| trig.notify());
    }
}
