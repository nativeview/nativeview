//! Marker-parameterized conversion trait ([`IntoProp`]) and disjoint markers covering every
//! `nativeview-reactive` handle plus closures with zero `E0119`/`E0282`/`E0283` ambiguities.

use std::cell::OnceCell;

use nativeview_reactive::{
    CopyProp, FieldSignal, FlatStateOwned, LocalSignal, Memo, ReadSignal, SharedAtomHandle,
    SharedSignal, SharedSignalHandle, Signal,
};
use nativeview_store::{NodeId, Transaction};

use crate::node::FastOp;

use super::Prop;

/// Disjoint zero-sized markers preventing Rust coherence overlaps across values, handles, and
/// closures.
pub mod markers {
    use core::marker::PhantomData;

    /// Marker for identity prop conversions (`Prop<T> -> Prop<T>`, etc.).
    pub struct IdentityMarker;
    /// Marker for bare static `T` values.
    pub struct StaticMarker;
    /// Marker for bare static `Option<T>` values.
    pub struct OptStaticMarker;
    /// Marker for `Signal<T>` handles.
    pub struct SignalMarker;
    /// Marker for `Signal<Option<T>>` handles.
    pub struct SignalOptMarker;
    /// Marker for `LocalSignal<T>` handles.
    pub struct LocalSignalMarker;
    /// Marker for `LocalSignal<Option<T>>` handles.
    pub struct LocalSignalOptMarker;
    /// Marker for `ReadSignal<T>` handles.
    pub struct ReadSignalMarker;
    /// Marker for `ReadSignal<Option<T>>` handles.
    pub struct ReadSignalOptMarker;
    /// Marker for `Memo<T>` handles.
    pub struct MemoMarker;
    /// Marker for `Memo<Option<T>>` handles.
    pub struct MemoOptMarker;
    /// Marker for `FieldSignal<T>` handles.
    pub struct FieldSignalMarker;
    /// Marker for `FieldSignal<Option<T>>` handles.
    pub struct FieldSignalOptMarker;
    /// Marker for `CopyProp<T>` handles.
    pub struct CopyPropMarker;
    /// Marker for `CopyProp<Option<T>>` handles.
    pub struct CopyPropOptMarker;
    /// Marker for `SharedAtomHandle<T>` handles.
    pub struct SharedAtomMarker;
    /// Marker for `SharedAtomHandle<Option<T>>` handles.
    pub struct SharedAtomOptMarker;
    /// Marker for `SharedSignalHandle<T>` handles.
    pub struct SharedSignalHandleMarker;
    /// Marker for `SharedSignalHandle<Option<T>>` handles.
    pub struct SharedSignalHandleOptMarker;
    /// Marker for owned `SharedSignal<T>` handles.
    pub struct SharedSignalOwnedMarker;
    /// Marker for owned `SharedSignal<Option<T>>` handles.
    pub struct SharedSignalOwnedOptMarker;
    /// Marker for `Fn() -> T` closures.
    pub struct FnMarker;
    /// Marker for `Fn() -> Option<T>` closures.
    pub struct FnOptMarker;
    /// Marker for static `&'static str` literals.
    pub struct StaticStrMarker;
    /// Marker for owned `String` values.
    pub struct OwnedStringMarker;
    /// Marker for `Cow<'static, str>` values.
    pub struct CowStrMarker;
    /// Marker for lifting `TextProp` into `OptTextProp`.
    pub struct TextPropToOptMarker;
    /// Marker for `Signal<FlatStr>` handles.
    pub struct FlatStrMarker;
    /// Marker for `Signal<Cow<'static, str>>` handles.
    pub struct SignalCowMarker;
    /// Marker for `Signal<Option<Cow<'static, str>>>` handles.
    pub struct SignalOptCowMarker;
    /// Marker for `Signal<&'static str>` handles.
    pub struct SignalStaticStrMarker;
    /// Marker for `Signal<Option<&'static str>>` handles.
    pub struct SignalOptStaticStrMarker;
    /// Marker for `LocalSignal<String>` handles.
    pub struct LocalStringMarker;
    /// Marker for `LocalSignal<Option<String>>` handles.
    pub struct LocalOptStringMarker;
    /// Marker for `LocalSignal<Cow<'static, str>>` handles.
    pub struct LocalCowMarker;
    /// Marker for `LocalSignal<Option<Cow<'static, str>>>` handles.
    pub struct LocalOptCowMarker;
    /// Marker for `LocalSignal<&'static str>` handles.
    pub struct LocalStaticStrMarker;
    /// Marker for `LocalSignal<Option<&'static str>>` handles.
    pub struct LocalOptStaticStrMarker;
    /// Marker for `ReadSignal<Cow<'static, str>>` handles.
    pub struct ReadCowMarker;
    /// Marker for `ReadSignal<Option<Cow<'static, str>>>` handles.
    pub struct ReadOptCowMarker;
    /// Marker for `ReadSignal<&'static str>` handles.
    pub struct ReadStaticStrMarker;
    /// Marker for `ReadSignal<Option<&'static str>>` handles.
    pub struct ReadOptStaticStrMarker;
    /// Marker for `Memo<Cow<'static, str>>` handles.
    pub struct MemoCowMarker;
    /// Marker for `Memo<Option<Cow<'static, str>>>` handles.
    pub struct MemoOptCowMarker;
    /// Marker for `Memo<&'static str>` handles.
    pub struct MemoStaticStrMarker;
    /// Marker for `Memo<Option<&'static str>>` handles.
    pub struct MemoOptStaticStrMarker;
    /// Marker for `FieldSignal<Cow<'static, str>>` handles.
    pub struct FieldCowMarker;
    /// Marker for `FieldSignal<Option<Cow<'static, str>>>` handles.
    pub struct FieldOptCowMarker;
    /// Marker for `CopyProp<Cow<'static, str>>` handles.
    pub struct CopyCowMarker;
    /// Marker for `CopyProp<Option<Cow<'static, str>>>` handles.
    pub struct CopyOptCowMarker;
    /// Marker for `CopyProp<&'static str>` handles.
    pub struct CopyStaticStrMarker;
    /// Marker for `CopyProp<Option<&'static str>>` handles.
    pub struct CopyOptStaticStrMarker;
    /// Marker for closures returning string type `S`.
    pub struct FnTextMarker<S>(PhantomData<fn() -> S>);
    /// Marker for closures returning `Option<S>`.
    pub struct FnOptTextMarker<S>(PhantomData<fn() -> S>);
    /// Marker for static values converted via [`super::PropConvertFrom`].
    pub struct ConvertStaticMarker<S>(PhantomData<fn() -> S>);
    /// Marker for `Prop<S>` converted via [`super::PropConvertFrom`].
    pub struct ConvertPropMarker<S>(PhantomData<fn() -> S>);
    /// Marker for `Signal<S>` converted via [`super::PropConvertFrom`].
    pub struct ConvertSignalMarker<S>(PhantomData<fn() -> S>);
    /// Marker for `LocalSignal<S>` converted via [`super::PropConvertFrom`].
    pub struct ConvertLocalSignalMarker<S>(PhantomData<fn() -> S>);
    /// Marker for `ReadSignal<S>` converted via [`super::PropConvertFrom`].
    pub struct ConvertReadSignalMarker<S>(PhantomData<fn() -> S>);
    /// Marker for `Memo<S>` converted via [`super::PropConvertFrom`].
    pub struct ConvertMemoMarker<S>(PhantomData<fn() -> S>);
    /// Marker for `FieldSignal<S>` converted via [`super::PropConvertFrom`].
    pub struct ConvertFieldSignalMarker<S>(PhantomData<fn() -> S>);
    /// Marker for `CopyProp<S>` converted via [`super::PropConvertFrom`].
    pub struct ConvertCopyPropMarker<S>(PhantomData<fn() -> S>);
    /// Marker for `Fn() -> S` closures converted via [`super::PropConvertFrom`].
    pub struct ConvertFnMarker<S>(PhantomData<fn() -> S>);
}

use markers::*;

// ===========================================================================
// IntoProp<T, M>
// ===========================================================================

/// Converts a static value, any `nativeview-reactive` handle, or a `Fn() -> T` closure into
/// [`Prop<T>`].
pub trait IntoProp<T: 'static, M> {
    /// Compile-time staticity witness (`true` only for bare static values, `false` for signals,
    /// memos, closures, and type-erased `Prop<T>`).
    const IS_STATIC: bool = false;

    /// Converts `self` into a required [`Prop<T>`].
    fn into_prop(self) -> Prop<T>;

    /// Fast compile-time static extraction avoiding reactive dispatch when `self` is statically `T`.
    #[doc(hidden)]
    #[inline]
    fn into_static_or_prop(self) -> Result<T, Prop<T>>
    where
        Self: Sized,
    {
        Err(self.into_prop())
    }

    /// Lowers `self` directly into a monomorphic inline [`FastOp`] without megamorphic dispatch.
    #[doc(hidden)]
    #[inline]
    fn into_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, T)) -> FastOp
    where
        Self: Sized,
        T: Copy,
    {
        FastOp::from_prop(self.into_prop(), write)
    }
}

impl<T: 'static> IntoProp<T, IdentityMarker> for Prop<T> {
    #[inline]
    fn into_prop(self) -> Prop<T> {
        self
    }
}

impl<T: 'static> IntoProp<T, StaticMarker> for T {
    const IS_STATIC: bool = true;

    #[inline]
    fn into_prop(self) -> Prop<T> {
        Prop::Static(self)
    }

    #[inline]
    fn into_static_or_prop(self) -> Result<T, Prop<T>> {
        Ok(self)
    }

    #[inline]
    fn into_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, T)) -> FastOp
    where
        T: Copy,
    {
        FastOp::static_copy(self, write)
    }
}

impl<T: FlatStateOwned> IntoProp<T, SignalMarker> for Signal<T> {
    #[inline]
    fn into_prop(self) -> Prop<T> {
        Prop::Signal(self.read_only())
    }

    #[inline]
    fn into_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, T)) -> FastOp
    where
        T: Copy,
    {
        FastOp::signal_copy(self.read_only(), write)
    }
}

impl<T: 'static> IntoProp<T, LocalSignalMarker> for LocalSignal<T> {
    #[inline]
    fn into_prop(self) -> Prop<T> {
        Prop::Signal(self.read_only())
    }

    #[inline]
    fn into_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, T)) -> FastOp
    where
        T: Copy,
    {
        FastOp::signal_copy(self.read_only(), write)
    }
}

impl<T: 'static> IntoProp<T, ReadSignalMarker> for ReadSignal<T> {
    #[inline]
    fn into_prop(self) -> Prop<T> {
        Prop::Signal(self)
    }

    #[inline]
    fn into_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, T)) -> FastOp
    where
        T: Copy,
    {
        FastOp::signal_copy(self, write)
    }
}

impl<T: 'static> IntoProp<T, MemoMarker> for Memo<T> {
    #[inline]
    fn into_prop(self) -> Prop<T> {
        Prop::Signal(self.read_only())
    }

    #[inline]
    fn into_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, T)) -> FastOp
    where
        T: Copy,
    {
        FastOp::signal_copy(self.read_only(), write)
    }
}

impl<T: 'static> IntoProp<T, FieldSignalMarker> for FieldSignal<T> {
    #[inline]
    fn into_prop(self) -> Prop<T> {
        Prop::Signal(self.read_only())
    }

    #[inline]
    fn into_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, T)) -> FastOp
    where
        T: Copy,
    {
        FastOp::signal_copy(self.read_only(), write)
    }
}

/// A static [`CopyProp`] converts back into a static prop (no effect, no closure), so
/// components that store props as `Copy` handles to mount them more than once write exactly what
/// the original prop would have.
impl<T: Clone + 'static> IntoProp<T, CopyPropMarker> for CopyProp<T> {
    #[inline]
    fn into_prop(self) -> Prop<T> {
        if self.is_reactive() {
            Prop::Derived(Box::new(move || self.get()))
        } else {
            Prop::Static(self.get())
        }
    }

    #[inline]
    fn into_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, T)) -> FastOp
    where
        T: Copy,
    {
        if self.is_reactive() {
            FastOp::fn_copy(move || self.get(), write)
        } else {
            FastOp::static_copy(self.get(), write)
        }
    }
}

impl<T: Clone + Send + Sync + 'static> IntoProp<T, SharedAtomMarker> for SharedAtomHandle<T> {
    #[inline]
    fn into_prop(self) -> Prop<T> {
        Prop::Derived(Box::new(move || self.get()))
    }

    #[inline]
    fn into_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, T)) -> FastOp
    where
        T: Copy,
    {
        FastOp::fn_copy(move || self.get(), write)
    }
}

impl<T: Clone + Send + Sync + 'static> IntoProp<T, SharedSignalHandleMarker>
    for SharedSignalHandle<T>
{
    #[inline]
    fn into_prop(self) -> Prop<T> {
        Prop::Derived(Box::new(move || self.get()))
    }

    #[inline]
    fn into_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, T)) -> FastOp
    where
        T: Copy,
    {
        FastOp::fn_copy(move || self.get(), write)
    }
}

impl<T: Clone + Send + Sync + 'static> IntoProp<T, SharedSignalOwnedMarker> for SharedSignal<T> {
    #[inline]
    fn into_prop(self) -> Prop<T> {
        let handle = OnceCell::new();
        Prop::Derived(Box::new(move || {
            handle.get_or_init(|| self.subscribe()).get()
        }))
    }

    #[inline]
    fn into_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, T)) -> FastOp
    where
        T: Copy,
    {
        let handle = OnceCell::new();
        FastOp::fn_copy(move || handle.get_or_init(|| self.subscribe()).get(), write)
    }
}

impl<T: 'static, F: Fn() -> T + 'static> IntoProp<T, FnMarker> for F {
    #[inline]
    fn into_prop(self) -> Prop<T> {
        Prop::Derived(Box::new(self))
    }

    #[inline]
    fn into_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, T)) -> FastOp
    where
        T: Copy,
    {
        FastOp::fn_copy(self, write)
    }
}

/// Opt-in value conversion enabling a downstream type `Self` (such as an app-owned opened variant
/// enum) to accept static values, reactive handles (`Signal`, `LocalSignal`, `ReadSignal`, `Memo`,
/// `FieldSignal`, `CopyProp`, `Prop`), and `Fn() -> S` closures of another type `S` anywhere a
/// `Prop<Self>` is expected — without running afoul of Rust's orphan rules.
///
/// Implement this trait only between distinct types (`Self != S`).
pub trait PropConvertFrom<S: 'static>: Sized + 'static {
    /// Converts `src` into `Self`.
    fn prop_convert_from(src: S) -> Self;
}

impl<T: PropConvertFrom<S>, S: 'static> IntoProp<T, ConvertStaticMarker<S>> for S {
    const IS_STATIC: bool = true;

    #[inline]
    fn into_prop(self) -> Prop<T> {
        Prop::Static(T::prop_convert_from(self))
    }

    #[inline]
    fn into_static_or_prop(self) -> Result<T, Prop<T>> {
        Ok(T::prop_convert_from(self))
    }

    #[inline]
    fn into_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, T)) -> FastOp
    where
        T: Copy,
    {
        FastOp::static_copy(T::prop_convert_from(self), write)
    }
}

impl<T: PropConvertFrom<S>, S: Clone + 'static> IntoProp<T, ConvertPropMarker<S>> for Prop<S> {
    #[inline]
    fn into_prop(self) -> Prop<T> {
        match self {
            Prop::Static(v) => Prop::Static(T::prop_convert_from(v)),
            Prop::Signal(sig) => Prop::Derived(Box::new(move || T::prop_convert_from(sig.get()))),
            Prop::Derived(func) => Prop::Derived(Box::new(move || T::prop_convert_from(func()))),
        }
    }
}

impl<T: PropConvertFrom<S>, S: FlatStateOwned + Clone> IntoProp<T, ConvertSignalMarker<S>>
    for Signal<S>
{
    #[inline]
    fn into_prop(self) -> Prop<T> {
        let sig = self.read_only();
        Prop::Derived(Box::new(move || T::prop_convert_from(sig.get())))
    }
}

impl<T: PropConvertFrom<S>, S: Clone + 'static> IntoProp<T, ConvertLocalSignalMarker<S>>
    for LocalSignal<S>
{
    #[inline]
    fn into_prop(self) -> Prop<T> {
        let sig = self.read_only();
        Prop::Derived(Box::new(move || T::prop_convert_from(sig.get())))
    }
}

impl<T: PropConvertFrom<S>, S: Clone + 'static> IntoProp<T, ConvertReadSignalMarker<S>>
    for ReadSignal<S>
{
    #[inline]
    fn into_prop(self) -> Prop<T> {
        Prop::Derived(Box::new(move || T::prop_convert_from(self.get())))
    }
}

impl<T: PropConvertFrom<S>, S: Clone + 'static> IntoProp<T, ConvertMemoMarker<S>> for Memo<S> {
    #[inline]
    fn into_prop(self) -> Prop<T> {
        let sig = self.read_only();
        Prop::Derived(Box::new(move || T::prop_convert_from(sig.get())))
    }
}

impl<T: PropConvertFrom<S>, S: Clone + 'static> IntoProp<T, ConvertFieldSignalMarker<S>>
    for FieldSignal<S>
{
    #[inline]
    fn into_prop(self) -> Prop<T> {
        let sig = self.read_only();
        Prop::Derived(Box::new(move || T::prop_convert_from(sig.get())))
    }
}

impl<T: PropConvertFrom<S>, S: Clone + 'static> IntoProp<T, ConvertCopyPropMarker<S>>
    for CopyProp<S>
{
    #[inline]
    fn into_prop(self) -> Prop<T> {
        if self.is_reactive() {
            Prop::Derived(Box::new(move || T::prop_convert_from(self.get())))
        } else {
            Prop::Static(T::prop_convert_from(self.get()))
        }
    }
}

impl<T: PropConvertFrom<S>, S: 'static, F: Fn() -> S + 'static> IntoProp<T, ConvertFnMarker<S>>
    for F
{
    #[inline]
    fn into_prop(self) -> Prop<T> {
        Prop::Derived(Box::new(move || T::prop_convert_from(self())))
    }
}
