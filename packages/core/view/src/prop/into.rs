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

    pub struct IdentityMarker;
    pub struct StaticMarker;
    pub struct OptStaticMarker;
    pub struct SignalMarker;
    pub struct SignalOptMarker;
    pub struct LocalSignalMarker;
    pub struct LocalSignalOptMarker;
    pub struct ReadSignalMarker;
    pub struct ReadSignalOptMarker;
    pub struct MemoMarker;
    pub struct MemoOptMarker;
    pub struct FieldSignalMarker;
    pub struct FieldSignalOptMarker;
    pub struct CopyPropMarker;
    pub struct CopyPropOptMarker;
    pub struct SharedAtomMarker;
    pub struct SharedAtomOptMarker;
    pub struct SharedSignalHandleMarker;
    pub struct SharedSignalHandleOptMarker;
    pub struct SharedSignalOwnedMarker;
    pub struct SharedSignalOwnedOptMarker;
    pub struct FnMarker;
    pub struct FnOptMarker;
    pub struct StaticStrMarker;
    pub struct OwnedStringMarker;
    pub struct CowStrMarker;
    pub struct TextPropToOptMarker;
    pub struct FlatStrMarker;
    pub struct SignalCowMarker;
    pub struct SignalOptCowMarker;
    pub struct SignalStaticStrMarker;
    pub struct SignalOptStaticStrMarker;
    pub struct LocalStringMarker;
    pub struct LocalOptStringMarker;
    pub struct LocalCowMarker;
    pub struct LocalOptCowMarker;
    pub struct LocalStaticStrMarker;
    pub struct LocalOptStaticStrMarker;
    pub struct ReadCowMarker;
    pub struct ReadOptCowMarker;
    pub struct ReadStaticStrMarker;
    pub struct ReadOptStaticStrMarker;
    pub struct MemoCowMarker;
    pub struct MemoOptCowMarker;
    pub struct MemoStaticStrMarker;
    pub struct MemoOptStaticStrMarker;
    pub struct FieldCowMarker;
    pub struct FieldOptCowMarker;
    pub struct CopyCowMarker;
    pub struct CopyOptCowMarker;
    pub struct CopyStaticStrMarker;
    pub struct CopyOptStaticStrMarker;
    pub struct FnTextMarker<S>(PhantomData<fn() -> S>);
    pub struct FnOptTextMarker<S>(PhantomData<fn() -> S>);
}

use markers::*;

// ===========================================================================
// IntoProp<T, M>
// ===========================================================================

/// Converts a static value, any `nativeview-reactive` handle, or a `Fn() -> T` closure into
/// [`Prop<T>`].
pub trait IntoProp<T: 'static, M> {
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
