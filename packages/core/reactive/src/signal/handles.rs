//! Zero-payload `Trigger` and scope-owned re-entrancy-safe `Callback<In, Out>`.

use core::fmt;
use core::marker::PhantomData;
use core::panic::Location;
use std::any::Any;
use std::rc::Rc;

use crate::ids::{CallbackId, DepId, InlineSubSet, ScopeId, TriggerId};
use crate::runtime::{try_with_runtime, with_runtime, CallbackSlot, ScopeGuard, TriggerSlot};

/// 8-byte `Copy` zero-payload reactive dependency (`InlineSubSet` only, 0 allocs on notify).
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Trigger {
    pub(crate) index: u32,
    pub(crate) generation: u32,
}

impl fmt::Debug for Trigger {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Trigger({}@{})", self.index, self.generation)
    }
}

impl Trigger {
    #[inline(always)]
    pub(crate) const fn trigger_id(self) -> TriggerId {
        TriggerId::new(self.index, self.generation)
    }

    pub fn new() -> Self {
        with_runtime(|rt| Self::new_in_scope(rt.current_scope.get()))
    }

    pub fn new_in_scope(scope: ScopeId) -> Self {
        with_runtime(|rt| {
            let mut core = rt.core.borrow_mut();
            assert!(
                core.scopes.is_alive(scope),
                "cannot create Trigger on disposed scope"
            );
            let id = Self::alloc_slot(&mut core, scope);
            core.scopes.nodes[scope.index as usize]
                .owned_triggers
                .push(id);
            Self {
                index: id.index,
                generation: id.generation,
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
            rt.core.borrow_mut().dispose_trigger_slot(self.trigger_id());
        });
    }

    #[inline]
    pub fn is_alive(self) -> bool {
        try_with_runtime(|rt| {
            let core = rt.core.borrow();
            core.triggers
                .get(self.index as usize)
                .is_some_and(|t| t.live && t.generation == self.generation)
        })
        .unwrap_or(false)
    }

    #[track_caller]
    #[inline]
    pub fn track(self) {
        let caller = Location::caller();
        let _ = try_with_runtime(|rt| {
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

    #[inline]
    pub fn notify(self) {
        let _ = try_with_runtime(|rt| {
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
}

impl Default for Trigger {
    fn default() -> Self {
        Self::new()
    }
}

/// 8-byte `Copy` scope-owned callback handle backed by `Rc<dyn Fn(In) -> Out>`.
///
/// On `call(arg)`: verifies `(index, generation)`, clones the `Rc` (0 allocs), reads `owner_scope`,
/// **releases all runtime borrows**, enters RAII `ScopeGuard(owner_scope)`, invokes the closure,
/// and drops the `Rc`. Safe against self-disposal, re-entrancy, and unwinds.
#[repr(C)]
pub struct Callback<In: 'static, Out: 'static = ()> {
    index: u32,
    generation: u32,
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
        self.index == other.index && self.generation == other.generation
    }
}
impl<In: 'static, Out: 'static> Eq for Callback<In, Out> {}
impl<In: 'static, Out: 'static> fmt::Debug for Callback<In, Out> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Callback({}@{})", self.index, self.generation)
    }
}

impl<In: 'static, Out: 'static> Callback<In, Out> {
    pub fn new(f: impl Fn(In) -> Out + 'static) -> Self {
        with_runtime(|rt| Self::new_in_scope(rt.current_scope.get(), f))
    }

    pub fn new_in_scope(scope: ScopeId, f: impl Fn(In) -> Out + 'static) -> Self {
        with_runtime(|rt| {
            let mut core = rt.core.borrow_mut();
            assert!(
                core.scopes.is_alive(scope),
                "cannot create Callback on disposed scope"
            );
            let typed: Rc<dyn Fn(In) -> Out> = Rc::new(f);
            let erased: Rc<dyn Any> = Rc::new(typed);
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
            core.scopes.nodes[scope.index as usize]
                .owned_callbacks
                .push(id);
            Self {
                index: id.index,
                generation: id.generation,
                _marker: PhantomData,
            }
        })
    }

    #[inline]
    pub fn is_alive(self) -> bool {
        try_with_runtime(|rt| {
            let core = rt.core.borrow();
            core.callbacks.get(self.index as usize).is_some_and(|s| {
                s.live
                    && s.generation == self.generation
                    && core.scopes.is_alive(s.owner_scope)
            })
        })
        .unwrap_or(false)
    }

    pub fn try_call(self, arg: In) -> Option<Out> {
        let (rt_rc, owner_scope, func) = try_with_runtime(|rt| {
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
        .ok()??;
        let _guard = ScopeGuard::enter_on(rt_rc, owner_scope);
        Some(func(arg))
    }

    #[inline]
    pub fn call(self, arg: In) -> Out {
        self.try_call(arg)
            .expect("Callback::call on disposed callback")
    }
}
