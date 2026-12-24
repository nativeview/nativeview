//! Compile-time proc-macro support helpers for `view!` string interpolation, `for ... key ...`
//! sources/keys, and `#[component]` typestate builders.

use core::fmt;
use core::hash::Hash;
use core::ops::{Range, RangeInclusive};
use std::borrow::ToOwned;
use std::rc::Rc;

use nativeview_reactive::{
    CopyProp, FieldSignal, FlatStateOwned, LocalSignal, Memo, ReadSignal, SharedAtomHandle,
    SharedSignalHandle, Signal,
};

use super::Prop;

/// Typestate marker for an unset required prop on a `#[component]` builder.
pub struct Unset;

/// Typestate wrapper for a set required prop on a `#[component]` builder.
pub struct Set<T>(pub T);

/// Reactive handle whose inner `Value` can be read with tracking so `view!` string interpolation
/// supports arbitrary format specifiers (`{h}`, `{h:?}`, `{h:x}`, `{h:.2}`, `{h:.prec$}`, etc.)
/// across every `nativeview-reactive` handle type.
pub trait ReactiveHandle: Clone + 'static {
    /// Underlying value type held by this reactive handle.
    type Value: ?Sized;

    /// Tracks the reactive dependency and passes `&Self::Value` to `f`.
    fn with_tracked<R>(&self, f: impl FnOnce(&Self::Value) -> R) -> R;

    /// Fallible variant returning `None` if the underlying reactive slot was disposed.
    #[inline]
    fn try_with_tracked<R>(&self, f: impl FnOnce(&Self::Value) -> R) -> Option<R> {
        Some(self.with_tracked(f))
    }
}

impl<T: FlatStateOwned> ReactiveHandle for Signal<T> {
    type Value = T;

    #[inline]
    fn with_tracked<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        self.try_with(f)
            .expect("ReactiveHandle::with_tracked on disposed Signal")
    }

    #[inline]
    fn try_with_tracked<R>(&self, f: impl FnOnce(&T) -> R) -> Option<R> {
        self.try_with(f).ok()
    }
}

impl<T: 'static> ReactiveHandle for LocalSignal<T> {
    type Value = T;

    #[inline]
    fn with_tracked<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        self.with(f)
    }

    #[inline]
    fn try_with_tracked<R>(&self, f: impl FnOnce(&T) -> R) -> Option<R> {
        self.try_with(f).ok()
    }
}

impl<T: 'static> ReactiveHandle for ReadSignal<T> {
    type Value = T;

    #[inline]
    fn with_tracked<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        self.with(f)
    }

    #[inline]
    fn try_with_tracked<R>(&self, f: impl FnOnce(&T) -> R) -> Option<R> {
        self.try_with(f).ok()
    }
}

impl<T: 'static> ReactiveHandle for Memo<T> {
    type Value = T;

    #[inline]
    fn with_tracked<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        self.with(f)
    }

    #[inline]
    fn try_with_tracked<R>(&self, f: impl FnOnce(&T) -> R) -> Option<R> {
        self.try_with(f).ok()
    }
}

impl<T: 'static> ReactiveHandle for FieldSignal<T> {
    type Value = T;

    #[inline]
    fn with_tracked<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        self.with(f)
    }

    #[inline]
    fn try_with_tracked<R>(&self, f: impl FnOnce(&T) -> R) -> Option<R> {
        self.try_with(f).ok()
    }
}

impl<T: 'static> ReactiveHandle for CopyProp<T> {
    type Value = T;

    #[inline]
    fn with_tracked<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        self.with(f)
    }

    #[inline]
    fn try_with_tracked<R>(&self, f: impl FnOnce(&T) -> R) -> Option<R> {
        self.try_with(f).ok()
    }
}

impl<T: Send + Sync + 'static> ReactiveHandle for SharedAtomHandle<T> {
    type Value = T;

    #[inline]
    fn with_tracked<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        self.with(f)
    }
}

impl<T: Clone + Send + Sync + 'static> ReactiveHandle for SharedSignalHandle<T> {
    type Value = T;

    #[inline]
    fn with_tracked<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        self.with(f)
    }
}

/// Extracts an owned [`ReactiveHandle`] from a handle value or reference (`H`, `&H`, `&mut H`,
/// `&&H`) so `"{sig_ref}"` upgrades reactively alongside `"{sig}"`.
pub trait AsReactiveHandle {
    /// Owned [`ReactiveHandle`] type extracted from `self`.
    type Handle: ReactiveHandle;

    /// Clones the underlying reactive handle.
    fn clone_reactive_handle(&self) -> Self::Handle;
}

macro_rules! impl_as_reactive_handle {
    ($($ty:ident [$($bounds:tt)+]),+ $(,)?) => {
        $(
            impl<T: $($bounds)+> AsReactiveHandle for $ty<T> {
                type Handle = $ty<T>;
                #[inline]
                fn clone_reactive_handle(&self) -> Self::Handle {
                    self.clone()
                }
            }
            impl<T: $($bounds)+> AsReactiveHandle for &$ty<T> {
                type Handle = $ty<T>;
                #[inline]
                fn clone_reactive_handle(&self) -> Self::Handle {
                    (*self).clone()
                }
            }
            impl<T: $($bounds)+> AsReactiveHandle for &mut $ty<T> {
                type Handle = $ty<T>;
                #[inline]
                fn clone_reactive_handle(&self) -> Self::Handle {
                    (**self).clone()
                }
            }
            impl<T: $($bounds)+> AsReactiveHandle for &&$ty<T> {
                type Handle = $ty<T>;
                #[inline]
                fn clone_reactive_handle(&self) -> Self::Handle {
                    (**self).clone()
                }
            }
        )+
    };
}

impl_as_reactive_handle!(
    Signal [FlatStateOwned],
    LocalSignal ['static],
    ReadSignal ['static],
    Memo ['static],
    FieldSignal ['static],
    CopyProp ['static],
    SharedAtomHandle [Send + Sync + 'static],
    SharedSignalHandle [Clone + Send + Sync + 'static],
);

/// Captured reactive interpolation slot formatted inside the reactive `TextProp` closure by
/// reading `&H::Value` with tracking.
#[derive(Clone)]
pub struct ReactiveSlot<H, F>(H, F);

impl<H, F> fmt::Display for ReactiveSlot<H, F>
where
    H: ReactiveHandle,
    F: Fn(&H::Value, &mut fmt::Formatter<'_>) -> fmt::Result,
{
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut res = Ok(());
        let _ = self.0.try_with_tracked(|v| {
            res = (self.1)(v, f);
        });
        res
    }
}

/// Captured non-reactive interpolation slot formatted eagerly at mount (borrowing `&T`, never
/// moving a local `String` or non-`'static` `&str`, and cheaply `Clone` for `ChildrenFn`).
#[derive(Clone)]
pub struct EagerSlot(Rc<str>);

impl fmt::Display for EagerSlot {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

struct FmtOnce<'a, T: ?Sized, F>(&'a T, F);

impl<T: ?Sized, F: Fn(&T, &mut fmt::Formatter<'_>) -> fmt::Result> fmt::Display
    for FmtOnce<'_, T, F>
{
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        (self.1)(self.0, f)
    }
}

/// Autoref specialization carrier distinguishing reactive handles & handle refs (inherent method)
/// from plain local values ([`EagerInterpCapture`] trait fallback).
pub struct InterpWrap<'a, T: ?Sized>(pub &'a T);

impl<T: AsReactiveHandle> InterpWrap<'_, T> {
    /// Captures a reactive handle slot paired with its formatter function.
    #[inline]
    pub fn capture_slot<F>(&self, fmt_fn: F) -> (bool, ReactiveSlot<T::Handle, F>)
    where
        F: Fn(&<T::Handle as ReactiveHandle>::Value, &mut fmt::Formatter<'_>) -> fmt::Result
            + 'static,
    {
        (true, ReactiveSlot(self.0.clone_reactive_handle(), fmt_fn))
    }
}

/// Low-priority fallback trait formatting plain non-reactive values eagerly at mount.
pub trait EagerInterpCapture<T: ?Sized> {
    /// Eagerly formats a plain value into an [`EagerSlot`].
    fn capture_slot<F>(&self, fmt_fn: F) -> (bool, EagerSlot)
    where
        F: Fn(&T, &mut fmt::Formatter<'_>) -> fmt::Result;
}

impl<T: ?Sized> EagerInterpCapture<T> for InterpWrap<'_, T> {
    #[inline]
    fn capture_slot<F>(&self, fmt_fn: F) -> (bool, EagerSlot)
    where
        F: Fn(&T, &mut fmt::Formatter<'_>) -> fmt::Result,
    {
        let mut s = String::new();
        let _ = fmt::write(&mut s, format_args!("{}", FmtOnce(self.0, fmt_fn)));
        (false, EagerSlot(Rc::from(s)))
    }
}

/// Converts a `for ... key ...` source expression (`Vec<T>`, `&[T]`, `[T; N]`, `Range<T>`,
/// `RangeInclusive<T>`, or any reactive `Vec<T>` handle) into either `Vec<T>` or a direct
/// [`Prop<Vec<T>>`] (specializing static collections to `Prop::Static` with zero effect overhead).
pub trait IntoForVec<T: 'static>: Sized {
    /// Converts `self` into an owned `Vec<T>` for list iteration.
    fn into_for_vec(self) -> Vec<T>;

    /// Converts `self` into a static or reactive [`Prop<Vec<T>>`].
    #[inline]
    fn into_for_prop(self) -> Prop<Vec<T>> {
        Prop::Static(self.into_for_vec())
    }
}

impl<T: 'static> IntoForVec<T> for Vec<T> {
    #[inline]
    fn into_for_vec(self) -> Vec<T> {
        self
    }
}

impl<T: Clone + 'static> IntoForVec<T> for &Vec<T> {
    #[inline]
    fn into_for_vec(self) -> Vec<T> {
        self.clone()
    }
}

impl<T: Clone + 'static> IntoForVec<T> for &[T] {
    #[inline]
    fn into_for_vec(self) -> Vec<T> {
        self.to_vec()
    }
}

impl<T: 'static, const N: usize> IntoForVec<T> for [T; N] {
    #[inline]
    fn into_for_vec(self) -> Vec<T> {
        self.into_iter().collect()
    }
}

impl<T: 'static> IntoForVec<T> for Range<T>
where
    Range<T>: Iterator<Item = T>,
{
    #[inline]
    fn into_for_vec(self) -> Vec<T> {
        self.collect()
    }
}

impl<T: 'static> IntoForVec<T> for RangeInclusive<T>
where
    RangeInclusive<T>: Iterator<Item = T>,
{
    #[inline]
    fn into_for_vec(self) -> Vec<T> {
        self.collect()
    }
}

impl<T: FlatStateOwned> IntoForVec<T> for Signal<Vec<T>> {
    #[inline]
    fn into_for_vec(self) -> Vec<T> {
        self.get()
    }

    #[inline]
    fn into_for_prop(self) -> Prop<Vec<T>> {
        Prop::Signal(self.read_only())
    }
}

impl<T: FlatStateOwned> IntoForVec<T> for &Signal<Vec<T>> {
    #[inline]
    fn into_for_vec(self) -> Vec<T> {
        self.get()
    }

    #[inline]
    fn into_for_prop(self) -> Prop<Vec<T>> {
        Prop::Signal(self.read_only())
    }
}

impl<T: Clone + 'static> IntoForVec<T> for LocalSignal<Vec<T>> {
    #[inline]
    fn into_for_vec(self) -> Vec<T> {
        self.get()
    }

    #[inline]
    fn into_for_prop(self) -> Prop<Vec<T>> {
        Prop::Signal(self.read_only())
    }
}

impl<T: Clone + 'static> IntoForVec<T> for &LocalSignal<Vec<T>> {
    #[inline]
    fn into_for_vec(self) -> Vec<T> {
        self.get()
    }

    #[inline]
    fn into_for_prop(self) -> Prop<Vec<T>> {
        Prop::Signal(self.read_only())
    }
}

impl<T: Clone + 'static> IntoForVec<T> for ReadSignal<Vec<T>> {
    #[inline]
    fn into_for_vec(self) -> Vec<T> {
        self.get()
    }

    #[inline]
    fn into_for_prop(self) -> Prop<Vec<T>> {
        Prop::Signal(self)
    }
}

impl<T: Clone + 'static> IntoForVec<T> for &ReadSignal<Vec<T>> {
    #[inline]
    fn into_for_vec(self) -> Vec<T> {
        self.get()
    }

    #[inline]
    fn into_for_prop(self) -> Prop<Vec<T>> {
        Prop::Signal(*self)
    }
}

impl<T: Clone + 'static> IntoForVec<T> for Memo<Vec<T>> {
    #[inline]
    fn into_for_vec(self) -> Vec<T> {
        self.get()
    }

    #[inline]
    fn into_for_prop(self) -> Prop<Vec<T>> {
        Prop::Signal(self.read_only())
    }
}

impl<T: Clone + 'static> IntoForVec<T> for &Memo<Vec<T>> {
    #[inline]
    fn into_for_vec(self) -> Vec<T> {
        self.get()
    }

    #[inline]
    fn into_for_prop(self) -> Prop<Vec<T>> {
        Prop::Signal((*self).read_only())
    }
}

impl<T: Clone + 'static> IntoForVec<T> for FieldSignal<Vec<T>> {
    #[inline]
    fn into_for_vec(self) -> Vec<T> {
        self.get()
    }

    #[inline]
    fn into_for_prop(self) -> Prop<Vec<T>> {
        Prop::Signal(self.read_only())
    }
}

impl<T: Clone + 'static> IntoForVec<T> for &FieldSignal<Vec<T>> {
    #[inline]
    fn into_for_vec(self) -> Vec<T> {
        self.get()
    }

    #[inline]
    fn into_for_prop(self) -> Prop<Vec<T>> {
        Prop::Signal(self.read_only())
    }
}

impl<T: Clone + 'static> IntoForVec<T> for CopyProp<Vec<T>> {
    #[inline]
    fn into_for_vec(self) -> Vec<T> {
        self.get()
    }

    #[inline]
    fn into_for_prop(self) -> Prop<Vec<T>> {
        Prop::Derived(Box::new(move || self.get()))
    }
}

impl<T: Clone + 'static> IntoForVec<T> for &CopyProp<Vec<T>> {
    #[inline]
    fn into_for_vec(self) -> Vec<T> {
        self.get()
    }

    #[inline]
    fn into_for_prop(self) -> Prop<Vec<T>> {
        let copy = *self;
        Prop::Derived(Box::new(move || copy.get()))
    }
}

impl<T: Clone + Send + Sync + 'static> IntoForVec<T> for SharedAtomHandle<Vec<T>> {
    #[inline]
    fn into_for_vec(self) -> Vec<T> {
        self.get()
    }

    #[inline]
    fn into_for_prop(self) -> Prop<Vec<T>> {
        Prop::Derived(Box::new(move || self.get()))
    }
}

impl<T: Clone + Send + Sync + 'static> IntoForVec<T> for &SharedAtomHandle<Vec<T>> {
    #[inline]
    fn into_for_vec(self) -> Vec<T> {
        self.get()
    }

    #[inline]
    fn into_for_prop(self) -> Prop<Vec<T>> {
        let handle = *self;
        Prop::Derived(Box::new(move || handle.get()))
    }
}

impl<T: Clone + Send + Sync + 'static> IntoForVec<T> for SharedSignalHandle<Vec<T>> {
    #[inline]
    fn into_for_vec(self) -> Vec<T> {
        self.get()
    }

    #[inline]
    fn into_for_prop(self) -> Prop<Vec<T>> {
        Prop::Derived(Box::new(move || self.get()))
    }
}

impl<T: Clone + Send + Sync + 'static> IntoForVec<T> for &SharedSignalHandle<Vec<T>> {
    #[inline]
    fn into_for_vec(self) -> Vec<T> {
        self.get()
    }

    #[inline]
    fn into_for_prop(self) -> Prop<Vec<T>> {
        let handle = self.clone();
        Prop::Derived(Box::new(move || handle.get()))
    }
}

impl<T: Clone + 'static> IntoForVec<T> for Prop<Vec<T>> {
    #[inline]
    fn into_for_vec(self) -> Vec<T> {
        self.get()
    }

    #[inline]
    fn into_for_prop(self) -> Prop<Vec<T>> {
        self
    }
}

/// Autoref carrier allowing `for i in 0..5 key i` (borrowed `&i32`) and `for item in items key item.id`
/// (owned `u32`) to both produce an owned `'static` key cleanly.
pub struct ForKeyWrap<T>(pub T);

impl<K: ?Sized + ToOwned> ForKeyWrap<&K>
where
    K::Owned: Eq + Hash + Clone + 'static,
{
    /// Converts a borrowed key into its owned `'static` form via `ToOwned`.
    #[inline]
    pub fn into_for_key(self) -> K::Owned {
        self.0.to_owned()
    }
}

/// Low-priority fallback trait passing already-owned `'static` keys through with zero clones.
pub trait OwnedForKey {
    /// Owned `'static` key type produced by [`Self::into_for_key`].
    type Key: Eq + Hash + Clone + 'static;

    /// Returns the owned key value.
    fn into_for_key(self) -> Self::Key;
}

impl<K: Eq + Hash + Clone + 'static> OwnedForKey for ForKeyWrap<K> {
    type Key = K;

    #[inline]
    fn into_for_key(self) -> K {
        self.0
    }
}
