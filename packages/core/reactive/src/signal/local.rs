//! Opt-out chunked refcounted handles: `LocalSignal<T>` and non-reactive `StoredValue<T>`.

use core::fmt;
use core::hash::{Hash, Hasher};
use core::marker::PhantomData;
use core::panic::Location;
use std::any::TypeId;
use std::rc::Rc;

use crate::ids::{
    pack_tagged, DepId, InlineSubSet, LocalId, ReactiveError, RuntimeId, ScopeId, StoredId,
};
use crate::local_slab::{Chunk, ReadGuard};
use crate::runtime::{
    try_with_owned_runtime, try_with_pinned_owned_runtime, with_pinned_runtime, LocalEntry,
    StoredEntry,
};

use super::views::{ReadSignal, WriteSignal, READ_KIND_LOCAL, WRITE_KIND_LOCAL};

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
        with_pinned_runtime(|rt| {
            let mut core = rt.core.borrow_mut();
            assert!(
                core.scopes.is_alive(scope),
                "cannot create LocalSignal on disposed scope"
            );
            let slab_slot = core.local_arenas.insert(initial);
            let id = if let Some(idx) = core.free_local.pop_front() {
                let e = &mut core.local_entries[idx as usize];
                let generation = e.generation;
                e.live = true;
                e.version = e.version.wrapping_add(1).max(1);
                e.subs.clear();
                e.owner_scope = scope;
                e.type_id = TypeId::of::<T>();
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
                    type_id: TypeId::of::<T>(),
                    slab_slot,
                });
                LocalId::new(idx, 1)
            };
            core.scopes.records[scope.index as usize].owned_local.push(id);
            Self {
                index: id.index,
                generation: id.generation,
                runtime_id: rt.id,
                _marker: PhantomData,
            }
        })
    }

    /// Returns `true` if this local signal's owning scope is still alive on its owning runtime.
    #[inline]
    pub fn is_alive(self) -> bool {
        try_with_owned_runtime(self.runtime_id, |rt| {
            let core = rt.core.borrow();
            core.local_entries
                .get(self.index as usize)
                .is_some_and(|e| e.live && e.generation == self.generation)
        })
        .unwrap_or(false)
    }

    fn resolve_chunk(self) -> Result<(Rc<Chunk<T>>, usize), ReactiveError> {
        try_with_owned_runtime(self.runtime_id, |rt| {
            let core = rt.core.borrow();
            let entry = core
                .local_entries
                .get(self.index as usize)
                .filter(|e| e.live && e.generation == self.generation)
                .ok_or(ReactiveError::Disposed)?;
            if entry.type_id != TypeId::of::<T>() {
                return Err(ReactiveError::TypeMismatch);
            }
            core.local_arenas
                .get_chunk::<T>(entry.slab_slot)
                .ok_or(ReactiveError::Disposed)
        })?
    }

    /// Tracks this signal and returns a shared [`ReadGuard<T>`], or `Err` if disposed/borrowed.
    #[track_caller]
    pub fn try_read(self) -> Result<ReadGuard<T>, ReactiveError> {
        self.try_read_at(Location::caller())
    }

    #[inline]
    fn try_read_at(self, caller: &'static Location<'static>) -> Result<ReadGuard<T>, ReactiveError> {
        let (chunk, off) = self.resolve_chunk()?;
        try_with_owned_runtime(self.runtime_id, |rt| {
            rt.maybe_track_read(DepId::Local(self.local_id()), caller)
        })?;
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
    #[inline]
    pub fn with<R>(self, f: impl FnOnce(&T) -> R) -> R {
        let guard = self
            .try_read_at(Location::caller())
            .expect("LocalSignal::with failed");
        f(&guard)
    }

    /// Fallible variant of [`Self::with`].
    #[track_caller]
    #[inline]
    pub fn try_with<R>(self, f: impl FnOnce(&T) -> R) -> Result<R, ReactiveError> {
        let guard = self.try_read_at(Location::caller())?;
        Ok(f(&guard))
    }

    /// Borrows `&T` inside `f` without subscribing the active observer, panicking on failure.
    #[inline]
    pub fn with_untracked<R>(self, f: impl FnOnce(&T) -> R) -> R {
        self.try_with_untracked(f)
            .expect("LocalSignal::with_untracked failed")
    }

    /// Fallible untracked variant of [`Self::try_with`].
    #[inline]
    pub fn try_with_untracked<R>(self, f: impl FnOnce(&T) -> R) -> Result<R, ReactiveError> {
        let (chunk, off) = self.resolve_chunk()?;
        let guard = chunk.try_read(off)?;
        Ok(f(&guard))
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
        let (chunk, off) = self.resolve_chunk()?;
        let out = {
            let mut guard = chunk.try_write(off)?;
            f(guard.get_mut())
        };
        let _ = try_with_pinned_owned_runtime(self.runtime_id, |rt| {
            let id = self.local_id();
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
        Ok(out)
    }

    /// Replaces the stored value and notifies subscribers (no-op if disposed).
    #[inline]
    pub fn set(self, next: T) {
        let _ = self.try_set(next);
    }

    /// Fallibly replaces the stored value, drops the old value outside locks, and notifies subscribers.
    pub fn try_set(self, next: T) -> Result<(), ReactiveError> {
        let (chunk, off) = self.resolve_chunk()?;
        let old = {
            let mut guard = chunk.try_write(off)?;
            core::mem::replace(guard.get_mut(), next)
        };
        drop(old);
        let _ = try_with_pinned_owned_runtime(self.runtime_id, |rt| {
            let id = self.local_id();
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

/// Owner-qualified `Copy` non-reactive cell backed by chunked refcounted `Slab<T>`.
#[repr(C)]
pub struct StoredValue<T: 'static> {
    pub(crate) index: u32,
    pub(crate) generation: u32,
    pub(crate) runtime_id: RuntimeId,
    pub(crate) _marker: PhantomData<fn() -> T>,
}

impl<T: 'static> Clone for StoredValue<T> {
    #[inline(always)]
    fn clone(&self) -> Self {
        *self
    }
}
impl<T: 'static> Copy for StoredValue<T> {}
impl<T: 'static> PartialEq for StoredValue<T> {
    #[inline(always)]
    fn eq(&self, other: &Self) -> bool {
        self.runtime_id == other.runtime_id
            && self.index == other.index
            && self.generation == other.generation
    }
}
impl<T: 'static> Eq for StoredValue<T> {}
impl<T: 'static> Hash for StoredValue<T> {
    #[inline(always)]
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.runtime_id.hash(state);
        self.index.hash(state);
        self.generation.hash(state);
    }
}
impl<T: 'static> fmt::Debug for StoredValue<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "StoredValue({}@{}#r{})",
            self.index,
            self.generation,
            self.runtime_id.get()
        )
    }
}

impl<T: 'static> StoredValue<T> {
    /// Stores `initial` in a non-reactive cell owned by the current scope.
    pub fn new(initial: T) -> Self {
        let scope = crate::scope::current_scope_id();
        Self::new_in_scope(scope, initial)
    }

    /// Stores `initial` in a non-reactive cell owned by `scope`.
    pub fn new_in_scope(scope: ScopeId, initial: T) -> Self {
        with_pinned_runtime(|rt| {
            let mut core = rt.core.borrow_mut();
            assert!(
                core.scopes.is_alive(scope),
                "cannot create StoredValue on disposed scope"
            );
            let slab_slot = core.local_arenas.insert(initial);
            let id = if let Some(idx) = core.free_stored.pop_front() {
                let e = &mut core.stored_entries[idx as usize];
                let generation = e.generation;
                e.live = true;
                e.owner_scope = scope;
                e.type_id = TypeId::of::<T>();
                e.slab_slot = slab_slot;
                StoredId::new(idx, generation)
            } else {
                let idx =
                    u32::try_from(core.stored_entries.len()).expect("StoredValue limit exceeded");
                core.stored_entries.push(StoredEntry {
                    generation: 1,
                    live: true,
                    owner_scope: scope,
                    type_id: TypeId::of::<T>(),
                    slab_slot,
                });
                StoredId::new(idx, 1)
            };
            core.scopes.records[scope.index as usize].owned_stored.push(id);
            Self {
                index: id.index,
                generation: id.generation,
                runtime_id: rt.id,
                _marker: PhantomData,
            }
        })
    }

    /// Returns `true` if this stored value's owning scope is still alive on its owning runtime.
    #[inline]
    pub fn is_alive(self) -> bool {
        try_with_owned_runtime(self.runtime_id, |rt| {
            let core = rt.core.borrow();
            core.stored_entries
                .get(self.index as usize)
                .is_some_and(|e| e.live && e.generation == self.generation)
        })
        .unwrap_or(false)
    }

    fn resolve_chunk(self) -> Result<(Rc<Chunk<T>>, usize), ReactiveError> {
        try_with_owned_runtime(self.runtime_id, |rt| {
            let core = rt.core.borrow();
            let entry = core
                .stored_entries
                .get(self.index as usize)
                .filter(|e| e.live && e.generation == self.generation)
                .ok_or(ReactiveError::Disposed)?;
            if entry.type_id != TypeId::of::<T>() {
                return Err(ReactiveError::TypeMismatch);
            }
            core.local_arenas
                .get_chunk::<T>(entry.slab_slot)
                .ok_or(ReactiveError::Disposed)
        })?
    }

    /// Returns a shared [`ReadGuard<T>`] without dependency tracking, or `Err` if disposed/borrowed.
    #[inline]
    pub fn try_read(self) -> Result<ReadGuard<T>, ReactiveError> {
        let (chunk, off) = self.resolve_chunk()?;
        chunk.try_read(off)
    }

    /// Returns a shared [`ReadGuard<T>`], panicking on failure.
    #[inline]
    pub fn read(self) -> ReadGuard<T> {
        self.try_read().expect("StoredValue::read failed")
    }

    /// Borrows `&T` inside `f`, panicking on failure.
    #[inline]
    pub fn with<R>(self, f: impl FnOnce(&T) -> R) -> R {
        let g = self.read();
        f(&g)
    }

    /// Fallible variant of [`Self::with`].
    #[inline]
    pub fn try_with<R>(self, f: impl FnOnce(&T) -> R) -> Result<R, ReactiveError> {
        let g = self.try_read()?;
        Ok(f(&g))
    }

    /// Returns a clone of `T`, panicking on failure.
    #[inline]
    pub fn get(self) -> T
    where
        T: Clone,
    {
        self.with(Clone::clone)
    }

    /// Mutates `&mut T` in place without reactive notifications, panicking on failure.
    #[inline]
    pub fn with_mut<R>(self, f: impl FnOnce(&mut T) -> R) -> R {
        self.try_write(f).expect("StoredValue::with_mut failed")
    }

    /// Fallible variant of [`Self::with_mut`].
    #[inline]
    pub fn try_write<R>(self, f: impl FnOnce(&mut T) -> R) -> Result<R, ReactiveError> {
        let (chunk, off) = self.resolve_chunk()?;
        let mut g = chunk.try_write(off)?;
        Ok(f(g.get_mut()))
    }

    /// Replaces the stored value (no-op if disposed).
    #[inline]
    pub fn set(self, next: T) {
        let _ = self.try_set(next);
    }

    /// Fallibly replaces the stored value, dropping the previous value outside slab locks.
    #[inline]
    pub fn try_set(self, next: T) -> Result<(), ReactiveError> {
        let (chunk, off) = self.resolve_chunk()?;
        let old = {
            let mut g = chunk.try_write(off)?;
            core::mem::replace(g.get_mut(), next)
        };
        drop(old);
        Ok(())
    }
}
