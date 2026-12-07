//! Text prop conversion traits ([`IntoTextProp`] and [`IntoOptTextProp`]) covering static
//! `&'static str`, owned `String`, `Cow<'static, str>`, `Signal<FlatStr>`, reactive string
//! handles, and closures.

use std::borrow::Cow;
use std::cell::OnceCell;

use nativeview_reactive::{
    CopyProp, FieldSignal, FlatStr, LocalSignal, Memo, ReadSignal, SharedAtomHandle, SharedSignal,
    SharedSignalHandle, Signal,
};

use super::into::markers::*;
use super::{OptTextProp, TextProp};

// ===========================================================================
// IntoTextProp<M>
// ===========================================================================

/// Converts string literals (`&'static str`, 0 alloc), owned `String`, `Cow<'static, str>`,
/// `Signal<FlatStr>`, reactive string handles, or closures into [`TextProp`].
pub trait IntoTextProp<M> {
    /// Converts `self` into a required [`TextProp`].
    fn into_text_prop(self) -> TextProp;
}

impl IntoTextProp<IdentityMarker> for TextProp {
    #[inline]
    fn into_text_prop(self) -> TextProp {
        self
    }
}

impl IntoTextProp<StaticStrMarker> for &'static str {
    #[inline]
    fn into_text_prop(self) -> TextProp {
        TextProp::Static(Cow::Borrowed(self))
    }
}

impl IntoTextProp<OwnedStringMarker> for String {
    #[inline]
    fn into_text_prop(self) -> TextProp {
        TextProp::Static(Cow::Owned(self))
    }
}

impl IntoTextProp<CowStrMarker> for Cow<'static, str> {
    #[inline]
    fn into_text_prop(self) -> TextProp {
        TextProp::Static(self)
    }
}

impl IntoTextProp<FlatStrMarker> for Signal<FlatStr> {
    #[inline]
    fn into_text_prop(self) -> TextProp {
        TextProp::SignalFlat(self)
    }
}

impl IntoTextProp<LocalStringMarker> for LocalSignal<String> {
    #[inline]
    fn into_text_prop(self) -> TextProp {
        TextProp::SignalString(self.read_only())
    }
}

impl IntoTextProp<LocalCowMarker> for LocalSignal<Cow<'static, str>> {
    #[inline]
    fn into_text_prop(self) -> TextProp {
        TextProp::SignalCow(self.read_only())
    }
}

impl IntoTextProp<LocalStaticStrMarker> for LocalSignal<&'static str> {
    #[inline]
    fn into_text_prop(self) -> TextProp {
        TextProp::SignalStaticStr(self.read_only())
    }
}

impl IntoTextProp<ReadSignalMarker> for ReadSignal<String> {
    #[inline]
    fn into_text_prop(self) -> TextProp {
        TextProp::SignalString(self)
    }
}

impl IntoTextProp<ReadCowMarker> for ReadSignal<Cow<'static, str>> {
    #[inline]
    fn into_text_prop(self) -> TextProp {
        TextProp::SignalCow(self)
    }
}

impl IntoTextProp<ReadStaticStrMarker> for ReadSignal<&'static str> {
    #[inline]
    fn into_text_prop(self) -> TextProp {
        TextProp::SignalStaticStr(self)
    }
}

impl IntoTextProp<MemoMarker> for Memo<String> {
    #[inline]
    fn into_text_prop(self) -> TextProp {
        TextProp::MemoString(self)
    }
}

impl IntoTextProp<MemoCowMarker> for Memo<Cow<'static, str>> {
    #[inline]
    fn into_text_prop(self) -> TextProp {
        TextProp::MemoCow(self)
    }
}

impl IntoTextProp<MemoStaticStrMarker> for Memo<&'static str> {
    #[inline]
    fn into_text_prop(self) -> TextProp {
        TextProp::MemoStaticStr(self)
    }
}

impl IntoTextProp<FieldSignalMarker> for FieldSignal<String> {
    #[inline]
    fn into_text_prop(self) -> TextProp {
        TextProp::SignalString(self.read_only())
    }
}

impl IntoTextProp<FieldCowMarker> for FieldSignal<Cow<'static, str>> {
    #[inline]
    fn into_text_prop(self) -> TextProp {
        TextProp::SignalCow(self.read_only())
    }
}

impl IntoTextProp<CopyPropMarker> for CopyProp<String> {
    #[inline]
    fn into_text_prop(self) -> TextProp {
        TextProp::Derived(Box::new(move || Cow::Owned(self.get())))
    }
}

impl IntoTextProp<CopyCowMarker> for CopyProp<Cow<'static, str>> {
    #[inline]
    fn into_text_prop(self) -> TextProp {
        TextProp::Derived(Box::new(move || self.get()))
    }
}

impl IntoTextProp<CopyStaticStrMarker> for CopyProp<&'static str> {
    #[inline]
    fn into_text_prop(self) -> TextProp {
        TextProp::Derived(Box::new(move || Cow::Borrowed(self.get())))
    }
}

impl IntoTextProp<SharedAtomMarker> for SharedAtomHandle<String> {
    #[inline]
    fn into_text_prop(self) -> TextProp {
        TextProp::Derived(Box::new(move || Cow::Owned(self.get())))
    }
}

impl IntoTextProp<SharedSignalHandleMarker> for SharedSignalHandle<String> {
    #[inline]
    fn into_text_prop(self) -> TextProp {
        TextProp::Derived(Box::new(move || Cow::Owned(self.get())))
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
}

// ===========================================================================
// IntoOptTextProp<M>
// ===========================================================================

/// Converts strings, `Option<String>` (the **sole** `Option<_>` impl so bare `None` infers
/// cleanly), reactive string handles, or closures into [`OptTextProp`].
pub trait IntoOptTextProp<M> {
    /// Converts `self` into an optional [`OptTextProp`].
    fn into_opt_text_prop(self) -> OptTextProp;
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
    #[inline]
    fn into_opt_text_prop(self) -> OptTextProp {
        OptTextProp::Static(self.map(Cow::Owned))
    }
}

impl IntoOptTextProp<StaticStrMarker> for &'static str {
    #[inline]
    fn into_opt_text_prop(self) -> OptTextProp {
        OptTextProp::Static(Some(Cow::Borrowed(self)))
    }
}

impl IntoOptTextProp<OwnedStringMarker> for String {
    #[inline]
    fn into_opt_text_prop(self) -> OptTextProp {
        OptTextProp::Static(Some(Cow::Owned(self)))
    }
}

impl IntoOptTextProp<CowStrMarker> for Cow<'static, str> {
    #[inline]
    fn into_opt_text_prop(self) -> OptTextProp {
        OptTextProp::Static(Some(self))
    }
}

impl IntoOptTextProp<FlatStrMarker> for Signal<FlatStr> {
    #[inline]
    fn into_opt_text_prop(self) -> OptTextProp {
        OptTextProp::SignalFlat(self)
    }
}

impl IntoOptTextProp<LocalStringMarker> for LocalSignal<String> {
    #[inline]
    fn into_opt_text_prop(self) -> OptTextProp {
        OptTextProp::SignalString(self.read_only())
    }
}

impl IntoOptTextProp<LocalOptStringMarker> for LocalSignal<Option<String>> {
    #[inline]
    fn into_opt_text_prop(self) -> OptTextProp {
        OptTextProp::SignalOptString(self.read_only())
    }
}

impl IntoOptTextProp<LocalCowMarker> for LocalSignal<Cow<'static, str>> {
    #[inline]
    fn into_opt_text_prop(self) -> OptTextProp {
        OptTextProp::SignalCow(self.read_only())
    }
}

impl IntoOptTextProp<LocalOptCowMarker> for LocalSignal<Option<Cow<'static, str>>> {
    #[inline]
    fn into_opt_text_prop(self) -> OptTextProp {
        OptTextProp::SignalOptCow(self.read_only())
    }
}

impl IntoOptTextProp<LocalStaticStrMarker> for LocalSignal<&'static str> {
    #[inline]
    fn into_opt_text_prop(self) -> OptTextProp {
        OptTextProp::SignalStaticStr(self.read_only())
    }
}

impl IntoOptTextProp<LocalOptStaticStrMarker> for LocalSignal<Option<&'static str>> {
    #[inline]
    fn into_opt_text_prop(self) -> OptTextProp {
        OptTextProp::SignalOptStaticStr(self.read_only())
    }
}

impl IntoOptTextProp<ReadSignalMarker> for ReadSignal<String> {
    #[inline]
    fn into_opt_text_prop(self) -> OptTextProp {
        OptTextProp::SignalString(self)
    }
}

impl IntoOptTextProp<ReadSignalOptMarker> for ReadSignal<Option<String>> {
    #[inline]
    fn into_opt_text_prop(self) -> OptTextProp {
        OptTextProp::SignalOptString(self)
    }
}

impl IntoOptTextProp<ReadCowMarker> for ReadSignal<Cow<'static, str>> {
    #[inline]
    fn into_opt_text_prop(self) -> OptTextProp {
        OptTextProp::SignalCow(self)
    }
}

impl IntoOptTextProp<ReadOptCowMarker> for ReadSignal<Option<Cow<'static, str>>> {
    #[inline]
    fn into_opt_text_prop(self) -> OptTextProp {
        OptTextProp::SignalOptCow(self)
    }
}

impl IntoOptTextProp<ReadStaticStrMarker> for ReadSignal<&'static str> {
    #[inline]
    fn into_opt_text_prop(self) -> OptTextProp {
        OptTextProp::SignalStaticStr(self)
    }
}

impl IntoOptTextProp<ReadOptStaticStrMarker> for ReadSignal<Option<&'static str>> {
    #[inline]
    fn into_opt_text_prop(self) -> OptTextProp {
        OptTextProp::SignalOptStaticStr(self)
    }
}

impl IntoOptTextProp<MemoMarker> for Memo<String> {
    #[inline]
    fn into_opt_text_prop(self) -> OptTextProp {
        OptTextProp::MemoString(self)
    }
}

impl IntoOptTextProp<MemoOptMarker> for Memo<Option<String>> {
    #[inline]
    fn into_opt_text_prop(self) -> OptTextProp {
        OptTextProp::MemoOptString(self)
    }
}

impl IntoOptTextProp<MemoCowMarker> for Memo<Cow<'static, str>> {
    #[inline]
    fn into_opt_text_prop(self) -> OptTextProp {
        OptTextProp::MemoCow(self)
    }
}

impl IntoOptTextProp<MemoOptCowMarker> for Memo<Option<Cow<'static, str>>> {
    #[inline]
    fn into_opt_text_prop(self) -> OptTextProp {
        OptTextProp::MemoOptCow(self)
    }
}

impl IntoOptTextProp<MemoStaticStrMarker> for Memo<&'static str> {
    #[inline]
    fn into_opt_text_prop(self) -> OptTextProp {
        OptTextProp::MemoStaticStr(self)
    }
}

impl IntoOptTextProp<MemoOptStaticStrMarker> for Memo<Option<&'static str>> {
    #[inline]
    fn into_opt_text_prop(self) -> OptTextProp {
        OptTextProp::MemoOptStaticStr(self)
    }
}

impl IntoOptTextProp<FieldSignalMarker> for FieldSignal<String> {
    #[inline]
    fn into_opt_text_prop(self) -> OptTextProp {
        OptTextProp::SignalString(self.read_only())
    }
}

impl IntoOptTextProp<FieldSignalOptMarker> for FieldSignal<Option<String>> {
    #[inline]
    fn into_opt_text_prop(self) -> OptTextProp {
        OptTextProp::SignalOptString(self.read_only())
    }
}

impl IntoOptTextProp<FieldCowMarker> for FieldSignal<Cow<'static, str>> {
    #[inline]
    fn into_opt_text_prop(self) -> OptTextProp {
        OptTextProp::SignalCow(self.read_only())
    }
}

impl IntoOptTextProp<FieldOptCowMarker> for FieldSignal<Option<Cow<'static, str>>> {
    #[inline]
    fn into_opt_text_prop(self) -> OptTextProp {
        OptTextProp::SignalOptCow(self.read_only())
    }
}

impl IntoOptTextProp<CopyPropMarker> for CopyProp<String> {
    #[inline]
    fn into_opt_text_prop(self) -> OptTextProp {
        OptTextProp::Derived(Box::new(move || Some(Cow::Owned(self.get()))))
    }
}

impl IntoOptTextProp<CopyPropOptMarker> for CopyProp<Option<String>> {
    #[inline]
    fn into_opt_text_prop(self) -> OptTextProp {
        OptTextProp::Derived(Box::new(move || self.get().map(Cow::Owned)))
    }
}

impl IntoOptTextProp<CopyCowMarker> for CopyProp<Cow<'static, str>> {
    #[inline]
    fn into_opt_text_prop(self) -> OptTextProp {
        OptTextProp::Derived(Box::new(move || Some(self.get())))
    }
}

impl IntoOptTextProp<CopyOptCowMarker> for CopyProp<Option<Cow<'static, str>>> {
    #[inline]
    fn into_opt_text_prop(self) -> OptTextProp {
        OptTextProp::Derived(Box::new(move || self.get()))
    }
}

impl IntoOptTextProp<CopyStaticStrMarker> for CopyProp<&'static str> {
    #[inline]
    fn into_opt_text_prop(self) -> OptTextProp {
        OptTextProp::Derived(Box::new(move || Some(Cow::Borrowed(self.get()))))
    }
}

impl IntoOptTextProp<CopyOptStaticStrMarker> for CopyProp<Option<&'static str>> {
    #[inline]
    fn into_opt_text_prop(self) -> OptTextProp {
        OptTextProp::Derived(Box::new(move || self.get().map(Cow::Borrowed)))
    }
}

impl IntoOptTextProp<SharedAtomMarker> for SharedAtomHandle<String> {
    #[inline]
    fn into_opt_text_prop(self) -> OptTextProp {
        OptTextProp::Derived(Box::new(move || Some(Cow::Owned(self.get()))))
    }
}

impl IntoOptTextProp<SharedAtomOptMarker> for SharedAtomHandle<Option<String>> {
    #[inline]
    fn into_opt_text_prop(self) -> OptTextProp {
        OptTextProp::Derived(Box::new(move || self.get().map(Cow::Owned)))
    }
}

impl IntoOptTextProp<SharedSignalHandleMarker> for SharedSignalHandle<String> {
    #[inline]
    fn into_opt_text_prop(self) -> OptTextProp {
        OptTextProp::Derived(Box::new(move || Some(Cow::Owned(self.get()))))
    }
}

impl IntoOptTextProp<SharedSignalHandleOptMarker> for SharedSignalHandle<Option<String>> {
    #[inline]
    fn into_opt_text_prop(self) -> OptTextProp {
        OptTextProp::Derived(Box::new(move || self.get().map(Cow::Owned)))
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
}

impl IntoOptTextProp<SharedSignalOwnedOptMarker> for SharedSignal<Option<String>> {
    #[inline]
    fn into_opt_text_prop(self) -> OptTextProp {
        let handle = OnceCell::new();
        OptTextProp::Derived(Box::new(move || {
            handle.get_or_init(|| self.subscribe()).get().map(Cow::Owned)
        }))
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
}
