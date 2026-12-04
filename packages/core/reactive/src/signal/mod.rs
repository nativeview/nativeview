//! 8-byte `Copy` reactive handles: `Signal<T: FlatState>`, `ReadSignal<T>`, `WriteSignal<T>`,
//! `LocalSignal<T>`, `StoredValue<T>`, `Trigger`, `CopyProp<T>`, and `Callback<In, Out>`.

mod handles;
mod local;
mod views;

use core::fmt;
use core::marker::PhantomData;
use core::panic::Location;

use crate::ids::{pack_tagged, DepId, ReactiveError, ScopeId, SlotId};
use crate::runtime::{try_with_runtime, with_runtime};
use crate::state_slab::{
    callsite_slot_key, slot_key, FlatSlice, FlatState, FlatStateOwned, SLOT_PERSIST, SLOT_VOLATILE,
};

pub use handles::{Callback, Trigger};
pub use local::{LocalSignal, StoredValue};
pub use views::{CopyProp, ReadSignal, WriteSignal};
pub(crate) use views::{READ_KIND_FLAT, WRITE_KIND_FLAT};

/// 8-byte `Copy` reactive signal storing `T: FlatState` directly inside [`crate::StateSlab`].
#[repr(C)]
pub struct Signal<T: FlatState> {
    pub(crate) index: u32,
    pub(crate) generation: u32,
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
        self.index == other.index && self.generation == other.generation
    }
}
impl<T: FlatState> Eq for Signal<T> {}
impl<T: FlatState> fmt::Debug for Signal<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Signal({}@{})", self.index, self.generation)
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
        Self::new_owned_impl(None, None, Location::caller(), initial)
    }

    /// Creates a flat signal for any `T: FlatState` (including `FlatRes<R>`).
    #[track_caller]
    pub fn new_flat(initial: T) -> Self {
        Self::new_flat_impl(None, None, Location::caller(), initial)
    }

    /// Creates a flat signal with an explicit deterministic 64-bit key (`slot_key("name")`).
    #[track_caller]
    pub fn new_keyed(key: u64, initial: T) -> Self
    where
        T: FlatStateOwned,
    {
        Self::new_owned_impl(None, Some(key), Location::caller(), initial)
    }

    /// Creates a flat signal anchored to an explicit `scope`.
    #[track_caller]
    pub fn new_in_scope(scope: ScopeId, initial: T) -> Self
    where
        T: FlatStateOwned,
    {
        Self::new_owned_impl(Some(scope), None, Location::caller(), initial)
    }

    fn new_flat_impl(
        explicit_scope: Option<ScopeId>,
        explicit_key: Option<u64>,
        loc: &'static Location<'static>,
        initial: T,
    ) -> Self {
        with_runtime(|rt| {
            let scope = explicit_scope.unwrap_or_else(|| rt.current_scope.get());
            let mut core = rt.core.borrow_mut();
            let (path_hash, ord) = core
                .scopes
                .next_signal_key_parts(scope)
                .expect("cannot create Signal on disposed scope");
            let key = explicit_key.unwrap_or_else(|| {
                callsite_slot_key(loc.file(), loc.line(), loc.column(), path_hash, ord)
            });
            let id = core.state_slab.alloc_slot(scope, key, 0, &initial, None);
            core.scopes.nodes[scope.index as usize].owned_flat.push(id);
            Self {
                index: id.index,
                generation: id.generation,
                _marker: PhantomData,
            }
        })
    }

    fn new_owned_impl(
        explicit_scope: Option<ScopeId>,
        explicit_key: Option<u64>,
        loc: &'static Location<'static>,
        initial: T,
    ) -> Self
    where
        T: FlatStateOwned,
    {
        unsafe fn mat<U: FlatStateOwned>(
            slab: &crate::state_slab::StateSlab,
            slot_idx: u32,
            out: *mut (),
        ) {
            let val = U::from_slab(slab.slot_data(slot_idx));
            // SAFETY: Caller verified `rust_type_id == TypeId::of::<U>()` and `out` is aligned `MaybeUninit<U>`.
            unsafe { out.cast::<U>().write(val) };
        }
        with_runtime(|rt| {
            let scope = explicit_scope.unwrap_or_else(|| rt.current_scope.get());
            let mut core = rt.core.borrow_mut();
            let (path_hash, ord) = core
                .scopes
                .next_signal_key_parts(scope)
                .expect("cannot create Signal on disposed scope");
            let key = explicit_key.unwrap_or_else(|| {
                callsite_slot_key(loc.file(), loc.line(), loc.column(), path_hash, ord)
            });
            let id = core
                .state_slab
                .alloc_slot(scope, key, 0, &initial, Some(mat::<T>));
            core.scopes.nodes[scope.index as usize].owned_flat.push(id);
            Self {
                index: id.index,
                generation: id.generation,
                _marker: PhantomData,
            }
        })
    }

    /// Attaches `SLOT_PERSIST` and an explicit stable key `slot_key(name)` for cold persistence.
    #[inline]
    pub fn persist(self, name: &str) -> Self {
        let _ = try_with_runtime(|rt| {
            let mut core = rt.core.borrow_mut();
            core.state_slab.set_slot_key(self.slot_id(), slot_key(name));
            core.state_slab
                .update_flags(self.slot_id(), SLOT_PERSIST, SLOT_VOLATILE);
        });
        self
    }

    /// Marks this slot as `SLOT_VOLATILE` (skipped during `dump_persisted()`).
    #[inline]
    pub fn volatile(self) -> Self {
        let _ = try_with_runtime(|rt| {
            let mut core = rt.core.borrow_mut();
            core.state_slab
                .update_flags(self.slot_id(), SLOT_VOLATILE, SLOT_PERSIST);
        });
        self
    }

    #[inline]
    pub fn is_alive(self) -> bool {
        try_with_runtime(|rt| rt.core.borrow().state_slab.is_alive(self.slot_id())).unwrap_or(false)
    }

    #[track_caller]
    #[inline]
    pub fn with_view<R>(self, f: impl FnOnce(T::View<'_>) -> R) -> R {
        self.try_with_view_at(Location::caller(), f)
            .expect("Signal::with_view on disposed signal")
    }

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
        try_with_runtime(|rt| {
            let id = self.slot_id();
            if !rt.core.borrow().state_slab.is_alive(id) {
                return Err(ReactiveError::Disposed);
            }
            rt.maybe_track_read(DepId::Flat(id), caller);
            let core = rt.core.borrow();
            if !core.state_slab.is_alive(id) {
                return Err(ReactiveError::Disposed);
            }
            let view = T::view_from_slab(core.state_slab.slot_data(id.index));
            Ok(f(view))
        })?
    }

    #[inline]
    pub fn peek_view<R>(self, f: impl FnOnce(T::View<'_>) -> R) -> R {
        self.try_peek_view(f)
            .expect("Signal::peek_view on disposed signal")
    }

    #[inline]
    pub fn try_peek_view<R>(self, f: impl FnOnce(T::View<'_>) -> R) -> Result<R, ReactiveError> {
        try_with_runtime(|rt| {
            let id = self.slot_id();
            let core = rt.core.borrow();
            if !core.state_slab.is_alive(id) {
                return Err(ReactiveError::Disposed);
            }
            let view = T::view_from_slab(core.state_slab.slot_data(id.index));
            Ok(f(view))
        })?
    }

    #[inline]
    pub fn set(self, value: T) {
        let _ = self.try_set(value);
    }

    #[inline]
    pub fn try_set(self, value: T) -> Result<bool, ReactiveError> {
        try_with_runtime(|rt| {
            let id = self.slot_id();
            let changed = {
                let mut core = rt.core.borrow_mut();
                if !core.state_slab.is_alive(id) {
                    return Err(ReactiveError::Disposed);
                }
                let changed = core.state_slab.write_slot_value(id.index, &value);
                if changed {
                    core.push_dirty_from_dep(DepId::Flat(id));
                }
                changed
            };
            if changed {
                rt.maybe_auto_flush();
            }
            Ok(changed)
        })?
    }

    #[inline]
    pub fn set_if_changed(self, value: T) -> bool {
        self.try_set(value).unwrap_or(false)
    }
}

impl<T: FlatStateOwned> Signal<T> {
    #[track_caller]
    #[inline]
    pub fn get(self) -> T {
        self.try_get_at(Location::caller())
            .expect("Signal::get on disposed signal")
    }

    #[track_caller]
    #[inline]
    pub fn try_read(self) -> Result<T, ReactiveError> {
        self.try_get_at(Location::caller())
    }

    #[track_caller]
    #[inline]
    pub fn try_with<R>(self, f: impl FnOnce(&T) -> R) -> Result<R, ReactiveError> {
        let val = self.try_get_at(Location::caller())?;
        Ok(f(&val))
    }

    #[inline]
    pub fn peek(self) -> T {
        self.try_peek().expect("Signal::peek on disposed signal")
    }

    #[inline]
    pub fn try_peek(self) -> Result<T, ReactiveError> {
        try_with_runtime(|rt| {
            let id = self.slot_id();
            let core = rt.core.borrow();
            if !core.state_slab.is_alive(id) {
                return Err(ReactiveError::Disposed);
            }
            Ok(T::from_slab(core.state_slab.slot_data(id.index)))
        })?
    }

    #[inline]
    fn try_get_at(self, caller: &'static Location<'static>) -> Result<T, ReactiveError> {
        try_with_runtime(|rt| {
            let id = self.slot_id();
            if !rt.core.borrow().state_slab.is_alive(id) {
                return Err(ReactiveError::Disposed);
            }
            rt.maybe_track_read(DepId::Flat(id), caller);
            let core = rt.core.borrow();
            if !core.state_slab.is_alive(id) {
                return Err(ReactiveError::Disposed);
            }
            Ok(T::from_slab(core.state_slab.slot_data(id.index)))
        })?
    }

    #[inline]
    pub fn update(self, f: impl FnOnce(&mut T)) {
        let _ = self.try_write(f);
    }

    #[inline]
    pub fn try_write<R>(self, f: impl FnOnce(&mut T) -> R) -> Result<R, ReactiveError> {
        let mut val = self.try_peek()?;
        let out = f(&mut val);
        self.try_set(val)?;
        Ok(out)
    }

    #[inline]
    pub fn read_only(self) -> ReadSignal<T> {
        ReadSignal {
            tagged_index: pack_tagged(READ_KIND_FLAT, self.index),
            generation: self.generation,
            _marker: PhantomData,
        }
    }

    #[inline]
    pub fn write_only(self) -> WriteSignal<T> {
        WriteSignal {
            tagged_index: pack_tagged(WRITE_KIND_FLAT, self.index),
            generation: self.generation,
            _marker: PhantomData,
        }
    }

    #[inline]
    pub fn split(self) -> (ReadSignal<T>, WriteSignal<T>) {
        (self.read_only(), self.write_only())
    }
}

impl Signal<String> {
    #[inline]
    pub fn set_str(self, text: &str) -> bool {
        try_with_runtime(|rt| {
            let id = self.slot_id();
            let changed = {
                let mut core = rt.core.borrow_mut();
                if !core.state_slab.is_alive(id) {
                    return false;
                }
                let changed = core.state_slab.set_str_in_place(id.index, text);
                if changed {
                    core.push_dirty_from_dep(DepId::Flat(id));
                }
                changed
            };
            if changed {
                rt.maybe_auto_flush();
            }
            changed
        })
        .unwrap_or(false)
    }

    #[inline]
    pub fn push_str(self, suffix: &str) -> bool {
        try_with_runtime(|rt| {
            let id = self.slot_id();
            let changed = {
                let mut core = rt.core.borrow_mut();
                if !core.state_slab.is_alive(id) {
                    return false;
                }
                let changed = core.state_slab.push_str_in_place(id.index, suffix);
                if changed {
                    core.push_dirty_from_dep(DepId::Flat(id));
                }
                changed
            };
            if changed {
                rt.maybe_auto_flush();
            }
            changed
        })
        .unwrap_or(false)
    }

    #[inline]
    pub fn clear(self) -> bool {
        try_with_runtime(|rt| {
            let id = self.slot_id();
            let changed = {
                let mut core = rt.core.borrow_mut();
                if !core.state_slab.is_alive(id) {
                    return false;
                }
                let changed = core.state_slab.clear_str_in_place(id.index);
                if changed {
                    core.push_dirty_from_dep(DepId::Flat(id));
                }
                changed
            };
            if changed {
                rt.maybe_auto_flush();
            }
            changed
        })
        .unwrap_or(false)
    }
}

impl<T: FlatState> Signal<Vec<T>> {
    #[inline]
    pub fn push(self, item: T) {
        let _ = try_with_runtime(|rt| {
            let id = self.slot_id();
            let changed = {
                let mut core = rt.core.borrow_mut();
                if !core.state_slab.is_alive(id) {
                    return;
                }
                let changed = core.state_slab.vec_push(id.index, &item);
                if changed {
                    core.push_dirty_from_dep(DepId::Flat(id));
                }
                changed
            };
            if changed {
                rt.maybe_auto_flush();
            }
        });
    }

    #[inline]
    pub fn pop(self) -> Option<T>
    where
        T: FlatStateOwned,
    {
        try_with_runtime(|rt| {
            let id = self.slot_id();
            let popped = {
                let mut core = rt.core.borrow_mut();
                if !core.state_slab.is_alive(id) {
                    return None;
                }
                let popped = core.state_slab.vec_pop::<T>(id.index);
                if popped.is_some() {
                    core.push_dirty_from_dep(DepId::Flat(id));
                }
                popped
            };
            if popped.is_some() {
                rt.maybe_auto_flush();
            }
            popped
        })
        .ok()
        .flatten()
    }

    #[inline]
    pub fn set_at(self, index: usize, item: T) -> bool {
        try_with_runtime(|rt| {
            let id = self.slot_id();
            let changed = {
                let mut core = rt.core.borrow_mut();
                if !core.state_slab.is_alive(id) {
                    return false;
                }
                let changed = core.state_slab.vec_set_at(id.index, index, &item);
                if changed {
                    core.push_dirty_from_dep(DepId::Flat(id));
                }
                changed
            };
            if changed {
                rt.maybe_auto_flush();
            }
            changed
        })
        .unwrap_or(false)
    }

    #[inline]
    pub fn clear(self) -> bool {
        try_with_runtime(|rt| {
            let id = self.slot_id();
            let changed = {
                let mut core = rt.core.borrow_mut();
                if !core.state_slab.is_alive(id) {
                    return false;
                }
                let changed = core.state_slab.vec_clear(id.index);
                if changed {
                    core.push_dirty_from_dep(DepId::Flat(id));
                }
                changed
            };
            if changed {
                rt.maybe_auto_flush();
            }
            changed
        })
        .unwrap_or(false)
    }

    #[track_caller]
    #[inline]
    pub fn len(self) -> usize {
        self.with_view(|s: FlatSlice<'_, T>| s.len())
    }

    #[track_caller]
    #[inline]
    pub fn is_empty(self) -> bool {
        self.len() == 0
    }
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
    assert!(size_of::<Signal<i32>>() == 8);
    assert!(size_of::<Signal<String>>() == 8);
    assert!(size_of::<LocalSignal<String>>() == 8);
    assert!(size_of::<StoredValue<String>>() == 8);
    assert!(size_of::<ReadSignal<i32>>() == 8);
    assert!(size_of::<WriteSignal<i32>>() == 8);
    assert!(size_of::<Trigger>() == 8);
    assert!(size_of::<CopyProp<i32>>() == 8);
    assert!(size_of::<Callback<i32, ()>>() == 8);
};
