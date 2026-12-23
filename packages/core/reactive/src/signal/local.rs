//! Opt-out chunked refcounted reactive handle [`LocalSignal<T>`].

use core::fmt;
use core::hash::{Hash, Hasher};
use core::marker::PhantomData;
use core::mem::MaybeUninit;
use core::panic::Location;
use std::any::{Any, TypeId};
use std::rc::Rc;

use crate::ids::{pack_tagged, DepId, InlineSubSet, LocalId, ReactiveError, RuntimeId, ScopeId};
use crate::local_slab::{Chunk, LocalArenas, ReadGuard, Slab};
use crate::runtime::{
    try_with_owned_runtime, try_with_pinned_owned_runtime, with_pinned_runtime, LocalEntry,
};

use super::views::{ReadSignal, WriteSignal, READ_KIND_LOCAL, WRITE_KIND_LOCAL};

#[cfg_attr(target_arch = "wasm32", inline(never))]
fn register_local_entry(
    scope: ScopeId,
    type_id: TypeId,
    insert: &mut dyn FnMut(&mut LocalArenas) -> u32,
) -> (LocalId, RuntimeId) {
    with_pinned_runtime(|rt| {
        let mut core = rt.core.borrow_mut();
        assert!(
            core.scopes.is_alive(scope),
            "cannot create LocalSignal on disposed scope"
        );
        let slab_slot = insert(&mut core.local_arenas);
        let id = if let Some(idx) = core.free_local.pop_front() {
            let e = &mut core.local_entries[idx as usize];
            let generation = e.generation;
            e.live = true;
            e.version = e.version.wrapping_add(1).max(1);
            e.subs.clear();
            e.owner_scope = scope;
            e.type_id = type_id;
            e.slab_slot = slab_slot;
            LocalId::new(idx, generation)
        } else {
            let idx =
                u32::try_from(core.local_entries.len()).expect("LocalSignal limit exceeded");
            core.local_entries.push(LocalEntry {
                generation: 1,
                live: true,
                version: 1,
                subs: InlineSubSet::new(),
                owner_scope: scope,
                type_id,
                slab_slot,
            });
            LocalId::new(idx, 1)
        };
        core.scopes.records[scope.index as usize].owned_local.push(id);
        (id, rt.id)
    })
}

#[cfg_attr(target_arch = "wasm32", inline(never))]
pub(crate) fn local_is_alive(runtime_id: RuntimeId, index: u32, generation: u32) -> bool {
    try_with_owned_runtime(runtime_id, |rt| {
        let core = rt.core.borrow();
        core.local_entries
            .get(index as usize)
            .is_some_and(|e| e.live && e.generation == generation)
    })
    .unwrap_or(false)
}

#[cfg_attr(target_arch = "wasm32", inline(never))]
fn notify_local_signal(runtime_id: RuntimeId, id: LocalId) {
    let _ = try_with_pinned_owned_runtime(runtime_id, |rt| {
        let notified = {
            let mut core = rt.core.borrow_mut();
            if let Some(e) = core.local_entries.get_mut(id.index as usize)
                && e.live
                && e.generation == id.generation
            {
                e.version = e.version.wrapping_add(1);
                core.push_dirty_from_dep(DepId::Local(id));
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

#[cfg_attr(target_arch = "wasm32", inline(never))]
pub(crate) fn read_local_erased(
    runtime_id: RuntimeId,
    index: u32,
    generation: u32,
    expected_type: TypeId,
    track_caller: Option<&'static Location<'static>>,
    f: &mut dyn FnMut(*const ()),
) -> Result<(), ReactiveError> {
    let (chunk, off) = try_with_owned_runtime(runtime_id, |rt| {
        let chunk = {
            let core = rt.core.borrow();
            let entry = core
                .local_entries
                .get(index as usize)
                .filter(|e| e.live && e.generation == generation)
                .ok_or(ReactiveError::Disposed)?;
            if entry.type_id != expected_type {
                return Err(ReactiveError::TypeMismatch);
            }
            core.local_arenas
                .get_erased_chunk(expected_type, entry.slab_slot)
                .ok_or(ReactiveError::Disposed)?
        };
        if let Some(caller) = track_caller {
            rt.maybe_track_read(DepId::Local(LocalId::new(index, generation)), caller);
        }
        Ok(chunk)
    })??;
    chunk.try_with_erased(off, f)
}

#[cfg_attr(target_arch = "wasm32", inline(never))]
#[allow(clippy::too_many_arguments)]
pub(crate) fn resolve_slab_chunk_raw(
    is_stored: bool,
    runtime_id: RuntimeId,
    index: u32,
    generation: u32,
    type_id: TypeId,
    track_caller: Option<&'static Location<'static>>,
    extract: unsafe fn(&dyn Any, u32, *mut ()) -> bool,
    out: *mut (),
) -> Result<(), ReactiveError> {
    try_with_owned_runtime(runtime_id, |rt| {
        let ok = {
            let core = rt.core.borrow();
            let (entry_type_id, slab_slot) = if is_stored {
                let entry = core
                    .stored_entries
                    .get(index as usize)
                    .filter(|e| e.live && e.generation == generation)
                    .ok_or(ReactiveError::Disposed)?;
                (entry.type_id, entry.slab_slot)
            } else {
                let entry = core
                    .local_entries
                    .get(index as usize)
                    .filter(|e| e.live && e.generation == generation)
                    .ok_or(ReactiveError::Disposed)?;
                (entry.type_id, entry.slab_slot)
            };
            if entry_type_id != type_id {
                return Err(ReactiveError::TypeMismatch);
            }
            let slab_any = core
                .local_arenas
                .get_any(type_id)
                .ok_or(ReactiveError::Disposed)?;
            // SAFETY: Caller passes `extract_typed_chunk::<T>` matching `type_id` and `out`.
            unsafe { extract(slab_any, slab_slot, out) }
        };
        if !ok {
            return Err(ReactiveError::Disposed);
        }
        if let Some(caller) = track_caller {
            rt.maybe_track_read(DepId::Local(LocalId::new(index, generation)), caller);
        }
        Ok(())
    })?
}

#[expect(
    clippy::disallowed_methods,
    reason = "LocalArenas is keyed by TypeId::of::<T>() and downcasts back to Slab<T> after matching type_id"
)]
pub(crate) unsafe fn extract_typed_chunk<T: 'static>(
    slab_any: &dyn Any,
    slab_slot: u32,
    out: *mut (),
) -> bool {
    let Some(slab) = slab_any.downcast_ref::<Slab<T>>() else {
        return false;
    };
    let Some(pair) = slab.get_chunk(slab_slot) else {
        return false;
    };
    // SAFETY: `out` points to an uninitialized `MaybeUninit<(Rc<Chunk<T>>, usize)>`.
    unsafe { out.cast::<(Rc<Chunk<T>>, usize)>().write(pair) };
    true
}

/// Owner-qualified `Copy` reactive signal storing non-flat Rust values in chunked refcounted `Slab<T>`.
#[repr(C)]
pub struct LocalSignal<T: 'static> {
    pub(crate) index: u32,
    pub(crate) generation: u32,
    pub(crate) runtime_id: RuntimeId,
    pub(crate) _marker: PhantomData<fn() -> T>,
}

impl<T: 'static> Clone for LocalSignal<T> {
    #[inline(always)]
    fn clone(&self) -> Self {
        *self
    }
}
impl<T: 'static> Copy for LocalSignal<T> {}
impl<T: 'static> PartialEq for LocalSignal<T> {
    #[inline(always)]
    fn eq(&self, other: &Self) -> bool {
        self.runtime_id == other.runtime_id
            && self.index == other.index
            && self.generation == other.generation
    }
}
impl<T: 'static> Eq for LocalSignal<T> {}
impl<T: 'static> Hash for LocalSignal<T> {
    #[inline(always)]
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.runtime_id.hash(state);
        self.index.hash(state);
        self.generation.hash(state);
    }
}
impl<T: 'static> fmt::Debug for LocalSignal<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "LocalSignal({}@{}#r{})",
            self.index,
            self.generation,
            self.runtime_id.get()
        )
    }
}

impl<T: 'static> LocalSignal<T> {
    #[inline(always)]
    pub(crate) const fn local_id(self) -> LocalId {
        LocalId::new(self.index, self.generation)
    }

    /// Creates a [`LocalSignal`] owned by the current reactive scope.
    pub fn new(initial: T) -> Self {
        let scope = crate::scope::current_scope_id();
        Self::new_in_scope(scope, initial)
    }

    /// Creates a [`LocalSignal`] owned by `scope`.
    pub fn new_in_scope(scope: ScopeId, initial: T) -> Self {
        let mut initial = Some(initial);
        let (id, runtime_id) = register_local_entry(scope, TypeId::of::<T>(), &mut |arenas| {
            arenas.insert(initial.take().expect("insert called once"))
        });
        Self {
            index: id.index,
            generation: id.generation,
            runtime_id,
            _marker: PhantomData,
        }
    }

    /// Returns `true` if this local signal's owning scope is still alive on its owning runtime.
    #[inline(always)]
    pub fn is_alive(self) -> bool {
        local_is_alive(self.runtime_id, self.index, self.generation)
    }

    #[inline(always)]
    fn resolve_chunk_with_track(
        self,
        track_caller: Option<&'static Location<'static>>,
    ) -> Result<(Rc<Chunk<T>>, usize), ReactiveError> {
        let mut out = MaybeUninit::<(Rc<Chunk<T>>, usize)>::uninit();
        resolve_slab_chunk_raw(
            false,
            self.runtime_id,
            self.index,
            self.generation,
            TypeId::of::<T>(),
            track_caller,
            extract_typed_chunk::<T>,
            out.as_mut_ptr().cast::<()>(),
        )?;
        // SAFETY: `resolve_slab_chunk_raw` returned `Ok(())`, so `extract_typed_chunk::<T>` wrote `out`.
        Ok(unsafe { out.assume_init() })
    }

    /// Tracks this signal and returns a shared [`ReadGuard<T>`], or `Err` if disposed/borrowed.
    #[track_caller]
    #[inline]
    pub fn try_read(self) -> Result<ReadGuard<T>, ReactiveError> {
        self.try_read_at(Location::caller())
    }

    #[inline]
    fn try_read_at(self, caller: &'static Location<'static>) -> Result<ReadGuard<T>, ReactiveError> {
        let (chunk, off) = self.resolve_chunk_with_track(Some(caller))?;
        chunk.try_read(off)
    }

    /// Tracks this signal and returns a shared [`ReadGuard<T>`], panicking on failure.
    #[track_caller]
    #[inline]
    pub fn read(self) -> ReadGuard<T> {
        self.try_read_at(Location::caller())
            .expect("LocalSignal::read failed")
    }

    /// Tracks this signal and borrows `&T` inside `f`, panicking on failure.
    #[track_caller]
    #[inline(always)]
    pub fn with<R>(self, f: impl FnOnce(&T) -> R) -> R {
        self.try_with(f).expect("LocalSignal::with failed")
    }

    /// Fallible variant of [`Self::with`].
    #[track_caller]
    #[inline(always)]
    pub fn try_with<R>(self, f: impl FnOnce(&T) -> R) -> Result<R, ReactiveError> {
        let mut f = Some(f);
        let mut out: Option<R> = None;
        read_local_erased(
            self.runtime_id,
            self.index,
            self.generation,
            TypeId::of::<T>(),
            Some(Location::caller()),
            &mut |ptr| {
                if let Some(func) = f.take() {
                    // SAFETY: `read_local_erased` verified `TypeId::of::<T>()`.
                    out = Some(func(unsafe { &*ptr.cast::<T>() }));
                }
            },
        )?;
        out.ok_or(ReactiveError::Disposed)
    }

    /// Borrows `&T` inside `f` without subscribing the active observer, panicking on failure.
    #[inline(always)]
    pub fn with_untracked<R>(self, f: impl FnOnce(&T) -> R) -> R {
        self.try_with_untracked(f)
            .expect("LocalSignal::with_untracked failed")
    }

    /// Fallible untracked variant of [`Self::try_with`].
    #[inline(always)]
    pub fn try_with_untracked<R>(self, f: impl FnOnce(&T) -> R) -> Result<R, ReactiveError> {
        let mut f = Some(f);
        let mut out: Option<R> = None;
        read_local_erased(
            self.runtime_id,
            self.index,
            self.generation,
            TypeId::of::<T>(),
            None,
            &mut |ptr| {
                if let Some(func) = f.take() {
                    // SAFETY: `read_local_erased` verified `TypeId::of::<T>()`.
                    out = Some(func(unsafe { &*ptr.cast::<T>() }));
                }
            },
        )?;
        out.ok_or(ReactiveError::Disposed)
    }

    /// Tracks this signal and returns a clone of `T`, panicking on failure.
    #[track_caller]
    #[inline]
    pub fn get(self) -> T
    where
        T: Clone,
    {
        self.with(Clone::clone)
    }

    /// Returns a clone of `T` without subscribing the active observer.
    #[inline]
    pub fn peek(self) -> T
    where
        T: Clone,
    {
        self.with_untracked(Clone::clone)
    }

    /// Mutates `&mut T` in place and notifies subscribers, panicking on failure.
    #[inline]
    pub fn with_mut<R>(self, f: impl FnOnce(&mut T) -> R) -> R {
        self.try_write(f).expect("LocalSignal::with_mut failed")
    }

    /// Fallibly mutates `&mut T` in place and notifies subscribers.
    pub fn try_write<R>(self, f: impl FnOnce(&mut T) -> R) -> Result<R, ReactiveError> {
        let (chunk, off) = self.resolve_chunk_with_track(None)?;
        let out = {
            let mut guard = chunk.try_write(off)?;
            f(guard.get_mut())
        };
        notify_local_signal(self.runtime_id, self.local_id());
        Ok(out)
    }

    /// Replaces the stored value and notifies subscribers (no-op if disposed).
    #[inline]
    pub fn set(self, next: T) {
        let _ = self.try_set(next);
    }

    /// Fallibly replaces the stored value, drops the old value outside locks, and notifies subscribers.
    pub fn try_set(self, next: T) -> Result<(), ReactiveError> {
        let (chunk, off) = self.resolve_chunk_with_track(None)?;
        let old = {
            let mut guard = chunk.try_write(off)?;
            core::mem::replace(guard.get_mut(), next)
        };
        drop(old);
        notify_local_signal(self.runtime_id, self.local_id());
        Ok(())
    }

    /// Replaces the stored value only if `next != current`, returning `true` if updated.
    pub fn set_if_changed(self, next: T) -> bool
    where
        T: PartialEq,
    {
        if self
            .try_with_untracked(|cur| *cur == next)
            .unwrap_or(false)
        {
            return false;
        }
        self.try_set(next).is_ok()
    }

    /// Erases this signal into a read-only [`ReadSignal<T>`] handle.
    #[inline]
    pub fn read_only(self) -> ReadSignal<T> {
        ReadSignal {
            tagged_index: super::views::TaggedSlotIndex(pack_tagged(READ_KIND_LOCAL, self.index)),
            generation: self.generation,
            runtime_id: self.runtime_id,
            _marker: PhantomData,
        }
    }

    /// Erases this signal into a write-only [`WriteSignal<T>`] handle.
    #[inline]
    pub fn write_only(self) -> WriteSignal<T> {
        WriteSignal {
            tagged_index: super::views::TaggedSlotIndex(pack_tagged(WRITE_KIND_LOCAL, self.index)),
            generation: self.generation,
            runtime_id: self.runtime_id,
            _marker: PhantomData,
        }
    }

    /// Splits this signal into `(ReadSignal<T>, WriteSignal<T>)`.
    #[inline]
    pub fn split(self) -> (ReadSignal<T>, WriteSignal<T>) {
        (self.read_only(), self.write_only())
    }
}

impl<T: fmt::Display + 'static> fmt::Display for LocalSignal<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.try_read() {
            Ok(g) => fmt::Display::fmt(&*g, f),
            Err(_) => Ok(()),
        }
    }
}
