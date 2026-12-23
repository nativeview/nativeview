//! Optional text prop conversion trait ([`IntoOptTextProp`]) covering strings, `Option<String>`,
//! reactive string handles, and closures.

use std::borrow::Cow;
use std::cell::OnceCell;

use nativeview_reactive::{
    CopyProp, FieldSignal, FlatStr, LocalSignal, Memo, ReadSignal, SharedAtomHandle, SharedSignal,
    SharedSignalHandle, Signal,
};
use nativeview_store::{NodeId, Transaction};

use crate::node::FastOp;

use super::into::markers::*;
use super::{OptTextProp, TextProp};

/// Converts strings, `Option<String>` (the **sole** `Option<_>` impl so bare `None` infers
/// cleanly), reactive string handles, or closures into [`OptTextProp`].
pub trait IntoOptTextProp<M> {
    /// Compile-time staticity witness (`true` only for static string values and `Option<String>`).
    const IS_STATIC: bool = false;

    /// Converts `self` into an optional [`OptTextProp`].
    fn into_opt_text_prop(self) -> OptTextProp;

    /// Lowers `self` directly into a monomorphic inline [`FastOp`] without pulling unused
    /// [`OptTextProp`] variants into the binary.
    #[doc(hidden)]
    #[inline]
    fn into_opt_text_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, Option<&str>)) -> FastOp
    where
        Self: Sized,
    {
        FastOp::from_opt_text_prop(self.into_opt_text_prop(), write)
    }
}

impl IntoOptTextProp<IdentityMarker> for OptTextProp {
    #[inline]
    fn into_opt_text_prop(self) -> OptTextProp {
        self
    }
}

impl IntoOptTextProp<TextPropToOptMarker> for TextProp {
    #[inline]
    fn into_opt_text_prop(self) -> OptTextProp {
        match self {
            TextProp::Static(c) => OptTextProp::Static(Some(c)),
            TextProp::SignalFlat(s) => OptTextProp::SignalFlat(s),
            TextProp::SignalString(s) => OptTextProp::SignalString(s),
            TextProp::SignalCow(s) => OptTextProp::SignalCow(s),
            TextProp::SignalStaticStr(s) => OptTextProp::SignalStaticStr(s),
            TextProp::MemoString(m) => OptTextProp::MemoString(m),
            TextProp::MemoCow(m) => OptTextProp::MemoCow(m),
            TextProp::MemoStaticStr(m) => OptTextProp::MemoStaticStr(m),
            TextProp::Derived(f) => OptTextProp::Derived(Box::new(move || Some(f()))),
        }
    }
}

/// Sole `Option<_>` impl for [`IntoOptTextProp`] so bare `None` infers without annotations.
impl IntoOptTextProp<OptStaticMarker> for Option<String> {
    const IS_STATIC: bool = true;

    #[inline]
    fn into_opt_text_prop(self) -> OptTextProp {
        OptTextProp::Static(self.map(Cow::Owned))
    }

    #[inline]
    fn into_opt_text_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, Option<&str>)) -> FastOp {
        FastOp::static_opt_cow(self.map(Cow::Owned), write)
    }
}

impl IntoOptTextProp<StaticStrMarker> for &'static str {
    const IS_STATIC: bool = true;

    #[inline]
    fn into_opt_text_prop(self) -> OptTextProp {
        OptTextProp::Static(Some(Cow::Borrowed(self)))
    }

    #[inline]
    fn into_opt_text_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, Option<&str>)) -> FastOp {
        FastOp::static_opt_some_str(self, write)
    }
}

impl IntoOptTextProp<OwnedStringMarker> for String {
    const IS_STATIC: bool = true;

    #[inline]
    fn into_opt_text_prop(self) -> OptTextProp {
        OptTextProp::Static(Some(Cow::Owned(self)))
    }

    #[inline]
    fn into_opt_text_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, Option<&str>)) -> FastOp {
        FastOp::static_opt_cow(Some(Cow::Owned(self)), write)
    }
}

impl IntoOptTextProp<CowStrMarker> for Cow<'static, str> {
    const IS_STATIC: bool = true;

    #[inline]
    fn into_opt_text_prop(self) -> OptTextProp {
        OptTextProp::Static(Some(self))
    }

    #[inline]
    fn into_opt_text_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, Option<&str>)) -> FastOp {
        FastOp::static_opt_cow(Some(self), write)
    }
}

impl IntoOptTextProp<FlatStrMarker> for Signal<FlatStr> {
    #[inline]
    fn into_opt_text_prop(self) -> OptTextProp {
        OptTextProp::SignalFlat(self)
    }

    #[inline]
    fn into_opt_text_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, Option<&str>)) -> FastOp {
        FastOp::signal_flat_opt_text(self, write)
    }
}

impl IntoOptTextProp<LocalStringMarker> for LocalSignal<String> {
    #[inline]
    fn into_opt_text_prop(self) -> OptTextProp {
        OptTextProp::SignalString(self.read_only())
    }

    #[inline]
    fn into_opt_text_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, Option<&str>)) -> FastOp {
        FastOp::signal_some_text(self.read_only(), write)
    }
}

impl IntoOptTextProp<LocalOptStringMarker> for LocalSignal<Option<String>> {
    #[inline]
    fn into_opt_text_prop(self) -> OptTextProp {
        OptTextProp::SignalOptString(self.read_only())
    }

    #[inline]
    fn into_opt_text_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, Option<&str>)) -> FastOp {
        FastOp::signal_opt_text(self.read_only(), write)
    }
}

impl IntoOptTextProp<LocalCowMarker> for LocalSignal<Cow<'static, str>> {
    #[inline]
    fn into_opt_text_prop(self) -> OptTextProp {
        OptTextProp::SignalCow(self.read_only())
    }

    #[inline]
    fn into_opt_text_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, Option<&str>)) -> FastOp {
        FastOp::signal_some_text(self.read_only(), write)
    }
}

impl IntoOptTextProp<LocalOptCowMarker> for LocalSignal<Option<Cow<'static, str>>> {
    #[inline]
    fn into_opt_text_prop(self) -> OptTextProp {
        OptTextProp::SignalOptCow(self.read_only())
    }

    #[inline]
    fn into_opt_text_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, Option<&str>)) -> FastOp {
        FastOp::signal_opt_text(self.read_only(), write)
    }
}

impl IntoOptTextProp<LocalStaticStrMarker> for LocalSignal<&'static str> {
    #[inline]
    fn into_opt_text_prop(self) -> OptTextProp {
        OptTextProp::SignalStaticStr(self.read_only())
    }

    #[inline]
    fn into_opt_text_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, Option<&str>)) -> FastOp {
        FastOp::signal_some_text(self.read_only(), write)
    }
}

impl IntoOptTextProp<LocalOptStaticStrMarker> for LocalSignal<Option<&'static str>> {
    #[inline]
    fn into_opt_text_prop(self) -> OptTextProp {
        OptTextProp::SignalOptStaticStr(self.read_only())
    }

    #[inline]
    fn into_opt_text_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, Option<&str>)) -> FastOp {
        FastOp::signal_opt_text(self.read_only(), write)
    }
}

impl IntoOptTextProp<ReadSignalMarker> for ReadSignal<String> {
    #[inline]
    fn into_opt_text_prop(self) -> OptTextProp {
        OptTextProp::SignalString(self)
    }

    #[inline]
    fn into_opt_text_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, Option<&str>)) -> FastOp {
        FastOp::signal_some_text(self, write)
    }
}

impl IntoOptTextProp<ReadSignalOptMarker> for ReadSignal<Option<String>> {
    #[inline]
    fn into_opt_text_prop(self) -> OptTextProp {
        OptTextProp::SignalOptString(self)
    }

    #[inline]
    fn into_opt_text_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, Option<&str>)) -> FastOp {
        FastOp::signal_opt_text(self, write)
    }
}

impl IntoOptTextProp<ReadCowMarker> for ReadSignal<Cow<'static, str>> {
    #[inline]
    fn into_opt_text_prop(self) -> OptTextProp {
        OptTextProp::SignalCow(self)
    }

    #[inline]
    fn into_opt_text_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, Option<&str>)) -> FastOp {
        FastOp::signal_some_text(self, write)
    }
}

impl IntoOptTextProp<ReadOptCowMarker> for ReadSignal<Option<Cow<'static, str>>> {
    #[inline]
    fn into_opt_text_prop(self) -> OptTextProp {
        OptTextProp::SignalOptCow(self)
    }

    #[inline]
    fn into_opt_text_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, Option<&str>)) -> FastOp {
        FastOp::signal_opt_text(self, write)
    }
}

impl IntoOptTextProp<ReadStaticStrMarker> for ReadSignal<&'static str> {
    #[inline]
    fn into_opt_text_prop(self) -> OptTextProp {
        OptTextProp::SignalStaticStr(self)
    }

    #[inline]
    fn into_opt_text_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, Option<&str>)) -> FastOp {
        FastOp::signal_some_text(self, write)
    }
}

impl IntoOptTextProp<ReadOptStaticStrMarker> for ReadSignal<Option<&'static str>> {
    #[inline]
    fn into_opt_text_prop(self) -> OptTextProp {
        OptTextProp::SignalOptStaticStr(self)
    }

    #[inline]
    fn into_opt_text_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, Option<&str>)) -> FastOp {
        FastOp::signal_opt_text(self, write)
    }
}

impl IntoOptTextProp<MemoMarker> for Memo<String> {
    #[inline]
    fn into_opt_text_prop(self) -> OptTextProp {
        OptTextProp::MemoString(self)
    }

    #[inline]
    fn into_opt_text_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, Option<&str>)) -> FastOp {
        FastOp::memo_some_text(self, write)
    }
}

impl IntoOptTextProp<MemoOptMarker> for Memo<Option<String>> {
    #[inline]
    fn into_opt_text_prop(self) -> OptTextProp {
        OptTextProp::MemoOptString(self)
    }

    #[inline]
    fn into_opt_text_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, Option<&str>)) -> FastOp {
        FastOp::memo_opt_text(self, write)
    }
}

impl IntoOptTextProp<MemoCowMarker> for Memo<Cow<'static, str>> {
    #[inline]
    fn into_opt_text_prop(self) -> OptTextProp {
        OptTextProp::MemoCow(self)
    }

    #[inline]
    fn into_opt_text_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, Option<&str>)) -> FastOp {
        FastOp::memo_some_text(self, write)
    }
}

impl IntoOptTextProp<MemoOptCowMarker> for Memo<Option<Cow<'static, str>>> {
    #[inline]
    fn into_opt_text_prop(self) -> OptTextProp {
        OptTextProp::MemoOptCow(self)
    }

    #[inline]
    fn into_opt_text_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, Option<&str>)) -> FastOp {
        FastOp::memo_opt_text(self, write)
    }
}

impl IntoOptTextProp<MemoStaticStrMarker> for Memo<&'static str> {
    #[inline]
    fn into_opt_text_prop(self) -> OptTextProp {
        OptTextProp::MemoStaticStr(self)
    }

    #[inline]
    fn into_opt_text_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, Option<&str>)) -> FastOp {
        FastOp::memo_some_text(self, write)
    }
}

impl IntoOptTextProp<MemoOptStaticStrMarker> for Memo<Option<&'static str>> {
    #[inline]
    fn into_opt_text_prop(self) -> OptTextProp {
        OptTextProp::MemoOptStaticStr(self)
    }

    #[inline]
    fn into_opt_text_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, Option<&str>)) -> FastOp {
        FastOp::memo_opt_text(self, write)
    }
}

impl IntoOptTextProp<FieldSignalMarker> for FieldSignal<String> {
    #[inline]
    fn into_opt_text_prop(self) -> OptTextProp {
        OptTextProp::SignalString(self.read_only())
    }

    #[inline]
    fn into_opt_text_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, Option<&str>)) -> FastOp {
        FastOp::signal_some_text(self.read_only(), write)
    }
}

impl IntoOptTextProp<FieldSignalOptMarker> for FieldSignal<Option<String>> {
    #[inline]
    fn into_opt_text_prop(self) -> OptTextProp {
        OptTextProp::SignalOptString(self.read_only())
    }

    #[inline]
    fn into_opt_text_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, Option<&str>)) -> FastOp {
        FastOp::signal_opt_text(self.read_only(), write)
    }
}

impl IntoOptTextProp<FieldCowMarker> for FieldSignal<Cow<'static, str>> {
    #[inline]
    fn into_opt_text_prop(self) -> OptTextProp {
        OptTextProp::SignalCow(self.read_only())
    }

    #[inline]
    fn into_opt_text_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, Option<&str>)) -> FastOp {
        FastOp::signal_some_text(self.read_only(), write)
    }
}

impl IntoOptTextProp<FieldOptCowMarker> for FieldSignal<Option<Cow<'static, str>>> {
    #[inline]
    fn into_opt_text_prop(self) -> OptTextProp {
        OptTextProp::SignalOptCow(self.read_only())
    }

    #[inline]
    fn into_opt_text_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, Option<&str>)) -> FastOp {
        FastOp::signal_opt_text(self.read_only(), write)
    }
}

impl IntoOptTextProp<CopyPropMarker> for CopyProp<String> {
    #[inline]
    fn into_opt_text_prop(self) -> OptTextProp {
        if self.is_reactive() {
            OptTextProp::Derived(Box::new(move || Some(Cow::Owned(self.get()))))
        } else {
            OptTextProp::Static(Some(Cow::Owned(self.get())))
        }
    }

    #[inline]
    fn into_opt_text_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, Option<&str>)) -> FastOp {
        if self.is_reactive() {
            FastOp::fn_some_text(move || self.get(), write)
        } else {
            FastOp::from_opt_text_prop(self.into_opt_text_prop(), write)
        }
    }
}

impl IntoOptTextProp<CopyPropOptMarker> for CopyProp<Option<String>> {
    #[inline]
    fn into_opt_text_prop(self) -> OptTextProp {
        if self.is_reactive() {
            OptTextProp::Derived(Box::new(move || self.get().map(Cow::Owned)))
        } else {
            OptTextProp::Static(self.get().map(Cow::Owned))
        }
    }

    #[inline]
    fn into_opt_text_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, Option<&str>)) -> FastOp {
        if self.is_reactive() {
            FastOp::fn_opt_text(move || self.get(), write)
        } else {
            FastOp::from_opt_text_prop(self.into_opt_text_prop(), write)
        }
    }
}

impl IntoOptTextProp<CopyCowMarker> for CopyProp<Cow<'static, str>> {
    #[inline]
    fn into_opt_text_prop(self) -> OptTextProp {
        if self.is_reactive() {
            OptTextProp::Derived(Box::new(move || Some(self.get())))
        } else {
            OptTextProp::Static(Some(self.get()))
        }
    }

    #[inline]
    fn into_opt_text_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, Option<&str>)) -> FastOp {
        if self.is_reactive() {
            FastOp::fn_some_text(move || self.get(), write)
        } else {
            FastOp::from_opt_text_prop(self.into_opt_text_prop(), write)
        }
    }
}

impl IntoOptTextProp<CopyOptCowMarker> for CopyProp<Option<Cow<'static, str>>> {
    #[inline]
    fn into_opt_text_prop(self) -> OptTextProp {
        if self.is_reactive() {
            OptTextProp::Derived(Box::new(move || self.get()))
        } else {
            OptTextProp::Static(self.get())
        }
    }

    #[inline]
    fn into_opt_text_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, Option<&str>)) -> FastOp {
        if self.is_reactive() {
            FastOp::fn_opt_text(move || self.get(), write)
        } else {
            FastOp::from_opt_text_prop(self.into_opt_text_prop(), write)
        }
    }
}

impl IntoOptTextProp<CopyStaticStrMarker> for CopyProp<&'static str> {
    #[inline]
    fn into_opt_text_prop(self) -> OptTextProp {
        if self.is_reactive() {
            OptTextProp::Derived(Box::new(move || Some(Cow::Borrowed(self.get()))))
        } else {
            OptTextProp::Static(Some(Cow::Borrowed(self.get())))
        }
    }

    #[inline]
    fn into_opt_text_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, Option<&str>)) -> FastOp {
        if self.is_reactive() {
            FastOp::fn_some_text(move || self.get(), write)
        } else {
            FastOp::from_opt_text_prop(self.into_opt_text_prop(), write)
        }
    }
}

impl IntoOptTextProp<CopyOptStaticStrMarker> for CopyProp<Option<&'static str>> {
    #[inline]
    fn into_opt_text_prop(self) -> OptTextProp {
        if self.is_reactive() {
            OptTextProp::Derived(Box::new(move || self.get().map(Cow::Borrowed)))
        } else {
            OptTextProp::Static(self.get().map(Cow::Borrowed))
        }
    }

    #[inline]
    fn into_opt_text_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, Option<&str>)) -> FastOp {
        if self.is_reactive() {
            FastOp::fn_opt_text(move || self.get(), write)
        } else {
            FastOp::from_opt_text_prop(self.into_opt_text_prop(), write)
        }
    }
}

impl IntoOptTextProp<SharedAtomMarker> for SharedAtomHandle<String> {
    #[inline]
    fn into_opt_text_prop(self) -> OptTextProp {
        OptTextProp::Derived(Box::new(move || Some(Cow::Owned(self.get()))))
    }

    #[inline]
    fn into_opt_text_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, Option<&str>)) -> FastOp {
        FastOp::fn_some_text(move || self.get(), write)
    }
}

impl IntoOptTextProp<SharedAtomOptMarker> for SharedAtomHandle<Option<String>> {
    #[inline]
    fn into_opt_text_prop(self) -> OptTextProp {
        OptTextProp::Derived(Box::new(move || self.get().map(Cow::Owned)))
    }

    #[inline]
    fn into_opt_text_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, Option<&str>)) -> FastOp {
        FastOp::fn_opt_text(move || self.get(), write)
    }
}

impl IntoOptTextProp<SharedSignalHandleMarker> for SharedSignalHandle<String> {
    #[inline]
    fn into_opt_text_prop(self) -> OptTextProp {
        OptTextProp::Derived(Box::new(move || Some(Cow::Owned(self.get()))))
    }

    #[inline]
    fn into_opt_text_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, Option<&str>)) -> FastOp {
        FastOp::fn_some_text(move || self.get(), write)
    }
}

impl IntoOptTextProp<SharedSignalHandleOptMarker> for SharedSignalHandle<Option<String>> {
    #[inline]
    fn into_opt_text_prop(self) -> OptTextProp {
        OptTextProp::Derived(Box::new(move || self.get().map(Cow::Owned)))
    }

    #[inline]
    fn into_opt_text_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, Option<&str>)) -> FastOp {
        FastOp::fn_opt_text(move || self.get(), write)
    }
}

impl IntoOptTextProp<SharedSignalOwnedMarker> for SharedSignal<String> {
    #[inline]
    fn into_opt_text_prop(self) -> OptTextProp {
        let handle = OnceCell::new();
        OptTextProp::Derived(Box::new(move || {
            Some(Cow::Owned(handle.get_or_init(|| self.subscribe()).get()))
        }))
    }

    #[inline]
    fn into_opt_text_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, Option<&str>)) -> FastOp {
        let handle = OnceCell::new();
        FastOp::fn_some_text(move || handle.get_or_init(|| self.subscribe()).get(), write)
    }
}

impl IntoOptTextProp<SharedSignalOwnedOptMarker> for SharedSignal<Option<String>> {
    #[inline]
    fn into_opt_text_prop(self) -> OptTextProp {
        let handle = OnceCell::new();
        OptTextProp::Derived(Box::new(move || {
            handle.get_or_init(|| self.subscribe()).get().map(Cow::Owned)
        }))
    }

    #[inline]
    fn into_opt_text_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, Option<&str>)) -> FastOp {
        let handle = OnceCell::new();
        FastOp::fn_opt_text(move || handle.get_or_init(|| self.subscribe()).get(), write)
    }
}

impl<S, F> IntoOptTextProp<FnTextMarker<S>> for F
where
    S: Into<Cow<'static, str>> + 'static,
    F: Fn() -> S + 'static,
{
    #[inline]
    fn into_opt_text_prop(self) -> OptTextProp {
        OptTextProp::Derived(Box::new(move || Some(self().into())))
    }

    #[inline]
    fn into_opt_text_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, Option<&str>)) -> FastOp {
        FastOp::fn_some_text(self, write)
    }
}

impl<S, F> IntoOptTextProp<FnOptTextMarker<S>> for F
where
    S: Into<Cow<'static, str>> + 'static,
    F: Fn() -> Option<S> + 'static,
{
    #[inline]
    fn into_opt_text_prop(self) -> OptTextProp {
        OptTextProp::Derived(Box::new(move || self().map(Into::into)))
    }

    #[inline]
    fn into_opt_text_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, Option<&str>)) -> FastOp {
        FastOp::fn_opt_text(self, write)
    }
}
