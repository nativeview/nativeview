//! Fine-grained reactive stores (`ReactiveStore`, `FieldSignal<F>`, and `ReadSignal::select_eq`).
//!
//! Eliminates monolithic broadcast over-notification by giving each struct field its own
//! `Trigger` and 8-byte `Copy` [`FieldSignal<F>`] handle implementing `fmt::Display` and
//! convertible into [`ReadSignal<F>`].

use core::fmt;
use core::hash::{Hash, Hasher};
use core::marker::PhantomData;
use std::any::Any;
use std::rc::Rc;

use crate::ids::{FieldId, ReactiveError, RuntimeId, ScopeId};
use crate::memo::Memo;
use crate::runtime::{try_with_owned_runtime, with_pinned_runtime};
use crate::signal::{LocalSignal, ReadSignal, Trigger};

/// Marker trait for fine-grained reactive store structs whose fields live in per-field flat
/// `StateSlab` slots (or `#[ephemeral]` `LocalSignal`s) with per-field [`Trigger`]s.
pub trait ReactiveStore: Sized + 'static {
    /// Returns the owning [`ScopeId`] of this store instance.
    fn store_scope(&self) -> ScopeId;
}

type FieldVisitFn<F> = Box<dyn Fn(&mut dyn FnMut(&F))>;

struct TypedFieldReader<F: 'static> {
    read: FieldVisitFn<F>,
}

pub(crate) struct FieldEntry {
    pub(crate) generation: u32,
    pub(crate) live: bool,
    pub(crate) owner_scope: ScopeId,
    pub(crate) trigger: Trigger,
    pub(crate) reader: Option<Rc<dyn Any>>,
}

/// Owner-qualified `Copy` reactive field handle bound to a single per-field [`Trigger`].
#[repr(C)]
pub struct FieldSignal<F: 'static> {
    pub(crate) index: u32,
    pub(crate) generation: u32,
    pub(crate) runtime_id: RuntimeId,
    _marker: PhantomData<fn() -> F>,
}

impl<F: 'static> Clone for FieldSignal<F> {
    #[inline(always)]
    fn clone(&self) -> Self {
        *self
    }
}
impl<F: 'static> Copy for FieldSignal<F> {}
impl<F: 'static> PartialEq for FieldSignal<F> {
    #[inline(always)]
    fn eq(&self, other: &Self) -> bool {
        self.runtime_id == other.runtime_id
            && self.index == other.index
            && self.generation == other.generation
    }
}
impl<F: 'static> Eq for FieldSignal<F> {}
impl<F: 'static> Hash for FieldSignal<F> {
    #[inline(always)]
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.runtime_id.hash(state);
        self.index.hash(state);
        self.generation.hash(state);
    }
}
impl<F: 'static> fmt::Debug for FieldSignal<F> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "FieldSignal({}@{}#r{})",
            self.index,
            self.generation,
            self.runtime_id.get()
        )
    }
}

impl<F: 'static> FieldSignal<F> {
    #[inline(always)]
    pub(crate) const fn from_raw(id: FieldId, runtime_id: RuntimeId) -> Self {
        Self {
            index: id.index,
            generation: id.generation,
            runtime_id,
            _marker: PhantomData,
        }
    }

    /// Creates a [`FieldSignal<F>`] backed by `trigger` and a visitor closure `with_field` that
    /// borrows `&F` without cloning.
    pub fn new_with(
        trigger: Trigger,
        with_field: impl Fn(&mut dyn FnMut(&F)) + 'static,
    ) -> Self {
        let scope = crate::scope::current_scope_id();
        Self::new_in_scope(scope, trigger, with_field)
    }

    /// Creates a [`FieldSignal<F>`] anchored to an explicit `scope`.
    pub fn new_in_scope(
        scope: ScopeId,
        trigger: Trigger,
        with_field: impl Fn(&mut dyn FnMut(&F)) + 'static,
    ) -> Self {
        with_pinned_runtime(|rt| {
            let mut core = rt.core.borrow_mut();
            assert!(
                core.scopes.is_alive(scope),
                "cannot create FieldSignal on disposed scope"
            );
            let reader: Rc<TypedFieldReader<F>> = Rc::new(TypedFieldReader {
                read: Box::new(with_field),
            });
            let erased: Rc<dyn Any> = reader;
            let id = if let Some(idx) = core.free_fields.pop_front() {
                let e = &mut core.fields[idx as usize];
                let generation = e.generation;
                e.live = true;
                e.owner_scope = scope;
                e.trigger = trigger;
                e.reader = Some(erased);
                FieldId::new(idx, generation)
            } else {
                let idx = u32::try_from(core.fields.len()).expect("FieldSignal limit exceeded");
                core.fields.push(FieldEntry {
                    generation: 1,
                    live: true,
                    owner_scope: scope,
                    trigger,
                    reader: Some(erased),
                });
                FieldId::new(idx, 1)
            };
            core.scopes.records[scope.index as usize]
                .owned_fields
                .push(id);
            Self::from_raw(id, rt.id)
        })
    }

    /// Convenience constructor projecting a field `&F` out of a [`LocalSignal<S>`] gated by its
    /// dedicated per-field [`Trigger`] (reads `source` untracked and tracks only `field_trigger`!).
    pub fn project_local<S: 'static>(
        source: LocalSignal<S>,
        field_trigger: Trigger,
        project: impl Fn(&S) -> &F + 'static,
    ) -> Self {
        Self::new_with(field_trigger, move |visit| {
            let _ = source.try_with_untracked(|s| {
                let field_ref = project(s);
                visit(field_ref);
            });
        })
    }

    /// Returns `true` if this field handle and its trigger are still alive on its owning runtime.
    #[inline]
    pub fn is_alive(self) -> bool {
        try_with_owned_runtime(self.runtime_id, |rt| {
            let core = rt.core.borrow();
            core.fields
                .get(self.index as usize)
                .is_some_and(|e| e.live && e.generation == self.generation && e.trigger.is_alive())
        })
        .unwrap_or(false)
    }

    /// Tracks the field's dedicated [`Trigger`] and borrows `&F` inside `f` (zero clone!).
    #[track_caller]
    pub fn try_with<R>(self, f: impl FnOnce(&F) -> R) -> Result<R, ReactiveError> {
        let (trigger, reader) = try_with_owned_runtime(self.runtime_id, |rt| {
            let core = rt.core.borrow();
            let entry = core
                .fields
                .get(self.index as usize)
                .filter(|e| e.live && e.generation == self.generation)
                .ok_or(ReactiveError::Disposed)?;
            let any = entry.reader.as_ref().ok_or(ReactiveError::Disposed)?;
            let typed = Rc::clone(any)
                .downcast::<TypedFieldReader<F>>()
                .map_err(|_| ReactiveError::TypeMismatch)?;
            Ok((entry.trigger, typed))
        })??;
        trigger.track();
        let mut f_opt = Some(f);
        let mut out: Option<R> = None;
        (reader.read)(&mut |val| {
            if let Some(func) = f_opt.take() {
                out = Some(func(val));
            }
        });
        out.ok_or(ReactiveError::Disposed)
    }

    /// Tracks the field's trigger and borrows `&F` inside `f`, panicking if disposed.
    #[track_caller]
    #[inline]
    pub fn with<R>(self, f: impl FnOnce(&F) -> R) -> R {
        self.try_with(f)
            .expect("FieldSignal::with on disposed field")
    }

    /// Tracks the field's trigger and returns a cloned `F`, panicking if disposed.
    #[track_caller]
    #[inline]
    pub fn get(self) -> F
    where
        F: Clone,
    {
        self.with(Clone::clone)
    }

    /// Fallible variant of [`Self::get`] returning `Err(ReactiveError)` if disposed.
    #[track_caller]
    #[inline]
    pub fn try_read(self) -> Result<F, ReactiveError>
    where
        F: Clone,
    {
        self.try_with(Clone::clone)
    }

    /// Reads and clones the field value without subscribing the active observer.
    #[inline]
    pub fn peek(self) -> F
    where
        F: Clone,
    {
        crate::effect::untrack(|| self.get())
    }

    /// Erases this field signal into a [`ReadSignal<F>`].
    #[inline]
    pub fn read_only(self) -> ReadSignal<F> {
        ReadSignal::from(self)
    }
}

impl<F: fmt::Display + 'static> fmt::Display for FieldSignal<F> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut res = Ok(());
        let _ = self.try_with(|v: &F| {
            res = fmt::Display::fmt(v, f);
        });
        res
    }
}

impl<T: 'static> ReadSignal<T> {
    /// Projects `self` through `selector` into a Push-Pull [`Memo<F>`] that only notifies
    /// downstream observers when the projected value changes by `PartialEq`.
    pub fn select_eq<F: PartialEq + 'static>(
        self,
        selector: impl Fn(&T) -> F + 'static,
    ) -> Memo<F> {
        Memo::new(move || self.with(|v| selector(v)))
    }
}

const _: () = {
    assert!(size_of::<FieldSignal<i32>>() == 16);
    assert!(size_of::<Option<FieldSignal<i32>>>() == 16);
};
