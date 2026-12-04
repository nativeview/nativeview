//! Compile-time proc-macro support helpers for `view!` string interpolation, `for ... key ...`
//! sources, and `#[component]` typestate builders.

use core::fmt;
use core::ops::Range;

use nativeview_reactive::{
    CopyProp, FieldSignal, FlatStateOwned, LocalSignal, Memo, ReadSignal, SharedAtomHandle,
    SharedSignalHandle, Signal,
};

/// Typestate marker for an unset required prop on a `#[component]` builder.
pub struct Unset;

/// Typestate wrapper for a set required prop on a `#[component]` builder.
pub struct Set<T>(pub T);

/// Marker trait for `Clone + 'static` reactive handles whose `Display` impl subscribes the active
/// reactive observer (so `"{handle}"` in `view!` upgrades automatically to a reactive `TextProp`).
pub trait ReactiveHandle: Clone + 'static {}

impl<T: FlatStateOwned> ReactiveHandle for Signal<T> {}
impl<T: 'static> ReactiveHandle for LocalSignal<T> {}
impl<T: 'static> ReactiveHandle for ReadSignal<T> {}
impl<T: 'static> ReactiveHandle for Memo<T> {}
impl<T: 'static> ReactiveHandle for FieldSignal<T> {}
impl<T: 'static> ReactiveHandle for CopyProp<T> {}
impl<T: Send + Sync + 'static> ReactiveHandle for SharedAtomHandle<T> {}
impl<T: Clone + Send + Sync + 'static> ReactiveHandle for SharedSignalHandle<T> {}

/// Captured reactive interpolation slot formatted inside the reactive `TextProp` closure.
pub struct ReactiveSlot<T, F>(T, F);

impl<T, F: Fn(&T, &mut fmt::Formatter<'_>) -> fmt::Result> fmt::Display for ReactiveSlot<T, F> {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        (self.1)(&self.0, f)
    }
}

/// Captured non-reactive interpolation slot formatted eagerly at mount (borrowing `&T`, never
/// moving a local `String` or non-`'static` `&str`).
pub struct EagerSlot(String);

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

/// Autoref specialization carrier distinguishing reactive handles (inherent method) from plain
/// local values ([`EagerInterpCapture`] trait fallback).
pub struct InterpWrap<'a, T: ?Sized>(pub &'a T);

impl<T: ReactiveHandle> InterpWrap<'_, T> {
    #[inline]
    pub fn capture_slot<F>(&self, fmt_fn: F) -> (bool, ReactiveSlot<T, F>)
    where
        F: Fn(&T, &mut fmt::Formatter<'_>) -> fmt::Result + 'static,
    {
        (true, ReactiveSlot(self.0.clone(), fmt_fn))
    }
}

/// Low-priority fallback trait formatting plain non-reactive values eagerly at mount.
pub trait EagerInterpCapture<T: ?Sized> {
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
        (false, EagerSlot(s))
    }
}

/// Converts a `for ... key ...` source expression (`Vec<T>`, reactive `Vec<T>` handle, `Range<T>`,
/// or `&'static [T]`) into `Vec<T>` inside a reactive `For` closure.
pub trait IntoForVec<T: 'static> {
    fn into_for_vec(self) -> Vec<T>;
}

impl<T: 'static> IntoForVec<T> for Vec<T> {
    #[inline]
    fn into_for_vec(self) -> Vec<T> {
        self
    }
}

impl<T: FlatStateOwned> IntoForVec<T> for Signal<Vec<T>> {
    #[inline]
    fn into_for_vec(self) -> Vec<T> {
        self.get()
    }
}

impl<T: Clone + 'static> IntoForVec<T> for LocalSignal<Vec<T>> {
    #[inline]
    fn into_for_vec(self) -> Vec<T> {
        self.get()
    }
}

impl<T: Clone + 'static> IntoForVec<T> for ReadSignal<Vec<T>> {
    #[inline]
    fn into_for_vec(self) -> Vec<T> {
        self.get()
    }
}

impl<T: Clone + 'static> IntoForVec<T> for Memo<Vec<T>> {
    #[inline]
    fn into_for_vec(self) -> Vec<T> {
        self.get()
    }
}

impl<T: Clone + 'static> IntoForVec<T> for FieldSignal<Vec<T>> {
    #[inline]
    fn into_for_vec(self) -> Vec<T> {
        self.get()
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

impl<T: Clone + 'static> IntoForVec<T> for &'static [T] {
    #[inline]
    fn into_for_vec(self) -> Vec<T> {
        self.to_vec()
    }
}
