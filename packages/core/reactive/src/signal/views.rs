//! Polymorphic owner-qualified `Copy` read/write views: `ReadSignal<T>` and `WriteSignal<T>`.

use core::fmt;
use core::hash::{Hash, Hasher};
use core::marker::PhantomData;
use core::panic::Location;

use crate::ids::{
    pack_tagged, unpack_tagged, DepId, FieldId, MemoId, ReactiveError, RuntimeId, SlotId,
};
use crate::memo::Memo;
use crate::runtime::{try_with_owned_runtime, try_with_pinned_owned_runtime};
use crate::state_slab::FlatStateOwned;
use crate::store::FieldSignal;

use super::local::LocalSignal;
use super::Signal;

pub(crate) const READ_KIND_FLAT: u8 = 0;
pub(crate) const READ_KIND_LOCAL: u8 = 1;
pub(crate) const READ_KIND_MEMO: u8 = 2;
pub(crate) const READ_KIND_FIELD: u8 = 3;

pub(crate) const WRITE_KIND_FLAT: u8 = 0;
pub(crate) const WRITE_KIND_LOCAL: u8 = 1;

/// Packed `(kind_tag, slot_index)` word shared by [`ReadSignal`], [`WriteSignal`], and
/// [`super::CopyProp`].
#[repr(transparent)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct TaggedSlotIndex(pub(crate) u32);

#[inline]
pub(crate) fn fmt_display_with<T: fmt::Display, E>(
    f: &mut fmt::Formatter<'_>,
    try_with: impl FnOnce(&mut dyn FnMut(&T)) -> Result<(), E>,
) -> fmt::Result {
    let mut res = Ok(());
    let _ = try_with(&mut |v| {
        res = fmt::Display::fmt(v, f);
    });
    res
}

/// Owner-qualified `Copy` unified read handle reading from `Signal<T>`, `LocalSignal<T>`,
/// `Memo<T>`, or `FieldSignal<T>`.
#[repr(C)]
pub struct ReadSignal<T: 'static> {
    pub(crate) tagged_index: TaggedSlotIndex,
    pub(crate) generation: u32,
    pub(crate) runtime_id: RuntimeId,
    pub(crate) _marker: PhantomData<fn() -> T>,
}

impl<T: 'static> Clone for ReadSignal<T> {
    #[inline(always)]
    fn clone(&self) -> Self {
        *self
    }
}
impl<T: 'static> Copy for ReadSignal<T> {}
impl<T: 'static> PartialEq for ReadSignal<T> {
    #[inline(always)]
    fn eq(&self, other: &Self) -> bool {
        self.runtime_id == other.runtime_id
            && self.tagged_index == other.tagged_index
            && self.generation == other.generation
    }
}
impl<T: 'static> Eq for ReadSignal<T> {}
impl<T: 'static> Hash for ReadSignal<T> {
    #[inline(always)]
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.runtime_id.hash(state);
        self.tagged_index.0.hash(state);
        self.generation.hash(state);
    }
}
impl<T: 'static> fmt::Debug for ReadSignal<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (kind, idx) = unpack_tagged(self.tagged_index.0);
        write!(
            f,
            "ReadSignal(k{kind}:{idx}@{}#r{})",
            self.generation,
            self.runtime_id.get()
        )
    }
}

impl<T: FlatStateOwned> From<Signal<T>> for ReadSignal<T> {
    #[inline]
    fn from(sig: Signal<T>) -> Self {
        sig.read_only()
    }
}

impl<T: 'static> From<LocalSignal<T>> for ReadSignal<T> {
    #[inline]
    fn from(sig: LocalSignal<T>) -> Self {
        sig.read_only()
    }
}

impl<T: 'static> From<Memo<T>> for ReadSignal<T> {
    #[inline]
    fn from(memo: Memo<T>) -> Self {
        ReadSignal {
            tagged_index: TaggedSlotIndex(pack_tagged(READ_KIND_MEMO, memo.index)),
            generation: memo.generation,
            runtime_id: memo.runtime_id,
            _marker: PhantomData,
        }
    }
}

impl<T: 'static> From<FieldSignal<T>> for ReadSignal<T> {
    #[inline]
    fn from(field: FieldSignal<T>) -> Self {
        ReadSignal {
            tagged_index: TaggedSlotIndex(pack_tagged(READ_KIND_FIELD, field.index)),
            generation: field.generation,
            runtime_id: field.runtime_id,
            _marker: PhantomData,
        }
    }
}

impl<T: 'static> ReadSignal<T> {
    /// Returns `true` if the underlying signal, memo, or field is still alive on its owning runtime.
    #[inline]
    pub fn is_alive(self) -> bool {
        let (kind, idx) = unpack_tagged(self.tagged_index.0);
        match kind {
            READ_KIND_FLAT => try_with_owned_runtime(self.runtime_id, |rt| {
                rt.state_slab
                    .try_borrow()
                    .is_ok_and(|s| s.is_alive(SlotId::new(idx, self.generation)))
            })
            .unwrap_or(false),
            READ_KIND_LOCAL => LocalSignal::<T> {
                index: idx,
                generation: self.generation,
                runtime_id: self.runtime_id,
                _marker: PhantomData,
            }
            .is_alive(),
            READ_KIND_MEMO => {
                Memo::<T>::from_raw(MemoId::new(idx, self.generation), self.runtime_id).is_alive()
            }
            READ_KIND_FIELD => {
                FieldSignal::<T>::from_raw(FieldId::new(idx, self.generation), self.runtime_id)
                    .is_alive()
            }
            _ => false,
        }
    }

    /// Tracks the underlying dependency and borrows `&T` inside `f`.
    #[track_caller]
    #[inline]
    pub fn try_with<R>(self, f: impl FnOnce(&T) -> R) -> Result<R, ReactiveError> {
        let caller = Location::caller();
        let (kind, idx) = unpack_tagged(self.tagged_index.0);
        match kind {
            READ_KIND_FLAT => {
                let val = try_with_pinned_owned_runtime(self.runtime_id, |rt| {
                    let id = SlotId::new(idx, self.generation);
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
                    slab.try_materialize::<T>(id)
                        .ok_or(ReactiveError::TypeMismatch)
                })??;
                Ok(f(&val))
            }
            READ_KIND_LOCAL => LocalSignal::<T> {
                index: idx,
                generation: self.generation,
                runtime_id: self.runtime_id,
                _marker: PhantomData,
            }
            .try_with(f),
            READ_KIND_MEMO => {
                Memo::<T>::from_raw(MemoId::new(idx, self.generation), self.runtime_id).try_with(f)
            }
            READ_KIND_FIELD => {
                FieldSignal::<T>::from_raw(FieldId::new(idx, self.generation), self.runtime_id)
                    .try_with(f)
            }
            _ => Err(ReactiveError::Disposed),
        }
    }

    /// Tracks the underlying dependency and borrows `&T` inside `f`, panicking if disposed.
    #[track_caller]
    #[inline]
    pub fn with<R>(self, f: impl FnOnce(&T) -> R) -> R {
        self.try_with(f)
            .expect("ReadSignal::with on disposed handle")
    }

    /// Tracks the underlying dependency and returns a cloned `T`, panicking if disposed.
    #[track_caller]
    #[inline]
    pub fn get(self) -> T
    where
        T: Clone,
    {
        self.with(Clone::clone)
    }

    /// Fallible variant of [`Self::get`].
    #[track_caller]
    #[inline]
    pub fn try_read(self) -> Result<T, ReactiveError>
    where
        T: Clone,
    {
        self.try_with(Clone::clone)
    }

    /// Returns a cloned `T` without subscribing the active observer.
    #[inline]
    pub fn peek(self) -> T
    where
        T: Clone,
    {
        crate::effect::untrack(|| self.get())
    }
}

impl<T: fmt::Display + 'static> fmt::Display for ReadSignal<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt_display_with(f, |cb| self.try_with(cb))
    }
}

/// Owner-qualified `Copy` unified write handle writing to `Signal<T>` or `LocalSignal<T>`.
#[repr(C)]
pub struct WriteSignal<T: 'static> {
    pub(crate) tagged_index: TaggedSlotIndex,
    pub(crate) generation: u32,
    pub(crate) runtime_id: RuntimeId,
    pub(crate) _marker: PhantomData<fn(T)>,
}

impl<T: 'static> Clone for WriteSignal<T> {
    #[inline(always)]
    fn clone(&self) -> Self {
        *self
    }
}
impl<T: 'static> Copy for WriteSignal<T> {}
impl<T: 'static> PartialEq for WriteSignal<T> {
    #[inline(always)]
    fn eq(&self, other: &Self) -> bool {
        self.runtime_id == other.runtime_id
            && self.tagged_index == other.tagged_index
            && self.generation == other.generation
    }
}
impl<T: 'static> Eq for WriteSignal<T> {}
impl<T: 'static> Hash for WriteSignal<T> {
    #[inline(always)]
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.runtime_id.hash(state);
        self.tagged_index.0.hash(state);
        self.generation.hash(state);
    }
}
impl<T: 'static> fmt::Debug for WriteSignal<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (kind, idx) = unpack_tagged(self.tagged_index.0);
        write!(
            f,
            "WriteSignal(k{kind}:{idx}@{}#r{})",
            self.generation,
            self.runtime_id.get()
        )
    }
}

impl<T: FlatStateOwned> From<Signal<T>> for WriteSignal<T> {
    #[inline]
    fn from(sig: Signal<T>) -> Self {
        sig.write_only()
    }
}

impl<T: 'static> From<LocalSignal<T>> for WriteSignal<T> {
    #[inline]
    fn from(sig: LocalSignal<T>) -> Self {
        sig.write_only()
    }
}

impl<T: 'static> WriteSignal<T> {
    /// Returns `true` if the underlying flat or local signal is still alive on its owning runtime.
    #[inline]
    pub fn is_alive(self) -> bool {
        let (kind, idx) = unpack_tagged(self.tagged_index.0);
        match kind {
            WRITE_KIND_FLAT => try_with_owned_runtime(self.runtime_id, |rt| {
                rt.state_slab
                    .try_borrow()
                    .is_ok_and(|s| s.is_alive(SlotId::new(idx, self.generation)))
            })
            .unwrap_or(false),
            WRITE_KIND_LOCAL => LocalSignal::<T> {
                index: idx,
                generation: self.generation,
                runtime_id: self.runtime_id,
                _marker: PhantomData,
            }
            .is_alive(),
            _ => false,
        }
    }

    /// Writes `next` into the underlying signal and notifies subscribers (no-op if disposed).
    #[inline]
    pub fn set(self, next: T) {
        let _ = self.try_set(next);
    }

    /// Fallibly writes `next` into the underlying signal and notifies subscribers.
    pub fn try_set(self, next: T) -> Result<(), ReactiveError> {
        let (kind, idx) = unpack_tagged(self.tagged_index.0);
        match kind {
            WRITE_KIND_FLAT => {
                let res = try_with_pinned_owned_runtime(self.runtime_id, |rt| {
                    let id = SlotId::new(idx, self.generation);
                    let changed = {
                        let mut slab = rt
                            .state_slab
                            .try_borrow_mut()
                            .map_err(|_| ReactiveError::BorrowConflict)?;
                        slab.try_write_erased(id, &next)?
                    };
                    if changed {
                        rt.core.borrow_mut().bump_flat_dep_and_push(id);
                        rt.maybe_auto_flush();
                    }
                    Ok(())
                })?;
                // Drop `next` strictly outside all StateSlab and runtime borrows.
                drop(next);
                res
            }
            WRITE_KIND_LOCAL => LocalSignal::<T> {
                index: idx,
                generation: self.generation,
                runtime_id: self.runtime_id,
                _marker: PhantomData,
            }
            .try_set(next),
            _ => Err(ReactiveError::Disposed),
        }
    }

    /// Updates the underlying signal in place (no-op if disposed).
    #[inline]
    pub fn update(self, f: impl FnOnce(&mut T)) {
        let _ = self.try_write(f);
    }

    /// Fallibly mutates the underlying signal via `f` (never holds runtime borrows across `f` for
    /// flat signals; uses exclusive `WriteBorrowGuard` for `LocalSignal`).
    pub fn try_write<R>(self, f: impl FnOnce(&mut T) -> R) -> Result<R, ReactiveError> {
        let (kind, idx) = unpack_tagged(self.tagged_index.0);
        match kind {
            WRITE_KIND_FLAT => {
                let mut val = try_with_pinned_owned_runtime(self.runtime_id, |rt| {
                    let id = SlotId::new(idx, self.generation);
                    let slab = rt
                        .state_slab
                        .try_borrow()
                        .map_err(|_| ReactiveError::BorrowConflict)?;
                    if !slab.is_alive(id) {
                        return Err(ReactiveError::Disposed);
                    }
                    slab.try_materialize::<T>(id)
                        .ok_or(ReactiveError::TypeMismatch)
                })??;
                let out = f(&mut val);
                self.try_set(val)?;
                Ok(out)
            }
            WRITE_KIND_LOCAL => LocalSignal::<T> {
                index: idx,
                generation: self.generation,
                runtime_id: self.runtime_id,
                _marker: PhantomData,
            }
            .try_write(f),
            _ => Err(ReactiveError::Disposed),
        }
    }
}
