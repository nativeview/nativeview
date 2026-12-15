//! Owner-qualified `CopyProp<T>` prop handle wrapping static, flat, local, memo, field, or
//! scope-owned derived closures.

use core::fmt;
use core::hash::{Hash, Hasher};
use core::marker::PhantomData;
use std::any::Any;
use std::rc::Rc;

use crate::ids::{
    pack_tagged, unpack_tagged, DerivedPropId, FieldId, MemoId, ReactiveError, RuntimeId,
};
use crate::memo::Memo;
use crate::runtime::{try_with_owned_runtime, with_pinned_runtime, DerivedPropSlot};
use crate::state_slab::FlatStateOwned;
use crate::store::FieldSignal;

use super::local::{LocalSignal, StoredValue};
use super::views::{
    fmt_display_with, ReadSignal, TaggedSlotIndex, READ_KIND_FIELD, READ_KIND_FLAT,
    READ_KIND_LOCAL, READ_KIND_MEMO,
};
use super::Signal;

const COPY_PROP_STORED: u8 = 0;
const COPY_PROP_LOCAL: u8 = 1;
const COPY_PROP_MEMO: u8 = 2;
const COPY_PROP_DERIVED: u8 = 3;
const COPY_PROP_FLAT: u8 = 4;
const COPY_PROP_FIELD: u8 = 5;

const COPY_PROP_TAG_SHIFT: u32 = 29;
const COPY_PROP_INDEX_MASK: u32 = (1u32 << COPY_PROP_TAG_SHIFT) - 1;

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

/// Owner-qualified `Copy` prop handle wrapping `StoredValue<T>`, `LocalSignal<T>`, `Memo<T>`,
/// `FieldSignal<T>`, `Signal<T>`, or a scope-owned derived closure `Fn() -> T`.
#[repr(C)]
pub struct CopyProp<T: 'static> {
    tagged_index: TaggedSlotIndex,
    generation: u32,
    runtime_id: RuntimeId,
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
        self.runtime_id == other.runtime_id
            && self.tagged_index == other.tagged_index
            && self.generation == other.generation
    }
}
impl<T: 'static> Eq for CopyProp<T> {}
impl<T: 'static> Hash for CopyProp<T> {
    #[inline(always)]
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.runtime_id.hash(state);
        self.tagged_index.0.hash(state);
        self.generation.hash(state);
    }
}
impl<T: 'static> fmt::Debug for CopyProp<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (k, idx) = unpack_copy_prop(self.tagged_index);
        write!(
            f,
            "CopyProp(k{k}:{idx}@{}#r{})",
            self.generation,
            self.runtime_id.get()
        )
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
            runtime_id: sv.runtime_id,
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
            runtime_id: sig.runtime_id,
            _marker: PhantomData,
        }
    }

    /// Wraps a [`Memo<T>`] into a [`CopyProp<T>`].
    #[inline]
    pub fn from_memo(memo: Memo<T>) -> Self {
        Self {
            tagged_index: pack_copy_prop(COPY_PROP_MEMO, memo.index),
            generation: memo.generation,
            runtime_id: memo.runtime_id,
            _marker: PhantomData,
        }
    }

    /// Zero-allocation conversion from any [`ReadSignal<T>`] (`Signal`, `LocalSignal`, `Memo`,
    /// or `FieldSignal`) directly into a `CopyProp<T>`.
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
            runtime_id: sig.runtime_id,
            _marker: PhantomData,
        }
    }

    /// Wraps a scope-owned derived closure `Fn() -> T` into a [`CopyProp<T>`].
    pub fn from_derived(f: impl Fn() -> T + 'static) -> Self {
        with_pinned_runtime(|rt| {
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
                runtime_id: rt.id,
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
                runtime_id: self.runtime_id,
                _marker: PhantomData,
            }
            .try_with(f),
            COPY_PROP_FLAT => ReadSignal::<T> {
                tagged_index: TaggedSlotIndex(pack_tagged(READ_KIND_FLAT, idx)),
                generation: self.generation,
                runtime_id: self.runtime_id,
                _marker: PhantomData,
            }
            .try_with(f),
            COPY_PROP_LOCAL => LocalSignal::<T> {
                index: idx,
                generation: self.generation,
                runtime_id: self.runtime_id,
                _marker: PhantomData,
            }
            .try_with(f),
            COPY_PROP_MEMO => {
                Memo::<T>::from_raw(MemoId::new(idx, self.generation), self.runtime_id).try_with(f)
            }
            COPY_PROP_FIELD => {
                FieldSignal::<T>::from_raw(FieldId::new(idx, self.generation), self.runtime_id)
                    .try_with(f)
            }
            COPY_PROP_DERIVED => {
                let func: Rc<dyn Fn() -> T> = try_with_owned_runtime(self.runtime_id, |rt| {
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
