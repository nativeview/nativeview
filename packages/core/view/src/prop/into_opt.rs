//! Optional marker-parameterized conversion trait ([`IntoOptProp`]) covering `T`, `Option<T>`,
//! reactive handles, and closures.

use std::cell::OnceCell;

use nativeview_reactive::{
    CopyProp, FieldSignal, FlatStateOwned, LocalSignal, Memo, ReadSignal, SharedAtomHandle,
    SharedSignal, SharedSignalHandle, Signal,
};
use nativeview_store::{NodeId, Transaction};

use crate::node::FastOp;

use super::into::markers::*;
use super::{IntoProp, OptProp};

/// Converts `T`, `Option<T>` (including bare `None`), any reactive handle (`T` or `Option<T>`),
/// or a closure into [`OptProp<T>`].
///
/// `Option<T>` is the **sole** `Option<_>` impl so bare `None` infers cleanly.
pub trait IntoOptProp<T: 'static, M> {
    /// Compile-time staticity witness (`true` only for bare `T` and `Option<T>` values).
    const IS_STATIC: bool = false;

    /// Converts `self` into an optional [`OptProp<T>`].
    fn into_opt_prop(self) -> OptProp<T>;

    /// Fast compile-time static extraction avoiding reactive dispatch when `self` is statically
    /// `T` or `Option<T>`.
    #[doc(hidden)]
    #[inline]
    fn into_static_or_opt_prop(self) -> Result<Option<T>, OptProp<T>>
    where
        Self: Sized,
    {
        Err(self.into_opt_prop())
    }

    /// Lowers `self` directly into a monomorphic inline [`FastOp`] without megamorphic dispatch.
    #[doc(hidden)]
    #[inline]
    fn into_opt_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, Option<T>)) -> FastOp
    where
        Self: Sized,
        T: Copy,
    {
        FastOp::from_opt_prop(self.into_opt_prop(), write)
    }
}

impl<T: 'static> IntoOptProp<T, IdentityMarker> for OptProp<T> {
    #[inline]
    fn into_opt_prop(self) -> OptProp<T> {
        self
    }
}

impl<T: 'static> IntoOptProp<T, OptStaticMarker> for Option<T> {
    const IS_STATIC: bool = true;

    #[inline]
    fn into_opt_prop(self) -> OptProp<T> {
        OptProp::Static(self)
    }

    #[inline]
    fn into_static_or_opt_prop(self) -> Result<Option<T>, OptProp<T>> {
        Ok(self)
    }

    #[inline]
    fn into_opt_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, Option<T>)) -> FastOp
    where
        T: Copy,
    {
        FastOp::static_copy(self, write)
    }
}

impl<T: 'static> IntoOptProp<T, StaticMarker> for T {
    const IS_STATIC: bool = true;

    #[inline]
    fn into_opt_prop(self) -> OptProp<T> {
        OptProp::Static(Some(self))
    }

    #[inline]
    fn into_static_or_opt_prop(self) -> Result<Option<T>, OptProp<T>> {
        Ok(Some(self))
    }

    #[inline]
    fn into_opt_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, Option<T>)) -> FastOp
    where
        T: Copy,
    {
        FastOp::static_copy(Some(self), write)
    }
}

impl<T: FlatStateOwned> IntoOptProp<T, SignalMarker> for Signal<T> {
    #[inline]
    fn into_opt_prop(self) -> OptProp<T> {
        OptProp::SignalSome(self.read_only())
    }

    #[inline]
    fn into_opt_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, Option<T>)) -> FastOp
    where
        T: Copy,
    {
        FastOp::signal_some_copy(self.read_only(), write)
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

    #[inline]
    fn into_opt_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, Option<T>)) -> FastOp
    where
        T: Copy,
    {
        FastOp::signal_opt_copy(self.read_only(), write)
    }
}

impl<T: 'static> IntoOptProp<T, LocalSignalMarker> for LocalSignal<T> {
    #[inline]
    fn into_opt_prop(self) -> OptProp<T> {
        OptProp::SignalSome(self.read_only())
    }

    #[inline]
    fn into_opt_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, Option<T>)) -> FastOp
    where
        T: Copy,
    {
        FastOp::signal_some_copy(self.read_only(), write)
    }
}

impl<T: 'static> IntoOptProp<T, LocalSignalOptMarker> for LocalSignal<Option<T>> {
    #[inline]
    fn into_opt_prop(self) -> OptProp<T> {
        OptProp::Signal(self.read_only())
    }

    #[inline]
    fn into_opt_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, Option<T>)) -> FastOp
    where
        T: Copy,
    {
        FastOp::signal_opt_copy(self.read_only(), write)
    }
}

impl<T: 'static> IntoOptProp<T, ReadSignalMarker> for ReadSignal<T> {
    #[inline]
    fn into_opt_prop(self) -> OptProp<T> {
        OptProp::SignalSome(self)
    }

    #[inline]
    fn into_opt_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, Option<T>)) -> FastOp
    where
        T: Copy,
    {
        FastOp::signal_some_copy(self, write)
    }
}

impl<T: 'static> IntoOptProp<T, ReadSignalOptMarker> for ReadSignal<Option<T>> {
    #[inline]
    fn into_opt_prop(self) -> OptProp<T> {
        OptProp::Signal(self)
    }

    #[inline]
    fn into_opt_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, Option<T>)) -> FastOp
    where
        T: Copy,
    {
        FastOp::signal_opt_copy(self, write)
    }
}

impl<T: 'static> IntoOptProp<T, MemoMarker> for Memo<T> {
    #[inline]
    fn into_opt_prop(self) -> OptProp<T> {
        OptProp::SignalSome(self.read_only())
    }

    #[inline]
    fn into_opt_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, Option<T>)) -> FastOp
    where
        T: Copy,
    {
        FastOp::signal_some_copy(self.read_only(), write)
    }
}

impl<T: 'static> IntoOptProp<T, MemoOptMarker> for Memo<Option<T>> {
    #[inline]
    fn into_opt_prop(self) -> OptProp<T> {
        OptProp::Signal(self.read_only())
    }

    #[inline]
    fn into_opt_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, Option<T>)) -> FastOp
    where
        T: Copy,
    {
        FastOp::signal_opt_copy(self.read_only(), write)
    }
}

impl<T: 'static> IntoOptProp<T, FieldSignalMarker> for FieldSignal<T> {
    #[inline]
    fn into_opt_prop(self) -> OptProp<T> {
        OptProp::SignalSome(self.read_only())
    }

    #[inline]
    fn into_opt_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, Option<T>)) -> FastOp
    where
        T: Copy,
    {
        FastOp::signal_some_copy(self.read_only(), write)
    }
}

impl<T: 'static> IntoOptProp<T, FieldSignalOptMarker> for FieldSignal<Option<T>> {
    #[inline]
    fn into_opt_prop(self) -> OptProp<T> {
        OptProp::Signal(self.read_only())
    }

    #[inline]
    fn into_opt_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, Option<T>)) -> FastOp
    where
        T: Copy,
    {
        FastOp::signal_opt_copy(self.read_only(), write)
    }
}

impl<T: Clone + 'static> IntoOptProp<T, CopyPropMarker> for CopyProp<T> {
    #[inline]
    fn into_opt_prop(self) -> OptProp<T> {
        if self.is_reactive() {
            OptProp::Derived(Box::new(move || Some(self.get())))
        } else {
            OptProp::Static(Some(self.get()))
        }
    }

    #[inline]
    fn into_opt_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, Option<T>)) -> FastOp
    where
        T: Copy,
    {
        if self.is_reactive() {
            FastOp::fn_copy(move || Some(self.get()), write)
        } else {
            FastOp::from_opt_prop(self.into_opt_prop(), write)
        }
    }
}

impl<T: Clone + 'static> IntoOptProp<T, CopyPropOptMarker> for CopyProp<Option<T>> {
    #[inline]
    fn into_opt_prop(self) -> OptProp<T> {
        if self.is_reactive() {
            OptProp::Derived(Box::new(move || self.get()))
        } else {
            OptProp::Static(self.get())
        }
    }

    #[inline]
    fn into_opt_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, Option<T>)) -> FastOp
    where
        T: Copy,
    {
        if self.is_reactive() {
            FastOp::fn_copy(move || self.get(), write)
        } else {
            FastOp::from_opt_prop(self.into_opt_prop(), write)
        }
    }
}

impl<T: Clone + Send + Sync + 'static> IntoOptProp<T, SharedAtomMarker> for SharedAtomHandle<T> {
    #[inline]
    fn into_opt_prop(self) -> OptProp<T> {
        OptProp::Derived(Box::new(move || Some(self.get())))
    }

    #[inline]
    fn into_opt_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, Option<T>)) -> FastOp
    where
        T: Copy,
    {
        FastOp::fn_copy(move || Some(self.get()), write)
    }
}

impl<T: Clone + Send + Sync + 'static> IntoOptProp<T, SharedAtomOptMarker>
    for SharedAtomHandle<Option<T>>
{
    #[inline]
    fn into_opt_prop(self) -> OptProp<T> {
        OptProp::Derived(Box::new(move || self.get()))
    }

    #[inline]
    fn into_opt_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, Option<T>)) -> FastOp
    where
        T: Copy,
    {
        FastOp::fn_copy(move || self.get(), write)
    }
}

impl<T: Clone + Send + Sync + 'static> IntoOptProp<T, SharedSignalHandleMarker>
    for SharedSignalHandle<T>
{
    #[inline]
    fn into_opt_prop(self) -> OptProp<T> {
        OptProp::Derived(Box::new(move || Some(self.get())))
    }

    #[inline]
    fn into_opt_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, Option<T>)) -> FastOp
    where
        T: Copy,
    {
        FastOp::fn_copy(move || Some(self.get()), write)
    }
}

impl<T: Clone + Send + Sync + 'static> IntoOptProp<T, SharedSignalHandleOptMarker>
    for SharedSignalHandle<Option<T>>
{
    #[inline]
    fn into_opt_prop(self) -> OptProp<T> {
        OptProp::Derived(Box::new(move || self.get()))
    }

    #[inline]
    fn into_opt_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, Option<T>)) -> FastOp
    where
        T: Copy,
    {
        FastOp::fn_copy(move || self.get(), write)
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

    #[inline]
    fn into_opt_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, Option<T>)) -> FastOp
    where
        T: Copy,
    {
        let handle = OnceCell::new();
        FastOp::fn_copy(
            move || Some(handle.get_or_init(|| self.subscribe()).get()),
            write,
        )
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

    #[inline]
    fn into_opt_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, Option<T>)) -> FastOp
    where
        T: Copy,
    {
        IntoProp::<Option<T>, SharedSignalOwnedMarker>::into_fast_op(self, write)
    }
}

impl<T: 'static, F: Fn() -> T + 'static> IntoOptProp<T, FnMarker> for F {
    #[inline]
    fn into_opt_prop(self) -> OptProp<T> {
        OptProp::Derived(Box::new(move || Some(self())))
    }

    #[inline]
    fn into_opt_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, Option<T>)) -> FastOp
    where
        T: Copy,
    {
        FastOp::fn_copy(move || Some(self()), write)
    }
}

impl<T: 'static, F: Fn() -> Option<T> + 'static> IntoOptProp<T, FnOptMarker> for F {
    #[inline]
    fn into_opt_prop(self) -> OptProp<T> {
        OptProp::Derived(Box::new(self))
    }

    #[inline]
    fn into_opt_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, Option<T>)) -> FastOp
    where
        T: Copy,
    {
        FastOp::fn_copy(self, write)
    }
}
