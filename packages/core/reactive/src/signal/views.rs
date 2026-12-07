//! Polymorphic 8-byte `Copy` read/write/prop views: `ReadSignal<T>`, `WriteSignal<T>`, `CopyProp<T>`.

use core::fmt;
use core::marker::PhantomData;
use core::panic::Location;
use std::any::Any;
use std::rc::Rc;

use crate::ids::{
    pack_tagged, unpack_tagged, DepId, DerivedPropId, FieldId, MemoId, ReactiveError, SlotId,
};
use crate::memo::Memo;
use crate::runtime::{try_with_runtime, with_runtime, DerivedPropSlot};
use crate::state_slab::FlatStateOwned;
use crate::store::FieldSignal;

use super::local::{LocalSignal, StoredValue};
use super::Signal;

pub(crate) const READ_KIND_FLAT: u8 = 0;
pub(crate) const READ_KIND_LOCAL: u8 = 1;
pub(crate) const READ_KIND_MEMO: u8 = 2;
pub(crate) const READ_KIND_FIELD: u8 = 3;

pub(crate) const WRITE_KIND_FLAT: u8 = 0;
pub(crate) const WRITE_KIND_LOCAL: u8 = 1;

const COPY_PROP_STORED: u8 = 0;
const COPY_PROP_LOCAL: u8 = 1;
const COPY_PROP_MEMO: u8 = 2;
const COPY_PROP_DERIVED: u8 = 3;
const COPY_PROP_FLAT: u8 = 4;
const COPY_PROP_FIELD: u8 = 5;

const COPY_PROP_TAG_SHIFT: u32 = 29;
const COPY_PROP_INDEX_MASK: u32 = (1u32 << COPY_PROP_TAG_SHIFT) - 1;

/// Packed `(kind_tag, slot_index)` word shared by [`ReadSignal`], [`WriteSignal`], and [`CopyProp`].
#[repr(transparent)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct TaggedSlotIndex(pub(crate) u32);

#[inline(always)]
const fn pack_copy_prop(tag: u8, index: u32) -> TaggedSlotIndex {
    debug_assert!((tag as u32) <= 7);
    debug_assert!(index <= COPY_PROP_INDEX_MASK);
    TaggedSlotIndex(((tag as u32) << COPY_PROP_TAG_SHIFT) | (index & COPY_PROP_INDEX_MASK))
}

#[inline(always)]
const fn unpack_copy_prop(raw: TaggedSlotIndex) -> (u8, u32) {
    (
        (raw.0 >> COPY_PROP_TAG_SHIFT) as u8,
        raw.0 & COPY_PROP_INDEX_MASK,
    )
}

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

/// 8-byte `Copy` unified read handle reading from `Signal<T>`, `LocalSignal<T>`, `Memo<T>`,
/// or `FieldSignal<T>`.
#[repr(C)]
pub struct ReadSignal<T: 'static> {
    pub(crate) tagged_index: TaggedSlotIndex,
    pub(crate) generation: u32,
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
        self.tagged_index == other.tagged_index && self.generation == other.generation
    }
}
impl<T: 'static> Eq for ReadSignal<T> {}
impl<T: 'static> fmt::Debug for ReadSignal<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (kind, idx) = unpack_tagged(self.tagged_index.0);
        write!(f, "ReadSignal(k{kind}:{idx}@{})", self.generation)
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
            _marker: PhantomData,
        }
    }
}

impl<T: 'static> ReadSignal<T> {
    /// Returns `true` if the underlying signal, memo, or field is still alive.
    #[inline]
    pub fn is_alive(self) -> bool {
        let (kind, idx) = unpack_tagged(self.tagged_index.0);
        match kind {
            READ_KIND_FLAT => try_with_runtime(|rt| {
                rt.state_slab
                    .try_borrow()
                    .is_ok_and(|s| s.is_alive(SlotId::new(idx, self.generation)))
            })
            .unwrap_or(false),
            READ_KIND_LOCAL => LocalSignal::<T> {
                index: idx,
                generation: self.generation,
                _marker: PhantomData,
            }
            .is_alive(),
            READ_KIND_MEMO => Memo::<T>::from_raw(MemoId::new(idx, self.generation)).is_alive(),
            READ_KIND_FIELD => {
                FieldSignal::<T>::from_raw(FieldId::new(idx, self.generation)).is_alive()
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
            READ_KIND_FLAT => try_with_runtime(|rt| {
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
                let val = {
                    let slab = rt
                        .state_slab
                        .try_borrow()
                        .map_err(|_| ReactiveError::BorrowConflict)?;
                    if !slab.is_alive(id) {
                        return Err(ReactiveError::Disposed);
                    }
                    slab.try_materialize::<T>(id)
                        .ok_or(ReactiveError::TypeMismatch)?
                };
                Ok(f(&val))
            })?,
            READ_KIND_LOCAL => LocalSignal::<T> {
                index: idx,
                generation: self.generation,
                _marker: PhantomData,
            }
            .try_with(f),
            READ_KIND_MEMO => Memo::<T>::from_raw(MemoId::new(idx, self.generation)).try_with(f),
            READ_KIND_FIELD => {
                FieldSignal::<T>::from_raw(FieldId::new(idx, self.generation)).try_with(f)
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

/// 8-byte `Copy` unified write handle writing to `Signal<T>` or `LocalSignal<T>`.
#[repr(C)]
pub struct WriteSignal<T: 'static> {
    pub(crate) tagged_index: TaggedSlotIndex,
    pub(crate) generation: u32,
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
        self.tagged_index == other.tagged_index && self.generation == other.generation
    }
}
impl<T: 'static> Eq for WriteSignal<T> {}
impl<T: 'static> fmt::Debug for WriteSignal<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (kind, idx) = unpack_tagged(self.tagged_index.0);
        write!(f, "WriteSignal(k{kind}:{idx}@{})", self.generation)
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
    /// Returns `true` if the underlying flat or local signal is still alive.
    #[inline]
    pub fn is_alive(self) -> bool {
        let (kind, idx) = unpack_tagged(self.tagged_index.0);
        match kind {
            WRITE_KIND_FLAT => try_with_runtime(|rt| {
                rt.state_slab
                    .try_borrow()
                    .is_ok_and(|s| s.is_alive(SlotId::new(idx, self.generation)))
            })
            .unwrap_or(false),
            WRITE_KIND_LOCAL => LocalSignal::<T> {
                index: idx,
                generation: self.generation,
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
            WRITE_KIND_FLAT => try_with_runtime(|rt| {
                let id = SlotId::new(idx, self.generation);
                let write_res = {
                    let mut slab = rt
                        .state_slab
                        .try_borrow_mut()
                        .map_err(|_| ReactiveError::BorrowConflict)?;
                    slab.try_write_erased(id, next)
                };
                match write_res {
                    Ok(changed) => {
                        if changed {
                            rt.core.borrow_mut().bump_flat_dep_and_push(id);
                            rt.maybe_auto_flush();
                        }
                        Ok(())
                    }
                    Err((val, err)) => {
                        // Drop user value strictly outside all RefCell borrows!
                        drop(val);
                        Err(err)
                    }
                }
            })?,
            WRITE_KIND_LOCAL => LocalSignal::<T> {
                index: idx,
                generation: self.generation,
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
                let mut val = try_with_runtime(|rt| {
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
                _marker: PhantomData,
            }
            .try_write(f),
            _ => Err(ReactiveError::Disposed),
        }
    }
}

/// 8-byte `Copy` prop handle wrapping `StoredValue<T>`, `LocalSignal<T>`, `Memo<T>`, or a
/// scope-owned derived closure `Fn() -> T`.
#[repr(C)]
pub struct CopyProp<T: 'static> {
    tagged_index: TaggedSlotIndex,
    generation: u32,
    _marker: PhantomData<fn() -> T>,
}

impl<T: 'static> Clone for CopyProp<T> {
    #[inline(always)]
    fn clone(&self) -> Self {
        *self
    }
}
impl<T: 'static> Copy for CopyProp<T> {}
impl<T: 'static> PartialEq for CopyProp<T> {
    #[inline(always)]
    fn eq(&self, other: &Self) -> bool {
        self.tagged_index == other.tagged_index && self.generation == other.generation
    }
}
impl<T: 'static> Eq for CopyProp<T> {}
impl<T: 'static> fmt::Debug for CopyProp<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (k, idx) = unpack_copy_prop(self.tagged_index);
        write!(f, "CopyProp(k{k}:{idx}@{})", self.generation)
    }
}

impl<T: 'static> CopyProp<T> {
    /// Wraps a non-reactive static value into a [`CopyProp<T>`].
    #[inline]
    pub fn from_static(value: T) -> Self {
        let sv = StoredValue::new(value);
        Self {
            tagged_index: pack_copy_prop(COPY_PROP_STORED, sv.index),
            generation: sv.generation,
            _marker: PhantomData,
        }
    }

    /// Wraps a flat [`Signal<T>`] into a [`CopyProp<T>`].
    #[inline]
    pub fn from_signal(sig: Signal<T>) -> Self
    where
        T: FlatStateOwned,
    {
        Self::from_read_signal(sig.read_only())
    }

    /// Wraps a [`LocalSignal<T>`] into a [`CopyProp<T>`].
    #[inline]
    pub fn from_local(sig: LocalSignal<T>) -> Self {
        Self {
            tagged_index: pack_copy_prop(COPY_PROP_LOCAL, sig.index),
            generation: sig.generation,
            _marker: PhantomData,
        }
    }

    /// Wraps a [`Memo<T>`] into a [`CopyProp<T>`].
    #[inline]
    pub fn from_memo(memo: Memo<T>) -> Self {
        Self {
            tagged_index: pack_copy_prop(COPY_PROP_MEMO, memo.index),
            generation: memo.generation,
            _marker: PhantomData,
        }
    }

    /// Zero-allocation conversion from any [`ReadSignal<T>`] (`Signal`, `LocalSignal`, `Memo`,
    /// or `FieldSignal`) directly into an 8-byte `CopyProp<T>`.
    #[inline]
    pub fn from_read_signal(sig: ReadSignal<T>) -> Self {
        let (kind, idx) = unpack_tagged(sig.tagged_index.0);
        let tag = match kind {
            READ_KIND_FLAT => COPY_PROP_FLAT,
            READ_KIND_LOCAL => COPY_PROP_LOCAL,
            READ_KIND_MEMO => COPY_PROP_MEMO,
            READ_KIND_FIELD => COPY_PROP_FIELD,
            _ => COPY_PROP_FLAT,
        };
        Self {
            tagged_index: pack_copy_prop(tag, idx),
            generation: sig.generation,
            _marker: PhantomData,
        }
    }

    /// Wraps a scope-owned derived closure `Fn() -> T` into a [`CopyProp<T>`].
    pub fn from_derived(f: impl Fn() -> T + 'static) -> Self {
        with_runtime(|rt| {
            let scope = rt.current_scope.get();
            let mut core = rt.core.borrow_mut();
            assert!(
                core.scopes.is_alive(scope),
                "cannot create CopyProp on disposed scope"
            );
            let boxed: Rc<dyn Fn() -> T> = Rc::new(f);
            let erased: Rc<dyn Any> = Rc::new(boxed);
            let id = if let Some(idx) = core.free_derived_props.pop_front() {
                let s = &mut core.derived_props[idx as usize];
                let generation = s.generation;
                s.live = true;
                s.owner_scope = scope;
                s.func = Some(erased);
                DerivedPropId::new(idx, generation)
            } else {
                let idx = u32::try_from(core.derived_props.len()).expect("CopyProp limit exceeded");
                core.derived_props.push(DerivedPropSlot {
                    generation: 1,
                    live: true,
                    owner_scope: scope,
                    func: Some(erased),
                });
                DerivedPropId::new(idx, 1)
            };
            core.scopes.records[scope.index as usize]
                .owned_derived_props
                .push(id);
            Self {
                tagged_index: pack_copy_prop(COPY_PROP_DERIVED, id.index),
                generation: id.generation,
                _marker: PhantomData,
            }
        })
    }

    /// Returns `true` if this copy prop reads reactive state rather than a static stored value.
    #[inline]
    pub const fn is_reactive(self) -> bool {
        unpack_copy_prop(self.tagged_index).0 != COPY_PROP_STORED
    }

    /// Fallibly evaluates or reads the prop and passes `&T` into `f`.
    #[track_caller]
    #[inline]
    pub fn try_with<R>(self, f: impl FnOnce(&T) -> R) -> Result<R, ReactiveError> {
        let (kind, idx) = unpack_copy_prop(self.tagged_index);
        match kind {
            COPY_PROP_STORED => StoredValue::<T> {
                index: idx,
                generation: self.generation,
                _marker: PhantomData,
            }
            .try_with(f),
            COPY_PROP_FLAT => ReadSignal::<T> {
                tagged_index: TaggedSlotIndex(pack_tagged(READ_KIND_FLAT, idx)),
                generation: self.generation,
                _marker: PhantomData,
            }
            .try_with(f),
            COPY_PROP_LOCAL => LocalSignal::<T> {
                index: idx,
                generation: self.generation,
                _marker: PhantomData,
            }
            .try_with(f),
            COPY_PROP_MEMO => Memo::<T>::from_raw(MemoId::new(idx, self.generation)).try_with(f),
            COPY_PROP_FIELD => {
                FieldSignal::<T>::from_raw(FieldId::new(idx, self.generation)).try_with(f)
            }
            COPY_PROP_DERIVED => {
                let func: Rc<dyn Fn() -> T> = try_with_runtime(|rt| {
                    let core = rt.core.borrow();
                    let slot = core
                        .derived_props
                        .get(idx as usize)
                        .filter(|s| s.live && s.generation == self.generation)
                        .ok_or(ReactiveError::Disposed)?;
                    let any = slot.func.as_ref().ok_or(ReactiveError::Disposed)?;
                    #[expect(
                        clippy::disallowed_methods,
                        reason = "DerivedPropSlot stores type-erased Rc<dyn Any> so dispose_scope frees derived props without knowing T"
                    )]
                    let typed = any
                        .downcast_ref::<Rc<dyn Fn() -> T>>()
                        .ok_or(ReactiveError::TypeMismatch)?;
                    Ok(Rc::clone(typed))
                })??;
                let val = func();
                Ok(f(&val))
            }
            _ => Err(ReactiveError::Disposed),
        }
    }

    /// Reads or evaluates the prop and passes `&T` into `f`, panicking if disposed.
    #[track_caller]
    #[inline]
    pub fn with<R>(self, f: impl FnOnce(&T) -> R) -> R {
        self.try_with(f).expect("CopyProp::with on disposed handle")
    }

    /// Reads or evaluates the prop and returns a cloned `T`, panicking if disposed.
    #[track_caller]
    #[inline]
    pub fn get(self) -> T
    where
        T: Clone,
    {
        self.with(Clone::clone)
    }
}

impl<T: fmt::Display + 'static> fmt::Display for CopyProp<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt_display_with(f, |cb| self.try_with(cb))
    }
}
