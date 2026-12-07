//! Marker-parameterized conversion traits ([`IntoProp`], [`IntoOptProp`]) covering every
//! `nativeview-reactive` handle plus closures with zero `E0119`/`E0282`/`E0283` ambiguities.

use std::cell::OnceCell;

use nativeview_reactive::{
    CopyProp, FieldSignal, FlatStateOwned, LocalSignal, Memo, ReadSignal, SharedAtomHandle,
    SharedSignal, SharedSignalHandle, Signal,
};

use super::{OptProp, Prop};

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
}

use markers::*;

// ===========================================================================
// IntoProp<T, M>
// ===========================================================================

/// Converts a static value, any `nativeview-reactive` handle, or a `Fn() -> T` closure into
/// [`Prop<T>`].
pub trait IntoProp<T: 'static, M> {
    /// Converts `self` into a required [`Prop<T>`].
    fn into_prop(self) -> Prop<T>;
}

impl<T: 'static> IntoProp<T, IdentityMarker> for Prop<T> {
    #[inline]
    fn into_prop(self) -> Prop<T> {
        self
    }
}

impl<T: 'static> IntoProp<T, StaticMarker> for T {
    #[inline]
    fn into_prop(self) -> Prop<T> {
        Prop::Static(self)
    }
}

impl<T: FlatStateOwned> IntoProp<T, SignalMarker> for Signal<T> {
    #[inline]
    fn into_prop(self) -> Prop<T> {
        Prop::Signal(self.read_only())
    }
}

impl<T: 'static> IntoProp<T, LocalSignalMarker> for LocalSignal<T> {
    #[inline]
    fn into_prop(self) -> Prop<T> {
        Prop::Signal(self.read_only())
    }
}

impl<T: 'static> IntoProp<T, ReadSignalMarker> for ReadSignal<T> {
    #[inline]
    fn into_prop(self) -> Prop<T> {
        Prop::Signal(self)
    }
}

impl<T: 'static> IntoProp<T, MemoMarker> for Memo<T> {
    #[inline]
    fn into_prop(self) -> Prop<T> {
        Prop::Memo(self)
    }
}

impl<T: 'static> IntoProp<T, FieldSignalMarker> for FieldSignal<T> {
    #[inline]
    fn into_prop(self) -> Prop<T> {
        Prop::Signal(self.read_only())
    }
}

impl<T: Clone + 'static> IntoProp<T, CopyPropMarker> for CopyProp<T> {
    #[inline]
    fn into_prop(self) -> Prop<T> {
        Prop::Derived(Box::new(move || self.get()))
    }
}

impl<T: Clone + Send + Sync + 'static> IntoProp<T, SharedAtomMarker> for SharedAtomHandle<T> {
    #[inline]
    fn into_prop(self) -> Prop<T> {
        Prop::Derived(Box::new(move || self.get()))
    }
}

impl<T: Clone + Send + Sync + 'static> IntoProp<T, SharedSignalHandleMarker>
    for SharedSignalHandle<T>
{
    #[inline]
    fn into_prop(self) -> Prop<T> {
        Prop::Derived(Box::new(move || self.get()))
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
}

impl<T: 'static, F: Fn() -> T + 'static> IntoProp<T, FnMarker> for F {
    #[inline]
    fn into_prop(self) -> Prop<T> {
        Prop::Derived(Box::new(self))
    }
}

// ===========================================================================
// IntoOptProp<T, M>
// ===========================================================================

/// Converts `T`, `Option<T>` (including bare `None`), any reactive handle (`T` or `Option<T>`),
/// or a closure into [`OptProp<T>`].
///
/// `Option<T>` is the **sole** `Option<_>` impl so bare `None` infers cleanly.
pub trait IntoOptProp<T: 'static, M> {
    /// Converts `self` into an optional [`OptProp<T>`].
    fn into_opt_prop(self) -> OptProp<T>;
}

impl<T: 'static> IntoOptProp<T, IdentityMarker> for OptProp<T> {
    #[inline]
    fn into_opt_prop(self) -> OptProp<T> {
        self
    }
}

impl<T: 'static> IntoOptProp<T, OptStaticMarker> for Option<T> {
    #[inline]
    fn into_opt_prop(self) -> OptProp<T> {
        OptProp::Static(self)
    }
}

impl<T: 'static> IntoOptProp<T, StaticMarker> for T {
    #[inline]
    fn into_opt_prop(self) -> OptProp<T> {
        OptProp::Static(Some(self))
    }
}

impl<T: FlatStateOwned> IntoOptProp<T, SignalMarker> for Signal<T> {
    #[inline]
    fn into_opt_prop(self) -> OptProp<T> {
        OptProp::SignalSome(self.read_only())
    }
}

impl<T: FlatStateOwned> IntoOptProp<T, SignalOptMarker> for Signal<Option<T>>
where
    Option<T>: FlatStateOwned,
{
    #[inline]
    fn into_opt_prop(self) -> OptProp<T> {
        OptProp::Signal(self.read_only())
    }
}

impl<T: 'static> IntoOptProp<T, LocalSignalMarker> for LocalSignal<T> {
    #[inline]
    fn into_opt_prop(self) -> OptProp<T> {
        OptProp::SignalSome(self.read_only())
    }
}

impl<T: 'static> IntoOptProp<T, LocalSignalOptMarker> for LocalSignal<Option<T>> {
    #[inline]
    fn into_opt_prop(self) -> OptProp<T> {
        OptProp::Signal(self.read_only())
    }
}

impl<T: 'static> IntoOptProp<T, ReadSignalMarker> for ReadSignal<T> {
    #[inline]
    fn into_opt_prop(self) -> OptProp<T> {
        OptProp::SignalSome(self)
    }
}

impl<T: 'static> IntoOptProp<T, ReadSignalOptMarker> for ReadSignal<Option<T>> {
    #[inline]
    fn into_opt_prop(self) -> OptProp<T> {
        OptProp::Signal(self)
    }
}

impl<T: 'static> IntoOptProp<T, MemoMarker> for Memo<T> {
    #[inline]
    fn into_opt_prop(self) -> OptProp<T> {
        OptProp::MemoSome(self)
    }
}

impl<T: 'static> IntoOptProp<T, MemoOptMarker> for Memo<Option<T>> {
    #[inline]
    fn into_opt_prop(self) -> OptProp<T> {
        OptProp::Memo(self)
    }
}

impl<T: 'static> IntoOptProp<T, FieldSignalMarker> for FieldSignal<T> {
    #[inline]
    fn into_opt_prop(self) -> OptProp<T> {
        OptProp::SignalSome(self.read_only())
    }
}

impl<T: 'static> IntoOptProp<T, FieldSignalOptMarker> for FieldSignal<Option<T>> {
    #[inline]
    fn into_opt_prop(self) -> OptProp<T> {
        OptProp::Signal(self.read_only())
    }
}

impl<T: Clone + 'static> IntoOptProp<T, CopyPropMarker> for CopyProp<T> {
    #[inline]
    fn into_opt_prop(self) -> OptProp<T> {
        OptProp::Derived(Box::new(move || Some(self.get())))
    }
}

impl<T: Clone + 'static> IntoOptProp<T, CopyPropOptMarker> for CopyProp<Option<T>> {
    #[inline]
    fn into_opt_prop(self) -> OptProp<T> {
        OptProp::Derived(Box::new(move || self.get()))
    }
}

impl<T: Clone + Send + Sync + 'static> IntoOptProp<T, SharedAtomMarker> for SharedAtomHandle<T> {
    #[inline]
    fn into_opt_prop(self) -> OptProp<T> {
        OptProp::Derived(Box::new(move || Some(self.get())))
    }
}

impl<T: Clone + Send + Sync + 'static> IntoOptProp<T, SharedAtomOptMarker>
    for SharedAtomHandle<Option<T>>
{
    #[inline]
    fn into_opt_prop(self) -> OptProp<T> {
        OptProp::Derived(Box::new(move || self.get()))
    }
}

impl<T: Clone + Send + Sync + 'static> IntoOptProp<T, SharedSignalHandleMarker>
    for SharedSignalHandle<T>
{
    #[inline]
    fn into_opt_prop(self) -> OptProp<T> {
        OptProp::Derived(Box::new(move || Some(self.get())))
    }
}

impl<T: Clone + Send + Sync + 'static> IntoOptProp<T, SharedSignalHandleOptMarker>
    for SharedSignalHandle<Option<T>>
{
    #[inline]
    fn into_opt_prop(self) -> OptProp<T> {
        OptProp::Derived(Box::new(move || self.get()))
    }
}

impl<T: Clone + Send + Sync + 'static> IntoOptProp<T, SharedSignalOwnedMarker> for SharedSignal<T> {
    #[inline]
    fn into_opt_prop(self) -> OptProp<T> {
        let handle = OnceCell::new();
        OptProp::Derived(Box::new(move || {
            Some(handle.get_or_init(|| self.subscribe()).get())
        }))
    }
}

impl<T: Clone + Send + Sync + 'static> IntoOptProp<T, SharedSignalOwnedOptMarker>
    for SharedSignal<Option<T>>
{
    #[inline]
    fn into_opt_prop(self) -> OptProp<T> {
        let handle = OnceCell::new();
        OptProp::Derived(Box::new(move || {
            handle.get_or_init(|| self.subscribe()).get()
        }))
    }
}

impl<T: 'static, F: Fn() -> T + 'static> IntoOptProp<T, FnMarker> for F {
    #[inline]
    fn into_opt_prop(self) -> OptProp<T> {
        OptProp::Derived(Box::new(move || Some(self())))
    }
}

impl<T: 'static, F: Fn() -> Option<T> + 'static> IntoOptProp<T, FnOptMarker> for F {
    #[inline]
    fn into_opt_prop(self) -> OptProp<T> {
        OptProp::Derived(Box::new(self))
    }
}
