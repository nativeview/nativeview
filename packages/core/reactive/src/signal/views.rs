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

/// 8-byte `Copy` unified read handle reading from `Signal<T>`, `LocalSignal<T>`, `Memo<T>`,
/// or `FieldSignal<T>`.
#[repr(C)]
pub struct ReadSignal<T: 'static> {
    pub(crate) tagged_index: u32,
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
        let (kind, idx) = unpack_tagged(self.tagged_index);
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
            tagged_index: pack_tagged(READ_KIND_MEMO, memo.index),
            generation: memo.generation,
            _marker: PhantomData,
        }
    }
}

impl<T: 'static> From<FieldSignal<T>> for ReadSignal<T> {
    #[inline]
    fn from(field: FieldSignal<T>) -> Self {
        ReadSignal {
            tagged_index: pack_tagged(READ_KIND_FIELD, field.index),
            generation: field.generation,
            _marker: PhantomData,
        }
    }
}

impl<T: 'static> ReadSignal<T> {
    #[inline]
    pub fn is_alive(self) -> bool {
        let (kind, idx) = unpack_tagged(self.tagged_index);
        match kind {
            READ_KIND_FLAT => try_with_runtime(|rt| {
                rt.core
                    .borrow()
                    .state_slab
                    .is_alive(SlotId::new(idx, self.generation))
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

    #[track_caller]
    #[inline]
    pub fn try_with<R>(self, f: impl FnOnce(&T) -> R) -> Result<R, ReactiveError> {
        let caller = Location::caller();
        let (kind, idx) = unpack_tagged(self.tagged_index);
        match kind {
            READ_KIND_FLAT => try_with_runtime(|rt| {
                let id = SlotId::new(idx, self.generation);
                if !rt.core.borrow().state_slab.is_alive(id) {
                    return Err(ReactiveError::Disposed);
                }
                rt.maybe_track_read(DepId::Flat(id), caller);
                let val = rt
                    .core
                    .borrow()
                    .state_slab
                    .try_materialize::<T>(id)
                    .ok_or(ReactiveError::TypeMismatch)?;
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

    #[track_caller]
    #[inline]
    pub fn with<R>(self, f: impl FnOnce(&T) -> R) -> R {
        self.try_with(f)
            .expect("ReadSignal::with on disposed handle")
    }

    #[track_caller]
    #[inline]
    pub fn get(self) -> T
    where
        T: Clone,
    {
        self.with(Clone::clone)
    }

    #[track_caller]
    #[inline]
    pub fn try_read(self) -> Result<T, ReactiveError>
    where
        T: Clone,
    {
        self.try_with(Clone::clone)
    }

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
        let mut res = Ok(());
        let _ = self.try_with(|v: &T| {
            res = fmt::Display::fmt(v, f);
        });
        res
    }
}

/// 8-byte `Copy` unified write handle writing to `Signal<T>` or `LocalSignal<T>`.
#[repr(C)]
pub struct WriteSignal<T: 'static> {
    pub(crate) tagged_index: u32,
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
        let (kind, idx) = unpack_tagged(self.tagged_index);
        write!(f, "WriteSignal(k{kind}:{idx}@{})", self.generation)
    }
}

impl<T: 'static> WriteSignal<T> {
    #[inline]
    pub fn is_alive(self) -> bool {
        let (kind, idx) = unpack_tagged(self.tagged_index);
        match kind {
            WRITE_KIND_FLAT => try_with_runtime(|rt| {
                rt.core
                    .borrow()
                    .state_slab
                    .is_alive(SlotId::new(idx, self.generation))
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

    #[inline]
    pub fn set(self, next: T) {
        let _ = self.try_set(next);
    }

    pub fn try_set(self, next: T) -> Result<(), ReactiveError> {
        let (kind, idx) = unpack_tagged(self.tagged_index);
        match kind {
            WRITE_KIND_FLAT => try_with_runtime(|rt| {
                let id = SlotId::new(idx, self.generation);
                let changed = {
                    let mut core = rt.core.borrow_mut();
                    match core.state_slab.try_write_erased(id, next) {
                        Ok(changed) => {
                            if changed {
                                core.push_dirty_from_dep(DepId::Flat(id));
                            }
                            changed
                        }
                        Err(val) => {
                            drop(val);
                            return Err(ReactiveError::Disposed);
                        }
                    }
                };
                if changed {
                    rt.maybe_auto_flush();
                }
                Ok(())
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
}

/// 8-byte `Copy` prop handle wrapping `StoredValue<T>`, `LocalSignal<T>`, `Memo<T>`, or a
/// scope-owned derived closure `Fn() -> T`.
#[repr(C)]
pub struct CopyProp<T: 'static> {
    tagged_index: u32,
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
        let (k, idx) = unpack_tagged(self.tagged_index);
        write!(f, "CopyProp(k{k}:{idx}@{})", self.generation)
    }
}

impl<T: 'static> CopyProp<T> {
    #[inline]
    pub fn from_static(value: T) -> Self {
        let sv = StoredValue::new(value);
        Self {
            tagged_index: pack_tagged(COPY_PROP_STORED, sv.index),
            generation: sv.generation,
            _marker: PhantomData,
        }
    }

    #[inline]
    pub fn from_local(sig: LocalSignal<T>) -> Self {
        Self {
            tagged_index: pack_tagged(COPY_PROP_LOCAL, sig.index),
            generation: sig.generation,
            _marker: PhantomData,
        }
    }

    #[inline]
    pub fn from_memo(memo: Memo<T>) -> Self {
        Self {
            tagged_index: pack_tagged(COPY_PROP_MEMO, memo.index),
            generation: memo.generation,
            _marker: PhantomData,
        }
    }

    #[inline]
    pub fn from_read_signal(sig: ReadSignal<T>) -> Self
    where
        T: Clone,
    {
        let (kind, idx) = unpack_tagged(sig.tagged_index);
        match kind {
            READ_KIND_LOCAL => Self {
                tagged_index: pack_tagged(COPY_PROP_LOCAL, idx),
                generation: sig.generation,
                _marker: PhantomData,
            },
            READ_KIND_MEMO => Self {
                tagged_index: pack_tagged(COPY_PROP_MEMO, idx),
                generation: sig.generation,
                _marker: PhantomData,
            },
            _ => Self::from_derived(move || sig.get()),
        }
    }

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
            core.scopes.nodes[scope.index as usize]
                .owned_derived_props
                .push(id);
            Self {
                tagged_index: pack_tagged(COPY_PROP_DERIVED, id.index),
                generation: id.generation,
                _marker: PhantomData,
            }
        })
    }

    #[track_caller]
    #[inline]
    pub fn try_with<R>(self, f: impl FnOnce(&T) -> R) -> Result<R, ReactiveError> {
        let (kind, idx) = unpack_tagged(self.tagged_index);
        match kind {
            COPY_PROP_STORED => StoredValue::<T> {
                index: idx,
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

    #[track_caller]
    #[inline]
    pub fn with<R>(self, f: impl FnOnce(&T) -> R) -> R {
        self.try_with(f).expect("CopyProp::with on disposed handle")
    }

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
        let mut res = Ok(());
        let _ = self.try_with(|v: &T| {
            res = fmt::Display::fmt(v, f);
        });
        res
    }
}
