//! Required text prop conversion trait ([`IntoTextProp`]) covering static `&'static str`,
//! owned `String`, `Cow<'static, str>`, `Signal<FlatStr>`, reactive string handles, and closures.

use std::borrow::Cow;
use std::cell::OnceCell;

use nativeview_reactive::{
    CopyProp, FieldSignal, FlatStr, LocalSignal, Memo, ReadSignal, SharedAtomHandle, SharedSignal,
    SharedSignalHandle, Signal,
};
use nativeview_store::{NodeId, Transaction};

use crate::node::FastOp;

use super::into::markers::*;
use super::TextProp;

/// Converts string literals (`&'static str`, 0 alloc), owned `String`, `Cow<'static, str>`,
/// `Signal<FlatStr>`, reactive string handles, or closures into [`TextProp`].
pub trait IntoTextProp<M> {
    /// Compile-time staticity witness (`true` only for `&'static str`, `String`, and `Cow<'static, str>`).
    const IS_STATIC: bool = false;

    /// Converts `self` into a required [`TextProp`].
    fn into_text_prop(self) -> TextProp;

    /// Lowers `self` directly into a monomorphic inline [`FastOp`] without pulling unused
    /// [`TextProp`] variants into the binary.
    #[doc(hidden)]
    #[inline]
    fn into_text_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, &str)) -> FastOp
    where
        Self: Sized,
    {
        FastOp::from_text_prop(self.into_text_prop(), write)
    }
}

impl IntoTextProp<IdentityMarker> for TextProp {
    #[inline]
    fn into_text_prop(self) -> TextProp {
        self
    }
}

impl IntoTextProp<StaticStrMarker> for &'static str {
    const IS_STATIC: bool = true;

    #[inline]
    fn into_text_prop(self) -> TextProp {
        TextProp::Static(Cow::Borrowed(self))
    }

    #[inline]
    fn into_text_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, &str)) -> FastOp {
        FastOp::static_str(self, write)
    }
}

impl IntoTextProp<OwnedStringMarker> for String {
    const IS_STATIC: bool = true;

    #[inline]
    fn into_text_prop(self) -> TextProp {
        TextProp::Static(Cow::Owned(self))
    }

    #[inline]
    fn into_text_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, &str)) -> FastOp {
        FastOp::static_string(self, write)
    }
}

impl IntoTextProp<CowStrMarker> for Cow<'static, str> {
    const IS_STATIC: bool = true;

    #[inline]
    fn into_text_prop(self) -> TextProp {
        TextProp::Static(self)
    }

    #[inline]
    fn into_text_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, &str)) -> FastOp {
        FastOp::static_cow(self, write)
    }
}

impl IntoTextProp<FlatStrMarker> for Signal<FlatStr> {
    #[inline]
    fn into_text_prop(self) -> TextProp {
        TextProp::SignalFlat(self)
    }

    #[inline]
    fn into_text_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, &str)) -> FastOp {
        FastOp::signal_flat_text(self, write)
    }
}

impl IntoTextProp<LocalStringMarker> for LocalSignal<String> {
    #[inline]
    fn into_text_prop(self) -> TextProp {
        TextProp::SignalString(self.read_only())
    }

    #[inline]
    fn into_text_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, &str)) -> FastOp {
        FastOp::signal_text(self.read_only(), write)
    }
}

impl IntoTextProp<LocalCowMarker> for LocalSignal<Cow<'static, str>> {
    #[inline]
    fn into_text_prop(self) -> TextProp {
        TextProp::SignalCow(self.read_only())
    }

    #[inline]
    fn into_text_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, &str)) -> FastOp {
        FastOp::signal_text(self.read_only(), write)
    }
}

impl IntoTextProp<LocalStaticStrMarker> for LocalSignal<&'static str> {
    #[inline]
    fn into_text_prop(self) -> TextProp {
        TextProp::SignalStaticStr(self.read_only())
    }

    #[inline]
    fn into_text_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, &str)) -> FastOp {
        FastOp::signal_text(self.read_only(), write)
    }
}

impl IntoTextProp<ReadSignalMarker> for ReadSignal<String> {
    #[inline]
    fn into_text_prop(self) -> TextProp {
        TextProp::SignalString(self)
    }

    #[inline]
    fn into_text_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, &str)) -> FastOp {
        FastOp::signal_text(self, write)
    }
}

impl IntoTextProp<ReadCowMarker> for ReadSignal<Cow<'static, str>> {
    #[inline]
    fn into_text_prop(self) -> TextProp {
        TextProp::SignalCow(self)
    }

    #[inline]
    fn into_text_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, &str)) -> FastOp {
        FastOp::signal_text(self, write)
    }
}

impl IntoTextProp<ReadStaticStrMarker> for ReadSignal<&'static str> {
    #[inline]
    fn into_text_prop(self) -> TextProp {
        TextProp::SignalStaticStr(self)
    }

    #[inline]
    fn into_text_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, &str)) -> FastOp {
        FastOp::signal_text(self, write)
    }
}

impl IntoTextProp<MemoMarker> for Memo<String> {
    #[inline]
    fn into_text_prop(self) -> TextProp {
        TextProp::MemoString(self)
    }

    #[inline]
    fn into_text_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, &str)) -> FastOp {
        FastOp::memo_text(self, write)
    }
}

impl IntoTextProp<MemoCowMarker> for Memo<Cow<'static, str>> {
    #[inline]
    fn into_text_prop(self) -> TextProp {
        TextProp::MemoCow(self)
    }

    #[inline]
    fn into_text_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, &str)) -> FastOp {
        FastOp::memo_text(self, write)
    }
}

impl IntoTextProp<MemoStaticStrMarker> for Memo<&'static str> {
    #[inline]
    fn into_text_prop(self) -> TextProp {
        TextProp::MemoStaticStr(self)
    }

    #[inline]
    fn into_text_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, &str)) -> FastOp {
        FastOp::memo_text(self, write)
    }
}

impl IntoTextProp<FieldSignalMarker> for FieldSignal<String> {
    #[inline]
    fn into_text_prop(self) -> TextProp {
        TextProp::SignalString(self.read_only())
    }

    #[inline]
    fn into_text_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, &str)) -> FastOp {
        FastOp::signal_text(self.read_only(), write)
    }
}

impl IntoTextProp<FieldCowMarker> for FieldSignal<Cow<'static, str>> {
    #[inline]
    fn into_text_prop(self) -> TextProp {
        TextProp::SignalCow(self.read_only())
    }

    #[inline]
    fn into_text_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, &str)) -> FastOp {
        FastOp::signal_text(self.read_only(), write)
    }
}

impl IntoTextProp<CopyPropMarker> for CopyProp<String> {
    #[inline]
    fn into_text_prop(self) -> TextProp {
        if self.is_reactive() {
            TextProp::Derived(Box::new(move || Cow::Owned(self.get())))
        } else {
            TextProp::Static(Cow::Owned(self.get()))
        }
    }

    #[inline]
    fn into_text_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, &str)) -> FastOp {
        if self.is_reactive() {
            FastOp::fn_text(move || self.get(), write)
        } else {
            FastOp::from_text_prop(self.into_text_prop(), write)
        }
    }
}

impl IntoTextProp<CopyCowMarker> for CopyProp<Cow<'static, str>> {
    #[inline]
    fn into_text_prop(self) -> TextProp {
        if self.is_reactive() {
            TextProp::Derived(Box::new(move || self.get()))
        } else {
            TextProp::Static(self.get())
        }
    }

    #[inline]
    fn into_text_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, &str)) -> FastOp {
        if self.is_reactive() {
            FastOp::fn_text(move || self.get(), write)
        } else {
            FastOp::from_text_prop(self.into_text_prop(), write)
        }
    }
}

impl IntoTextProp<CopyStaticStrMarker> for CopyProp<&'static str> {
    #[inline]
    fn into_text_prop(self) -> TextProp {
        if self.is_reactive() {
            TextProp::Derived(Box::new(move || Cow::Borrowed(self.get())))
        } else {
            TextProp::Static(Cow::Borrowed(self.get()))
        }
    }

    #[inline]
    fn into_text_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, &str)) -> FastOp {
        if self.is_reactive() {
            FastOp::fn_text(move || self.get(), write)
        } else {
            FastOp::from_text_prop(self.into_text_prop(), write)
        }
    }
}

impl IntoTextProp<SharedAtomMarker> for SharedAtomHandle<String> {
    #[inline]
    fn into_text_prop(self) -> TextProp {
        TextProp::Derived(Box::new(move || Cow::Owned(self.get())))
    }

    #[inline]
    fn into_text_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, &str)) -> FastOp {
        FastOp::fn_text(move || self.get(), write)
    }
}

impl IntoTextProp<SharedSignalHandleMarker> for SharedSignalHandle<String> {
    #[inline]
    fn into_text_prop(self) -> TextProp {
        TextProp::Derived(Box::new(move || Cow::Owned(self.get())))
    }

    #[inline]
    fn into_text_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, &str)) -> FastOp {
        FastOp::fn_text(move || self.get(), write)
    }
}

impl IntoTextProp<SharedSignalOwnedMarker> for SharedSignal<String> {
    #[inline]
    fn into_text_prop(self) -> TextProp {
        let handle = OnceCell::new();
        TextProp::Derived(Box::new(move || {
            Cow::Owned(handle.get_or_init(|| self.subscribe()).get())
        }))
    }

    #[inline]
    fn into_text_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, &str)) -> FastOp {
        let handle = OnceCell::new();
        FastOp::fn_text(move || handle.get_or_init(|| self.subscribe()).get(), write)
    }
}

impl<S, F> IntoTextProp<FnTextMarker<S>> for F
where
    S: Into<Cow<'static, str>> + 'static,
    F: Fn() -> S + 'static,
{
    #[inline]
    fn into_text_prop(self) -> TextProp {
        TextProp::Derived(Box::new(move || self().into()))
    }

    #[inline]
    fn into_text_fast_op(self, write: fn(&mut Transaction<'_>, NodeId, &str)) -> FastOp {
        FastOp::fn_text(self, write)
    }
}
