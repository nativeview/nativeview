//! Non-reactive scope-owned chunked refcounted cell [`StoredValue<T>`].

use core::fmt;
use core::hash::{Hash, Hasher};
use core::marker::PhantomData;
use std::any::TypeId;

use crate::ids::{ReactiveError, RuntimeId, ScopeId, StoredId};
use crate::local_slab::{RawSlotInit, ReadGuard, ReadGuardRaw, WriteGuardRaw};
use crate::runtime::{try_with_owned_runtime, with_pinned_runtime, StoredEntry};

#[cfg_attr(target_arch = "wasm32", inline(never))]
fn register_stored_entry(
    scope: ScopeId,
    type_id: TypeId,
    init: RawSlotInit,
) -> (StoredId, RuntimeId) {
    with_pinned_runtime(|rt| {
        let mut core = rt.core.borrow_mut();
        assert!(
            core.scopes.is_alive(scope),
            "cannot create StoredValue on disposed scope"
        );
        let slab_slot = core.local_arenas.insert_raw(init);
        let id = if let Some(idx) = core.free_stored.pop_front() {
            let e = &mut core.stored_entries[idx as usize];
            let generation = e.generation;
            e.live = true;
            e.owner_scope = scope;
            e.type_id = type_id;
            e.slab_slot = slab_slot;
            StoredId::new(idx, generation)
        } else {
            let idx =
                u32::try_from(core.stored_entries.len()).expect("StoredValue limit exceeded");
            core.stored_entries.push(StoredEntry {
                generation: 1,
                live: true,
                owner_scope: scope,
                type_id,
                slab_slot,
            });
            StoredId::new(idx, 1)
        };
        core.scopes.records[scope.index as usize]
            .owned_stored
            .push(id);
        (id, rt.id)
    })
}

#[cfg_attr(target_arch = "wasm32", inline(never))]
pub(crate) fn stored_is_alive(runtime_id: RuntimeId, index: u32, generation: u32) -> bool {
    try_with_owned_runtime(runtime_id, |rt| {
        let core = rt.core.borrow();
        core.stored_entries
            .get(index as usize)
            .is_some_and(|e| e.live && e.generation == generation)
    })
    .unwrap_or(false)
}

#[cfg_attr(target_arch = "wasm32", inline(never))]
fn try_read_stored_raw(
    runtime_id: RuntimeId,
    index: u32,
    generation: u32,
    expected_type: TypeId,
) -> Result<ReadGuardRaw, ReactiveError> {
    let (chunk, off) = try_with_owned_runtime(runtime_id, |rt| {
        let core = rt.core.borrow();
        let entry = core
            .stored_entries
            .get(index as usize)
            .filter(|e| e.live && e.generation == generation)
            .ok_or(ReactiveError::Disposed)?;
        if entry.type_id != expected_type {
            return Err(ReactiveError::TypeMismatch);
        }
        core.local_arenas
            .get_chunk(entry.slab_slot)
            .ok_or(ReactiveError::Disposed)
    })??;
    chunk.try_read(off)
}

#[cfg_attr(target_arch = "wasm32", inline(never))]
fn try_write_stored_raw(
    runtime_id: RuntimeId,
    index: u32,
    generation: u32,
    expected_type: TypeId,
) -> Result<WriteGuardRaw, ReactiveError> {
    let (chunk, off) = try_with_owned_runtime(runtime_id, |rt| {
        let core = rt.core.borrow();
        let entry = core
            .stored_entries
            .get(index as usize)
            .filter(|e| e.live && e.generation == generation)
            .ok_or(ReactiveError::Disposed)?;
        if entry.type_id != expected_type {
            return Err(ReactiveError::TypeMismatch);
        }
        core.local_arenas
            .get_chunk(entry.slab_slot)
            .ok_or(ReactiveError::Disposed)
    })??;
    chunk.try_write(off)
}

#[cfg_attr(target_arch = "wasm32", inline(never))]
pub(crate) fn read_stored_erased(
    runtime_id: RuntimeId,
    index: u32,
    generation: u32,
    expected_type: TypeId,
    f: &mut dyn FnMut(*const ()),
) -> Result<(), ReactiveError> {
    let guard = try_read_stored_raw(runtime_id, index, generation, expected_type)?;
    f(guard.data_ptr().cast::<()>());
    Ok(())
}

/// Owner-qualified `Copy` non-reactive cell backed by chunked refcounted [`crate::local_slab`]
/// storage.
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
        let (id, runtime_id) =
            register_stored_entry(scope, TypeId::of::<T>(), RawSlotInit::new(initial));
        Self {
            index: id.index,
            generation: id.generation,
            runtime_id,
            _marker: PhantomData,
        }
    }

    /// Returns `true` if this stored value's owning scope is still alive on its owning runtime.
    #[inline(always)]
    pub fn is_alive(self) -> bool {
        stored_is_alive(self.runtime_id, self.index, self.generation)
    }

    /// Returns a shared [`ReadGuard<T>`] without dependency tracking, or `Err` if disposed/borrowed.
    #[inline]
    pub fn try_read(self) -> Result<ReadGuard<T>, ReactiveError> {
        let raw = try_read_stored_raw(self.runtime_id, self.index, self.generation, TypeId::of::<T>())?;
        Ok(ReadGuard::from_raw(raw))
    }

    /// Returns a shared [`ReadGuard<T>`], panicking on failure.
    #[inline]
    pub fn read(self) -> ReadGuard<T> {
        self.try_read().expect("StoredValue::read failed")
    }

    /// Borrows `&T` inside `f`, panicking on failure.
    #[inline]
    pub fn with<R>(self, f: impl FnOnce(&T) -> R) -> R {
        let guard = self.try_read().expect("StoredValue::with failed");
        f(&guard)
    }

    /// Fallible variant of [`Self::with`].
    #[inline]
    pub fn try_with<R>(self, f: impl FnOnce(&T) -> R) -> Result<R, ReactiveError> {
        let guard = self.try_read()?;
        Ok(f(&guard))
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
        let mut guard =
            try_write_stored_raw(self.runtime_id, self.index, self.generation, TypeId::of::<T>())?;
        // SAFETY: `try_write_stored_raw` verified `TypeId::of::<T>()` and holds exclusive borrow.
        Ok(f(unsafe { &mut *guard.data_ptr_mut().cast::<T>() }))
    }

    /// Replaces the stored value (no-op if disposed).
    #[inline]
    pub fn set(self, next: T) {
        let _ = self.try_set(next);
    }

    /// Fallibly replaces the stored value, dropping the previous value outside slab locks.
    #[inline]
    pub fn try_set(self, next: T) -> Result<(), ReactiveError> {
        let old = {
            let mut guard = try_write_stored_raw(
                self.runtime_id,
                self.index,
                self.generation,
                TypeId::of::<T>(),
            )?;
            // SAFETY: `try_write_stored_raw` verified `TypeId::of::<T>()` and holds exclusive borrow.
            core::mem::replace(unsafe { &mut *guard.data_ptr_mut().cast::<T>() }, next)
        };
        drop(old);
        Ok(())
    }
}
