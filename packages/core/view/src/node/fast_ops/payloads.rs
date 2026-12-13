//! Monomorphic [`FastPayload`] implementations stored inside [`super::FastOp`].

use std::borrow::Cow;

use nativeview_reactive::{FlatStr, Memo, ReadSignal, Signal};
use nativeview_store::{NodeId, Transaction};

use crate::prop::{
    memo_as_str, memo_opt_str, read_signal_as_str, read_signal_opt_str, OptProp, OptTextProp, Prop,
    TextProp,
};

use super::FastPayload;

pub(super) struct StaticCopy<T: Copy + 'static>(
    pub(super) T,
    pub(super) fn(&mut Transaction<'_>, NodeId, T),
);
impl<T: Copy + 'static> FastPayload for StaticCopy<T> {
    const IS_REACTIVE: bool = false;
    fn apply(&self, tx: &mut Transaction<'_>, node: NodeId) {
        (self.1)(tx, node, self.0);
    }
}

pub(super) struct SignalCopy<T: Copy + 'static>(
    pub(super) ReadSignal<T>,
    pub(super) fn(&mut Transaction<'_>, NodeId, T),
);
impl<T: Copy + 'static> FastPayload for SignalCopy<T> {
    const IS_REACTIVE: bool = true;
    fn apply(&self, tx: &mut Transaction<'_>, node: NodeId) {
        let v = self.0.with(|val| *val);
        (self.1)(tx, node, v);
    }
}

pub(super) struct MemoCopy<T: Copy + 'static>(
    pub(super) Memo<T>,
    pub(super) fn(&mut Transaction<'_>, NodeId, T),
);
impl<T: Copy + 'static> FastPayload for MemoCopy<T> {
    const IS_REACTIVE: bool = true;
    fn apply(&self, tx: &mut Transaction<'_>, node: NodeId) {
        let v = self.0.with(|val| *val);
        (self.1)(tx, node, v);
    }
}

pub(super) struct FnCopy<T: Copy + 'static, F: Fn() -> T + 'static>(
    pub(super) F,
    pub(super) fn(&mut Transaction<'_>, NodeId, T),
);
impl<T: Copy + 'static, F: Fn() -> T + 'static> FastPayload for FnCopy<T, F> {
    const IS_REACTIVE: bool = true;
    fn apply(&self, tx: &mut Transaction<'_>, node: NodeId) {
        let v = (self.0)();
        (self.1)(tx, node, v);
    }
}

pub(super) struct PropCopy<T: Copy + 'static>(
    pub(super) Prop<T>,
    pub(super) fn(&mut Transaction<'_>, NodeId, T),
);
impl<T: Copy + 'static> FastPayload for PropCopy<T> {
    const IS_REACTIVE: bool = true;
    fn apply(&self, tx: &mut Transaction<'_>, node: NodeId) {
        let v = self.0.get_reactive();
        (self.1)(tx, node, v);
    }
}

pub(super) struct SignalOptCopy<T: Copy + 'static>(
    pub(super) ReadSignal<Option<T>>,
    pub(super) fn(&mut Transaction<'_>, NodeId, Option<T>),
);
impl<T: Copy + 'static> FastPayload for SignalOptCopy<T> {
    const IS_REACTIVE: bool = true;
    fn apply(&self, tx: &mut Transaction<'_>, node: NodeId) {
        let v = self.0.with(|opt| *opt);
        (self.1)(tx, node, v);
    }
}

pub(super) struct SignalSomeCopy<T: Copy + 'static>(
    pub(super) ReadSignal<T>,
    pub(super) fn(&mut Transaction<'_>, NodeId, Option<T>),
);
impl<T: Copy + 'static> FastPayload for SignalSomeCopy<T> {
    const IS_REACTIVE: bool = true;
    fn apply(&self, tx: &mut Transaction<'_>, node: NodeId) {
        let v = self.0.with(|val| Some(*val));
        (self.1)(tx, node, v);
    }
}

pub(super) struct MemoOptCopy<T: Copy + 'static>(
    pub(super) Memo<Option<T>>,
    pub(super) fn(&mut Transaction<'_>, NodeId, Option<T>),
);
impl<T: Copy + 'static> FastPayload for MemoOptCopy<T> {
    const IS_REACTIVE: bool = true;
    fn apply(&self, tx: &mut Transaction<'_>, node: NodeId) {
        let v = self.0.with(|opt| *opt);
        (self.1)(tx, node, v);
    }
}

pub(super) struct MemoSomeCopy<T: Copy + 'static>(
    pub(super) Memo<T>,
    pub(super) fn(&mut Transaction<'_>, NodeId, Option<T>),
);
impl<T: Copy + 'static> FastPayload for MemoSomeCopy<T> {
    const IS_REACTIVE: bool = true;
    fn apply(&self, tx: &mut Transaction<'_>, node: NodeId) {
        let v = self.0.with(|val| Some(*val));
        (self.1)(tx, node, v);
    }
}

pub(super) struct OptPropCopy<T: Copy + 'static>(
    pub(super) OptProp<T>,
    pub(super) fn(&mut Transaction<'_>, NodeId, Option<T>),
);
impl<T: Copy + 'static> FastPayload for OptPropCopy<T> {
    const IS_REACTIVE: bool = true;
    fn apply(&self, tx: &mut Transaction<'_>, node: NodeId) {
        let v = self.0.get_reactive();
        (self.1)(tx, node, v);
    }
}

pub(super) struct StaticStr(
    pub(super) &'static str,
    pub(super) fn(&mut Transaction<'_>, NodeId, &str),
);
impl FastPayload for StaticStr {
    const IS_REACTIVE: bool = false;
    fn apply(&self, tx: &mut Transaction<'_>, node: NodeId) {
        (self.1)(tx, node, self.0);
    }
}

pub(super) struct StaticString(
    pub(super) String,
    pub(super) fn(&mut Transaction<'_>, NodeId, &str),
);
impl FastPayload for StaticString {
    const IS_REACTIVE: bool = false;
    fn apply(&self, tx: &mut Transaction<'_>, node: NodeId) {
        (self.1)(tx, node, self.0.as_str());
    }
}

pub(super) struct StaticCow(
    pub(super) Cow<'static, str>,
    pub(super) fn(&mut Transaction<'_>, NodeId, &str),
);
impl FastPayload for StaticCow {
    const IS_REACTIVE: bool = false;
    fn apply(&self, tx: &mut Transaction<'_>, node: NodeId) {
        (self.1)(tx, node, self.0.as_ref());
    }
}

pub(super) struct SignalFlatText(
    pub(super) Signal<FlatStr>,
    pub(super) fn(&mut Transaction<'_>, NodeId, &str),
);
impl FastPayload for SignalFlatText {
    const IS_REACTIVE: bool = true;
    fn apply(&self, tx: &mut Transaction<'_>, node: NodeId) {
        self.0.with_view(|s| (self.1)(tx, node, s));
    }
}

pub(super) struct SignalText<S: AsRef<str> + 'static>(
    pub(super) ReadSignal<S>,
    pub(super) fn(&mut Transaction<'_>, NodeId, &str),
);
impl<S: AsRef<str> + 'static> FastPayload for SignalText<S> {
    const IS_REACTIVE: bool = true;
    fn apply(&self, tx: &mut Transaction<'_>, node: NodeId) {
        read_signal_as_str(self.0, &mut |s| (self.1)(tx, node, s));
    }
}

pub(super) struct MemoText<S: AsRef<str> + 'static>(
    pub(super) Memo<S>,
    pub(super) fn(&mut Transaction<'_>, NodeId, &str),
);
impl<S: AsRef<str> + 'static> FastPayload for MemoText<S> {
    const IS_REACTIVE: bool = true;
    fn apply(&self, tx: &mut Transaction<'_>, node: NodeId) {
        memo_as_str(self.0, &mut |s| (self.1)(tx, node, s));
    }
}

pub(super) struct FnText<S: Into<Cow<'static, str>> + 'static, F: Fn() -> S + 'static>(
    pub(super) F,
    pub(super) fn(&mut Transaction<'_>, NodeId, &str),
);
impl<S: Into<Cow<'static, str>> + 'static, F: Fn() -> S + 'static> FastPayload for FnText<S, F> {
    const IS_REACTIVE: bool = true;
    fn apply(&self, tx: &mut Transaction<'_>, node: NodeId) {
        let s: Cow<'static, str> = (self.0)().into();
        (self.1)(tx, node, s.as_ref());
    }
}

pub(super) struct TextPropPayload(
    pub(super) TextProp,
    pub(super) fn(&mut Transaction<'_>, NodeId, &str),
);
impl FastPayload for TextPropPayload {
    const IS_REACTIVE: bool = true;
    fn apply(&self, tx: &mut Transaction<'_>, node: NodeId) {
        self.0.with_str_reactive_dyn(&mut |s| (self.1)(tx, node, s));
    }
}

pub(super) struct StaticOptSomeStr(
    pub(super) &'static str,
    pub(super) fn(&mut Transaction<'_>, NodeId, Option<&str>),
);
impl FastPayload for StaticOptSomeStr {
    const IS_REACTIVE: bool = false;
    fn apply(&self, tx: &mut Transaction<'_>, node: NodeId) {
        (self.1)(tx, node, Some(self.0));
    }
}

pub(super) struct StaticOptCow(
    pub(super) Option<Cow<'static, str>>,
    pub(super) fn(&mut Transaction<'_>, NodeId, Option<&str>),
);
impl FastPayload for StaticOptCow {
    const IS_REACTIVE: bool = false;
    fn apply(&self, tx: &mut Transaction<'_>, node: NodeId) {
        (self.1)(tx, node, self.0.as_deref());
    }
}

pub(super) struct SignalFlatOptText(
    pub(super) Signal<FlatStr>,
    pub(super) fn(&mut Transaction<'_>, NodeId, Option<&str>),
);
impl FastPayload for SignalFlatOptText {
    const IS_REACTIVE: bool = true;
    fn apply(&self, tx: &mut Transaction<'_>, node: NodeId) {
        self.0.with_view(|s| (self.1)(tx, node, Some(s)));
    }
}

pub(super) struct SignalSomeText<S: AsRef<str> + 'static>(
    pub(super) ReadSignal<S>,
    pub(super) fn(&mut Transaction<'_>, NodeId, Option<&str>),
);
impl<S: AsRef<str> + 'static> FastPayload for SignalSomeText<S> {
    const IS_REACTIVE: bool = true;
    fn apply(&self, tx: &mut Transaction<'_>, node: NodeId) {
        read_signal_as_str(self.0, &mut |s| (self.1)(tx, node, Some(s)));
    }
}

pub(super) struct SignalOptText<S: AsRef<str> + 'static>(
    pub(super) ReadSignal<Option<S>>,
    pub(super) fn(&mut Transaction<'_>, NodeId, Option<&str>),
);
impl<S: AsRef<str> + 'static> FastPayload for SignalOptText<S> {
    const IS_REACTIVE: bool = true;
    fn apply(&self, tx: &mut Transaction<'_>, node: NodeId) {
        read_signal_opt_str(self.0, &mut |opt| (self.1)(tx, node, opt));
    }
}

pub(super) struct MemoSomeText<S: AsRef<str> + 'static>(
    pub(super) Memo<S>,
    pub(super) fn(&mut Transaction<'_>, NodeId, Option<&str>),
);
impl<S: AsRef<str> + 'static> FastPayload for MemoSomeText<S> {
    const IS_REACTIVE: bool = true;
    fn apply(&self, tx: &mut Transaction<'_>, node: NodeId) {
        memo_as_str(self.0, &mut |s| (self.1)(tx, node, Some(s)));
    }
}

pub(super) struct MemoOptText<S: AsRef<str> + 'static>(
    pub(super) Memo<Option<S>>,
    pub(super) fn(&mut Transaction<'_>, NodeId, Option<&str>),
);
impl<S: AsRef<str> + 'static> FastPayload for MemoOptText<S> {
    const IS_REACTIVE: bool = true;
    fn apply(&self, tx: &mut Transaction<'_>, node: NodeId) {
        memo_opt_str(self.0, &mut |opt| (self.1)(tx, node, opt));
    }
}

pub(super) struct FnSomeText<S: Into<Cow<'static, str>> + 'static, F: Fn() -> S + 'static>(
    pub(super) F,
    pub(super) fn(&mut Transaction<'_>, NodeId, Option<&str>),
);
impl<S: Into<Cow<'static, str>> + 'static, F: Fn() -> S + 'static> FastPayload
    for FnSomeText<S, F>
{
    const IS_REACTIVE: bool = true;
    fn apply(&self, tx: &mut Transaction<'_>, node: NodeId) {
        let s: Cow<'static, str> = (self.0)().into();
        (self.1)(tx, node, Some(s.as_ref()));
    }
}

pub(super) struct FnOptText<S: Into<Cow<'static, str>> + 'static, F: Fn() -> Option<S> + 'static>(
    pub(super) F,
    pub(super) fn(&mut Transaction<'_>, NodeId, Option<&str>),
);
impl<S: Into<Cow<'static, str>> + 'static, F: Fn() -> Option<S> + 'static> FastPayload
    for FnOptText<S, F>
{
    const IS_REACTIVE: bool = true;
    fn apply(&self, tx: &mut Transaction<'_>, node: NodeId) {
        let opt: Option<Cow<'static, str>> = (self.0)().map(Into::into);
        (self.1)(tx, node, opt.as_deref());
    }
}

pub(super) struct OptTextPropPayload(
    pub(super) OptTextProp,
    pub(super) fn(&mut Transaction<'_>, NodeId, Option<&str>),
);
impl FastPayload for OptTextPropPayload {
    const IS_REACTIVE: bool = true;
    fn apply(&self, tx: &mut Transaction<'_>, node: NodeId) {
        self.0.with_str_reactive_dyn(&mut |s| (self.1)(tx, node, s));
    }
}
