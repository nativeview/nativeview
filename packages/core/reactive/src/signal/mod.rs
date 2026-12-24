//! 8-byte `Copy` reactive handles: `Signal<T: FlatState>`, `ReadSignal<T>`, `WriteSignal<T>`,
//! `LocalSignal<T>`, `StoredValue<T>`, `Trigger`, `CopyProp<T>`, and `Callback<In, Out>`.

/// `Clone` + `Copy` + identity `PartialEq` / `Eq` / `Hash` (runtime, tagged slot, generation) for a
/// generic slot handle, without requiring `T: Clone + Eq + Hash` like `#[derive]` would.
macro_rules! slot_handle_identity {
    ($handle:ident) => {
        impl<T: 'static> Clone for $handle<T> {
            #[inline(always)]
            fn clone(&self) -> Self {
                *self
            }
        }
        impl<T: 'static> Copy for $handle<T> {}
        impl<T: 'static> PartialEq for $handle<T> {
            #[inline(always)]
            fn eq(&self, other: &Self) -> bool {
                self.runtime_id == other.runtime_id
                    && self.tagged_index == other.tagged_index
                    && self.generation == other.generation
            }
        }
        impl<T: 'static> Eq for $handle<T> {}
        impl<T: 'static> core::hash::Hash for $handle<T> {
            #[inline(always)]
            fn hash<H: core::hash::Hasher>(&self, state: &mut H) {
                core::hash::Hash::hash(&self.runtime_id, state);
                core::hash::Hash::hash(&self.tagged_index.0, state);
                core::hash::Hash::hash(&self.generation, state);
            }
        }
    };
}

mod collections;
mod copy_prop;
mod handles;
mod local;
mod stored;
mod views;

use core::fmt;
use core::hash::{Hash, Hasher};
use core::marker::PhantomData;
use core::panic::Location;
use std::any::TypeId;
use std::cell::RefCell;

use crate::ids::{pack_tagged, DepId, ReactiveError, RuntimeId, ScopeId, SlotId};
use crate::runtime::{
    try_with_owned_runtime, try_with_pinned_owned_runtime, with_pinned_runtime,
};
use crate::state_slab::{
    callsite_slot_key, slot_key, FlatState, FlatStateOwned, StateSlab, SLOT_PERSIST, SLOT_VOLATILE,
};

pub use copy_prop::CopyProp;
pub use handles::{Callback, Trigger};
pub use local::LocalSignal;
pub use stored::StoredValue;
pub use views::{ErasedReadHandle, ReadSignal, WriteSignal};
pub(crate) use views::{fmt_display_with, READ_KIND_FLAT, WRITE_KIND_FLAT};

#[cfg_attr(target_arch = "wasm32", inline(never))]
pub(crate) fn flat_is_alive(runtime_id: RuntimeId, id: SlotId) -> bool {
    try_with_owned_runtime(runtime_id, |rt| {
        rt.state_slab.try_borrow().is_ok_and(|s| s.is_alive(id))
    })
    .unwrap_or(false)
}

#[cfg_attr(target_arch = "wasm32", inline(never))]
pub(crate) fn read_flat_erased(
    runtime_id: RuntimeId,
    id: SlotId,
    expected_type: TypeId,
    caller: &'static Location<'static>,
    f: &mut dyn FnMut(*const ()),
) -> Result<(), ReactiveError> {
    try_with_pinned_owned_runtime(runtime_id, |rt| {
        let reader = {
            let slab = rt
                .state_slab
                .try_borrow()
                .map_err(|_| ReactiveError::BorrowConflict)?;
            slab.get_with_erased(id, expected_type)?
        };
        rt.maybe_track_read(DepId::Flat(id), caller);
        reader(&rt.state_slab, id, f)
    })?
}

/// Owner-qualified `Copy` reactive signal storing `T: FlatState` directly inside [`crate::StateSlab`].
#[repr(C)]
pub struct Signal<T: FlatState> {
    pub(crate) index: u32,
    pub(crate) generation: u32,
    pub(crate) runtime_id: RuntimeId,
    _marker: PhantomData<fn() -> T>,
}

impl<T: FlatState> Clone for Signal<T> {
    #[inline(always)]
    fn clone(&self) -> Self {
        *self
    }
}
impl<T: FlatState> Copy for Signal<T> {}
impl<T: FlatState> PartialEq for Signal<T> {
    #[inline(always)]
    fn eq(&self, other: &Self) -> bool {
        self.runtime_id == other.runtime_id
            && self.index == other.index
            && self.generation == other.generation
    }
}
impl<T: FlatState> Eq for Signal<T> {}
impl<T: FlatState> Hash for Signal<T> {
    #[inline(always)]
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.runtime_id.hash(state);
        self.index.hash(state);
        self.generation.hash(state);
    }
}
impl<T: FlatState> fmt::Debug for Signal<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Signal({}@{}#r{})",
            self.index,
            self.generation,
            self.runtime_id.get()
        )
    }
}

impl<T: FlatState> Signal<T> {
    #[inline(always)]
    pub(crate) const fn slot_id(self) -> SlotId {
        SlotId::new(self.index, self.generation)
    }

    /// Creates a flat signal owned by the current scope with a deterministic call-site key.
    #[track_caller]
    pub fn new(initial: T) -> Self
    where
        T: FlatStateOwned,
    {
        Self::new_owned_impl(None, None, 0, Location::caller(), initial)
    }

    /// Creates a flat signal for any `T: FlatState` (including `FlatRes<R>`).
    #[track_caller]
    pub fn new_flat(initial: T) -> Self {
        Self::new_flat_impl(None, None, 0, Location::caller(), initial)
    }

    /// Creates a flat signal with an explicit deterministic 64-bit key (`slot_key("name")`).
    #[track_caller]
    pub fn new_keyed(key: u64, initial: T) -> Self
    where
        T: FlatStateOwned,
    {
        Self::new_owned_impl(None, Some(key), 0, Location::caller(), initial)
    }

    /// Creates a persisted flat signal owned by the current scope, hydrating directly from any
    /// staged snapshot or hot-reload archive under `slot_key(name)` with `SLOT_PERSIST`.
    #[track_caller]
    pub fn persisted(name: &str, initial: T) -> Self
    where
        T: FlatStateOwned,
    {
        Self::new_owned_impl(None, Some(slot_key(name)), SLOT_PERSIST, Location::caller(), initial)
    }

    /// Creates a persisted flat signal anchored to an explicit `scope`, hydrating directly under
    /// `slot_key(name)` with `SLOT_PERSIST`.
    #[track_caller]
    pub fn persisted_in_scope(scope: ScopeId, name: &str, initial: T) -> Self
    where
        T: FlatStateOwned,
    {
        Self::new_owned_impl(
            Some(scope),
            Some(slot_key(name)),
            SLOT_PERSIST,
            Location::caller(),
            initial,
        )
    }

    /// Creates a flat signal anchored to an explicit `scope`.
    #[track_caller]
    pub fn new_in_scope(scope: ScopeId, initial: T) -> Self
    where
        T: FlatStateOwned,
    {
        Self::new_owned_impl(Some(scope), None, 0, Location::caller(), initial)
    }

    #[track_caller]
    pub(crate) fn new_volatile_in_scope(scope: ScopeId, initial: T) -> Self
    where
        T: FlatStateOwned,
    {
        Self::new_owned_impl(Some(scope), None, SLOT_VOLATILE, Location::caller(), initial)
    }

    fn new_flat_impl(
        explicit_scope: Option<ScopeId>,
        explicit_key: Option<u64>,
        flags: u32,
        loc: &'static Location<'static>,
        initial: T,
    ) -> Self {
        with_pinned_runtime(|rt| {
            let scope = explicit_scope.unwrap_or_else(|| rt.current_scope.get());
            let (path_hash, ord, scoped_snap_idx) = {
                let mut core = rt.core.borrow_mut();
                let (path_hash, ord) = core
                    .scopes
                    .next_signal_key_parts(scope)
                    .expect("cannot create Signal on disposed scope");
                let scoped_idx = if rt.scoped_snapshot_depth.get() > 0 {
                    let slab = rt.state_slab.borrow();
                    slab.matching_scoped_snapshot(|root| core.scopes.is_in_subtree(scope, root))
                } else {
                    None
                };
                (path_hash, ord, scoped_idx)
            };
            let key = explicit_key.unwrap_or_else(|| {
                callsite_slot_key(loc.file(), loc.line(), loc.column(), path_hash, ord)
            });
            let id = rt.state_slab.borrow_mut().alloc_slot(
                scope,
                key,
                flags,
                &initial,
                None,
                None,
                scoped_snap_idx,
            );
            let mut core = rt.core.borrow_mut();
            core.register_flat_dep(id);
            core.scopes.records[scope.index as usize].owned_flat.push(id);
            Self {
                index: id.index,
                generation: id.generation,
                runtime_id: rt.id,
                _marker: PhantomData,
            }
        })
    }

    fn new_owned_impl(
        explicit_scope: Option<ScopeId>,
        explicit_key: Option<u64>,
        flags: u32,
        loc: &'static Location<'static>,
        initial: T,
    ) -> Self
    where
        T: FlatStateOwned,
    {
        with_pinned_runtime(|rt| {
            let scope = explicit_scope.unwrap_or_else(|| rt.current_scope.get());
            let (path_hash, ord, scoped_snap_idx) = {
                let mut core = rt.core.borrow_mut();
                let (path_hash, ord) = core
                    .scopes
                    .next_signal_key_parts(scope)
                    .expect("cannot create Signal on disposed scope");
                let scoped_idx = if rt.scoped_snapshot_depth.get() > 0 {
                    let slab = rt.state_slab.borrow();
                    slab.matching_scoped_snapshot(|root| core.scopes.is_in_subtree(scope, root))
                } else {
                    None
                };
                (path_hash, ord, scoped_idx)
            };
            let key = explicit_key.unwrap_or_else(|| {
                callsite_slot_key(loc.file(), loc.line(), loc.column(), path_hash, ord)
            });
            let id = rt.state_slab.borrow_mut().alloc_slot(
                scope,
                key,
                flags,
                &initial,
                Some(materialize_flat_owned::<T>),
                Some(with_flat_owned::<T>),
                scoped_snap_idx,
            );
            let mut core = rt.core.borrow_mut();
            core.register_flat_dep(id);
            core.scopes.records[scope.index as usize].owned_flat.push(id);
            Self {
                index: id.index,
                generation: id.generation,
                runtime_id: rt.id,
                _marker: PhantomData,
            }
        })
    }

    /// Key under which snapshots keep this signal: the same for the same call site at the same place
    /// of the scope tree, also in another run of the program.
    #[inline]
    pub fn persistent_key(self) -> Option<u64> {
        try_with_pinned_owned_runtime(self.runtime_id, |rt| {
            rt.state_slab.borrow().key_of(self.slot_id())
        })
        .ok()
        .flatten()
    }

    /// Attaches `SLOT_PERSIST` and an explicit stable key `slot_key(name)` for cold persistence,
    /// re-running hydration against any staged snapshot or hot-reload archive so
    /// `Signal::new(0).persist("counter")` hydrates identically to `Signal::persisted("counter", 0)`.
    #[inline]
    pub fn persist(self, name: &str) -> Self {
        let _ = try_with_pinned_owned_runtime(self.runtime_id, |rt| {
            let id = self.slot_id();
            let scoped_idx = if rt.scoped_snapshot_depth.get() > 0 {
                let slab = rt.state_slab.borrow();
                slab.owner_scope(id).and_then(|owner| {
                    let core = rt.core.borrow();
                    slab.matching_scoped_snapshot(|root| core.scopes.is_in_subtree(owner, root))
                })
            } else {
                None
            };
            let changed = rt
                .state_slab
                .borrow_mut()
                .persist_and_rehydrate::<T>(id, slot_key(name), scoped_idx);
            if changed {
                rt.core.borrow_mut().bump_flat_dep_and_push(id);
                rt.maybe_auto_flush();
            }
        });
        self
    }

    /// Marks this slot as `SLOT_VOLATILE` (skipped during `dump_persisted()`).
    #[inline]
    pub fn volatile(self) -> Self {
        let _ = try_with_owned_runtime(self.runtime_id, |rt| {
            rt.state_slab
                .borrow_mut()
                .update_flags(self.slot_id(), SLOT_VOLATILE, SLOT_PERSIST);
        });
        self
    }

    /// Returns `true` if this signal's backing slab slot is still alive on its owning runtime.
    #[inline(always)]
    pub fn is_alive(self) -> bool {
        flat_is_alive(self.runtime_id, self.slot_id())
    }

    /// Tracks this signal and passes its zero-copy `T::View<'_>` into `f`, panicking if disposed.
    #[track_caller]
    #[inline]
    pub fn with_view<R>(self, f: impl FnOnce(T::View<'_>) -> R) -> R {
        self.try_with_view_at(Location::caller(), f)
            .expect("Signal::with_view on disposed or foreign signal")
    }

    /// Fallible variant of [`Self::with_view`] returning `Err(ReactiveError)` if disposed or busy.
    #[track_caller]
    #[inline]
    pub fn try_with_view<R>(self, f: impl FnOnce(T::View<'_>) -> R) -> Result<R, ReactiveError> {
        self.try_with_view_at(Location::caller(), f)
    }

    #[inline]
    fn try_with_view_at<R>(
        self,
        caller: &'static Location<'static>,
        f: impl FnOnce(T::View<'_>) -> R,
    ) -> Result<R, ReactiveError> {
        try_with_pinned_owned_runtime(self.runtime_id, |rt| {
            let id = self.slot_id();
            {
                let slab = rt
                    .state_slab
                    .try_borrow()
                    .map_err(|_| ReactiveError::BorrowConflict)?;
                if !slab.is_alive(id) {
                    return Err(ReactiveError::Disposed);
                }
            }
            rt.maybe_track_read(DepId::Flat(id), caller);
            let slab = rt
                .state_slab
                .try_borrow()
                .map_err(|_| ReactiveError::BorrowConflict)?;
            if !slab.is_alive(id) {
                return Err(ReactiveError::Disposed);
            }
            let view = T::view_from_slab(slab.slot_data(id.index));
            Ok(f(view))
        })?
    }

    /// Borrows `T::View<'_>` without subscribing the active observer, panicking if disposed.
    #[inline]
    pub fn peek_view<R>(self, f: impl FnOnce(T::View<'_>) -> R) -> R {
        self.try_peek_view(f)
            .expect("Signal::peek_view on disposed or foreign signal")
    }

    /// Fallible untracked variant of [`Self::try_with_view`].
    #[inline]
    pub fn try_peek_view<R>(self, f: impl FnOnce(T::View<'_>) -> R) -> Result<R, ReactiveError> {
        try_with_pinned_owned_runtime(self.runtime_id, |rt| {
            let id = self.slot_id();
            let slab = rt
                .state_slab
                .try_borrow()
                .map_err(|_| ReactiveError::BorrowConflict)?;
            if !slab.is_alive(id) {
                return Err(ReactiveError::Disposed);
            }
            let view = T::view_from_slab(slab.slot_data(id.index));
            Ok(f(view))
        })?
    }

    /// Writes `value` into the slab slot and notifies subscribers if the encoded bytes changed.
    #[inline]
    pub fn set(self, value: T) {
        let _ = self.try_set(value);
    }

    /// Fallibly writes `value`, returning `Ok(true)` if the stored bytes changed.
    #[inline]
    pub fn try_set(self, value: T) -> Result<bool, ReactiveError> {
        try_with_pinned_owned_runtime(self.runtime_id, |rt| {
            let id = self.slot_id();
            let changed = {
                let mut slab = rt
                    .state_slab
                    .try_borrow_mut()
                    .map_err(|_| ReactiveError::BorrowConflict)?;
                if !slab.is_alive(id) {
                    return Err(ReactiveError::Disposed);
                }
                slab.write_slot_value(id.index, &value)
            };
            if changed {
                rt.core.borrow_mut().bump_flat_dep_and_push(id);
                rt.maybe_auto_flush();
            }
            Ok(changed)
        })?
    }

    /// Writes `value` and returns `true` iff the slot was live and its encoded bytes changed.
    #[inline]
    pub fn set_if_changed(self, value: T) -> bool {
        self.try_set(value).unwrap_or(false)
    }
}

impl<T: FlatStateOwned> Signal<T> {
    /// Tracks this signal and returns a materialized owned `T`, panicking if disposed.
    #[track_caller]
    #[inline]
    pub fn get(self) -> T {
        self.try_get_at(Location::caller())
            .expect("Signal::get on disposed signal")
    }

    /// Fallible variant of [`Self::get`] returning `Err(ReactiveError)` if disposed or busy.
    #[track_caller]
    #[inline]
    pub fn try_read(self) -> Result<T, ReactiveError> {
        self.try_get_at(Location::caller())
    }

    /// Tracks this signal, materializes `T`, and passes `&T` into `f`.
    #[track_caller]
    #[inline]
    pub fn try_with<R>(self, f: impl FnOnce(&T) -> R) -> Result<R, ReactiveError> {
        let val = self.try_get_at(Location::caller())?;
        Ok(f(&val))
    }

    /// Materializes `T` without subscribing the active observer, panicking if disposed.
    #[inline]
    pub fn peek(self) -> T {
        self.try_peek().expect("Signal::peek on disposed signal")
    }

    /// Fallible untracked variant of [`Self::try_read`].
    #[inline]
    pub fn try_peek(self) -> Result<T, ReactiveError> {
        try_with_pinned_owned_runtime(self.runtime_id, |rt| {
            let id = self.slot_id();
            let slab = rt
                .state_slab
                .try_borrow()
                .map_err(|_| ReactiveError::BorrowConflict)?;
            if !slab.is_alive(id) {
                return Err(ReactiveError::Disposed);
            }
            Ok(T::from_slab(slab.slot_data(id.index)))
        })?
    }

    #[inline]
    fn try_get_at(self, caller: &'static Location<'static>) -> Result<T, ReactiveError> {
        try_with_pinned_owned_runtime(self.runtime_id, |rt| {
            let id = self.slot_id();
            {
                let slab = rt
                    .state_slab
                    .try_borrow()
                    .map_err(|_| ReactiveError::BorrowConflict)?;
                if !slab.is_alive(id) {
                    return Err(ReactiveError::Disposed);
                }
            }
            rt.maybe_track_read(DepId::Flat(id), caller);
            let slab = rt
                .state_slab
                .try_borrow()
                .map_err(|_| ReactiveError::BorrowConflict)?;
            if !slab.is_alive(id) {
                return Err(ReactiveError::Disposed);
            }
            Ok(T::from_slab(slab.slot_data(id.index)))
        })?
    }

    /// Materializes `T`, mutates it via `f`, and writes back if changed (no-op if disposed).
    #[inline]
    pub fn update(self, f: impl FnOnce(&mut T)) {
        let _ = self.try_write(f);
    }

    /// Fallibly materializes `T`, mutates it via `f`, and writes the result back to the slab.
    #[inline]
    pub fn try_write<R>(self, f: impl FnOnce(&mut T) -> R) -> Result<R, ReactiveError> {
        let mut val = self.try_peek()?;
        let out = f(&mut val);
        self.try_set(val)?;
        Ok(out)
    }

    #[inline]
    fn ensure_materializer(self) {
        let id = self.slot_id();
        let _ = try_with_owned_runtime(self.runtime_id, |rt| {
            let needs = rt
                .state_slab
                .try_borrow()
                .is_ok_and(|s| s.is_alive(id) && !s.has_materialize(id));
            if needs && let Ok(mut slab) = rt.state_slab.try_borrow_mut() {
                slab.ensure_materialize::<T>(id, materialize_flat_owned::<T>, with_flat_owned::<T>);
            }
        });
    }

    /// Erases this signal into a read-only [`ReadSignal<T>`] handle.
    #[inline]
    pub fn read_only(self) -> ReadSignal<T> {
        self.ensure_materializer();
        ReadSignal {
            tagged_index: views::TaggedSlotIndex(pack_tagged(READ_KIND_FLAT, self.index)),
            generation: self.generation,
            runtime_id: self.runtime_id,
            _marker: PhantomData,
        }
    }

    /// Erases this signal into a write-only [`WriteSignal<T>`] handle.
    #[inline]
    pub fn write_only(self) -> WriteSignal<T> {
        self.ensure_materializer();
        WriteSignal {
            tagged_index: views::TaggedSlotIndex(pack_tagged(WRITE_KIND_FLAT, self.index)),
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

unsafe fn materialize_flat_owned<U: FlatStateOwned>(
    slab: &StateSlab,
    slot_idx: u32,
    out: *mut (),
) {
    let val = U::from_slab(slab.slot_data(slot_idx));
    // SAFETY: Caller verified `rust_type_id == TypeId::of::<U>()` and `out` is aligned `MaybeUninit<U>`.
    unsafe { out.cast::<U>().write(val) };
}

fn with_flat_owned<U: FlatStateOwned>(
    slab_cell: &RefCell<StateSlab>,
    id: SlotId,
    f: &mut dyn FnMut(*const ()),
) -> Result<(), ReactiveError> {
    let val = {
        let slab = slab_cell
            .try_borrow()
            .map_err(|_| ReactiveError::BorrowConflict)?;
        if !slab.is_alive(id) {
            return Err(ReactiveError::Disposed);
        }
        U::from_slab(slab.slot_data(id.index))
    };
    f(core::ptr::from_ref(&val).cast::<()>());
    Ok(())
}

impl<T: FlatStateOwned + fmt::Display> fmt::Display for Signal<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.try_read() {
            Ok(v) => fmt::Display::fmt(&v, f),
            Err(_) => Ok(()),
        }
    }
}

const _: () = {
    assert!(size_of::<Signal<i32>>() == 16);
    assert!(size_of::<Option<Signal<i32>>>() == 16);
    assert!(size_of::<Signal<String>>() == 16);
    assert!(size_of::<LocalSignal<String>>() == 16);
    assert!(size_of::<StoredValue<String>>() == 16);
    assert!(size_of::<ReadSignal<i32>>() == 16);
    assert!(size_of::<WriteSignal<i32>>() == 16);
    assert!(size_of::<Trigger>() == 16);
    assert!(size_of::<Option<Trigger>>() == 16);
    assert!(size_of::<CopyProp<i32>>() == 16);
    assert!(size_of::<Callback<i32, ()>>() == 16);
};
