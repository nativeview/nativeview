//! Polymorphic owner-qualified `Copy` read/write views: `ReadSignal<T>` and `WriteSignal<T>`.

use core::fmt;
use core::marker::PhantomData;
use core::panic::Location;
use std::any::TypeId;

use crate::ids::{
    pack_tagged, unpack_tagged, DepId, LocalId, MemoId, ReactiveError, RuntimeId, SlotId, TriggerId,
};
use crate::memo::{memo_is_alive, read_memo_erased, Memo};
use crate::runtime::{try_with_owned_runtime, try_with_pinned_owned_runtime};
use crate::state_slab::FlatStateOwned;
use crate::store::{field_is_alive, read_field_erased, FieldSignal};

use super::local::{local_is_alive, read_local_erased, LocalSignal};
use super::{flat_is_alive, read_flat_erased, Signal};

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

#[cfg_attr(target_arch = "wasm32", inline(never))]
fn read_signal_is_alive(
    runtime_id: RuntimeId,
    tagged_index: TaggedSlotIndex,
    generation: u32,
) -> bool {
    let (kind, idx) = unpack_tagged(tagged_index.0);
    match kind {
        READ_KIND_FLAT => flat_is_alive(runtime_id, SlotId::new(idx, generation)),
        READ_KIND_LOCAL => local_is_alive(runtime_id, idx, generation),
        READ_KIND_MEMO => memo_is_alive(runtime_id, idx, generation),
        READ_KIND_FIELD => field_is_alive(runtime_id, idx, generation),
        _ => false,
    }
}

#[cfg_attr(target_arch = "wasm32", inline(never))]
fn read_signal_direct_version(
    runtime_id: RuntimeId,
    tagged_index: TaggedSlotIndex,
    generation: u32,
) -> u64 {
    let (kind, idx) = unpack_tagged(tagged_index.0);
    if kind == READ_KIND_MEMO {
        return 0;
    }
    try_with_owned_runtime(runtime_id, |rt| {
        rt.core.try_borrow().map_or(0, |core| match kind {
            READ_KIND_FLAT => core.dep_version(DepId::Flat(SlotId::new(idx, generation))),
            READ_KIND_LOCAL => core.dep_version(DepId::Local(LocalId::new(idx, generation))),
            READ_KIND_FIELD => core
                .fields
                .get(idx as usize)
                .filter(|e| {
                    e.live && e.generation == generation && e.trigger.runtime_id == runtime_id
                })
                .map_or(0, |e| {
                    core.dep_version(DepId::Trigger(TriggerId::new(
                        e.trigger.index,
                        e.trigger.generation,
                    )))
                }),
            _ => 0,
        })
    })
    .unwrap_or(0)
}

#[cfg_attr(target_arch = "wasm32", inline(never))]
fn write_signal_is_alive(
    runtime_id: RuntimeId,
    tagged_index: TaggedSlotIndex,
    generation: u32,
) -> bool {
    let (kind, idx) = unpack_tagged(tagged_index.0);
    match kind {
        WRITE_KIND_FLAT => flat_is_alive(runtime_id, SlotId::new(idx, generation)),
        WRITE_KIND_LOCAL => local_is_alive(runtime_id, idx, generation),
        _ => false,
    }
}

/// Non-generic core reader shared by [`ReadSignal<T>`], [`ErasedReadHandle`], and
/// [`super::CopyProp<T>`] (0 heap allocations).
#[cfg_attr(target_arch = "wasm32", inline(never))]
pub(crate) fn read_signal_erased(
    runtime_id: RuntimeId,
    tagged_index: TaggedSlotIndex,
    generation: u32,
    expected_type: TypeId,
    caller: &'static Location<'static>,
    f: &mut dyn FnMut(*const ()),
) -> Result<(), ReactiveError> {
    let (kind, idx) = unpack_tagged(tagged_index.0);
    match kind {
        READ_KIND_FLAT => {
            read_flat_erased(runtime_id, SlotId::new(idx, generation), expected_type, caller, f)
        }
        READ_KIND_LOCAL => {
            read_local_erased(runtime_id, idx, generation, expected_type, Some(caller), f)
        }
        READ_KIND_MEMO => {
            read_memo_erased(runtime_id, MemoId::new(idx, generation), expected_type, caller, f)
        }
        READ_KIND_FIELD => {
            read_field_erased(runtime_id, idx, generation, expected_type, caller, f)
        }
        _ => Err(ReactiveError::Disposed),
    }
}

/// Type-erased `Copy` read handle for [`ReadSignal<T>`] and [`Memo<T>`], enabling
/// zero-monomorphization prop dispatch in downstream crates.
#[doc(hidden)]
#[derive(Clone, Copy)]
pub struct ErasedReadHandle {
    runtime_id: RuntimeId,
    tagged_index: TaggedSlotIndex,
    generation: u32,
}

impl ErasedReadHandle {
    #[inline(always)]
    pub(crate) const fn from_read_signal(
        runtime_id: RuntimeId,
        tagged_index: TaggedSlotIndex,
        generation: u32,
    ) -> Self {
        Self {
            runtime_id,
            tagged_index,
            generation,
        }
    }

    #[inline(always)]
    pub(crate) const fn from_memo(runtime_id: RuntimeId, index: u32, generation: u32) -> Self {
        Self {
            runtime_id,
            tagged_index: TaggedSlotIndex(pack_tagged(READ_KIND_MEMO, index)),
            generation,
        }
    }

    /// Fallibly reads this handle after verifying `expected_type`, passing `*const T` as
    /// `*const ()` into `f`.
    #[track_caller]
    #[inline(always)]
    pub fn try_with_erased_ptr(
        self,
        expected_type: TypeId,
        f: &mut dyn FnMut(*const ()),
    ) -> Result<(), ReactiveError> {
        read_signal_erased(
            self.runtime_id,
            self.tagged_index,
            self.generation,
            expected_type,
            Location::caller(),
            f,
        )
    }

    /// Reads this handle after verifying `expected_type`, panicking if disposed or cyclic.
    #[track_caller]
    #[cfg_attr(target_arch = "wasm32", inline(never))]
    #[cfg_attr(not(target_arch = "wasm32"), inline)]
    pub fn with_erased_ptr(self, expected_type: TypeId, f: &mut dyn FnMut(*const ())) {
        read_signal_erased(
            self.runtime_id,
            self.tagged_index,
            self.generation,
            expected_type,
            Location::caller(),
            f,
        )
        .expect("reactive prop read on disposed or cyclic handle");
    }
}

pub(crate) type ErasedTaggedReader = fn(
    RuntimeId,
    TaggedSlotIndex,
    u32,
    TypeId,
    &'static Location<'static>,
    &mut dyn FnMut(*const ()),
) -> Result<(), ReactiveError>;

/// Invokes a tagged erased slot reader delivering `*const T` via callback and forwards `&T` to `f`.
///
/// # Safety
/// `read_fn` must only invoke its callback with a valid, aligned pointer to a live `T`
/// (verified against `TypeId::of::<T>()`).
#[inline(always)]
pub(crate) unsafe fn try_with_tagged_erased<T: 'static, R>(
    runtime_id: RuntimeId,
    tagged_index: TaggedSlotIndex,
    generation: u32,
    caller: &'static Location<'static>,
    read_fn: ErasedTaggedReader,
    f: impl FnOnce(&T) -> R,
) -> Result<R, ReactiveError> {
    let mut f = Some(f);
    let mut out: Option<R> = None;
    read_fn(
        runtime_id,
        tagged_index,
        generation,
        TypeId::of::<T>(),
        caller,
        &mut |ptr| {
            if let Some(func) = f.take() {
                // SAFETY: caller guarantees `ptr` points to a live `T`.
                out = Some(func(unsafe { &*ptr.cast::<T>() }));
            }
        },
    )?;
    out.ok_or(ReactiveError::Disposed)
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

/// Owner-qualified `Copy` unified read handle reading from `Signal<T>`, `LocalSignal<T>`,
/// `Memo<T>`, or `FieldSignal<T>`.
#[repr(C)]
pub struct ReadSignal<T: 'static> {
    pub(crate) tagged_index: TaggedSlotIndex,
    pub(crate) generation: u32,
    pub(crate) runtime_id: RuntimeId,
    pub(crate) _marker: PhantomData<fn() -> T>,
}

slot_handle_identity!(ReadSignal);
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
    /// Returns a type-erased read handle for zero-monomorphization prop dispatch.
    #[doc(hidden)]
    #[inline(always)]
    pub const fn erased(self) -> ErasedReadHandle {
        ErasedReadHandle::from_read_signal(self.runtime_id, self.tagged_index, self.generation)
    }

    /// Returns `true` if the underlying signal, memo, or field is still alive on its owning runtime.
    #[inline(always)]
    pub fn is_alive(self) -> bool {
        read_signal_is_alive(self.runtime_id, self.tagged_index, self.generation)
    }

    /// Returns `true` when this [`ReadSignal`] is backed by a [`Memo`].
    #[inline(always)]
    #[must_use]
    pub fn is_memo(self) -> bool {
        unpack_tagged(self.tagged_index.0).0 == READ_KIND_MEMO
    }

    /// Returns the monotonic write version of the underlying direct dependency (`Signal`,
    /// `LocalSignal`, `FieldSignal`), or `0` for [`Memo`]-backed reads or disposed slots.
    #[inline]
    #[must_use]
    pub fn direct_version(self) -> u64 {
        read_signal_direct_version(self.runtime_id, self.tagged_index, self.generation)
    }

    /// Tracks the underlying dependency and borrows `&T` inside `f`.
    #[track_caller]
    #[inline(always)]
    pub fn try_with<R>(self, f: impl FnOnce(&T) -> R) -> Result<R, ReactiveError> {
        // SAFETY: `read_signal_erased` verifies `TypeId::of::<T>()` before invoking the callback.
        unsafe {
            try_with_tagged_erased(
                self.runtime_id,
                self.tagged_index,
                self.generation,
                Location::caller(),
                read_signal_erased,
                f,
            )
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

slot_handle_identity!(WriteSignal);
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
    #[inline(always)]
    pub fn is_alive(self) -> bool {
        write_signal_is_alive(self.runtime_id, self.tagged_index, self.generation)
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
