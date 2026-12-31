//! Controlled text bindings that keep shared-handle writes at the prop boundary.

use nativeview_reactive::{
    CopyProp, FieldSignal, FlatStr, LocalSignal, Memo, ReadSignal, SharedAtomHandle, SharedSignal,
    SharedSignalHandle, Signal,
};
use nativeview_view::{
    IntoOptTextProp, OptTextProp, TextProp,
    markers::{FnOptTextMarker, FnTextMarker},
};

// The standard optional-text conversion erases both shared handles and
// field projections into Derived. Preserve direct writes at the prop boundary.
#[doc(hidden)]
#[derive(Default)]
pub struct MaskBinding {
    pub(super) text: OptTextProp,
    shared: bool,
}

impl MaskBinding {
    /// Wraps derived projections in a [`Memo`] so unrelated upstream mutations with equal output
    /// never invalidate pending edits or `user_owned`; direct signal handles (`LocalSignal`,
    /// `SharedSignal`, `FieldSignal`, `Signal<FlatStr>`) stay unwrapped so explicit same-value
    /// reassertions propagate to reconciliation.
    pub fn mount(self) -> OptTextProp {
        match self.text {
            OptTextProp::Derived(read) if !self.shared => OptTextProp::MemoOptCow(Memo::new(read)),
            other => other,
        }
    }
}

/// Returns `true` when `prop` is backed by a [`Memo`] (directly or via [`ReadSignal`]) whose
/// equal outputs are deduplicated across unrelated upstream mutations.
pub fn is_memo_prop(prop: &OptTextProp) -> bool {
    match prop {
        OptTextProp::MemoString(_)
        | OptTextProp::MemoOptString(_)
        | OptTextProp::MemoCow(_)
        | OptTextProp::MemoOptCow(_)
        | OptTextProp::MemoStaticStr(_)
        | OptTextProp::MemoOptStaticStr(_) => true,
        OptTextProp::SignalString(s) => s.is_memo(),
        OptTextProp::SignalOptString(s) => s.is_memo(),
        OptTextProp::SignalCow(s) => s.is_memo(),
        OptTextProp::SignalOptCow(s) => s.is_memo(),
        OptTextProp::SignalStaticStr(s) => s.is_memo(),
        OptTextProp::SignalOptStaticStr(s) => s.is_memo(),
        _ => false,
    }
}

// Keep conversion, subscription and ownership in IntoOptTextProp.
macro_rules! bindings {
    ($shared:literal; $($ty:ty),+ $(,)?) => {$(
        impl From<$ty> for MaskBinding {
            fn from(input: $ty) -> Self {
                Self { text: input.into_opt_text_prop(), shared: $shared }
            }
        }
    )+};
}

type Text = std::borrow::Cow<'static, str>;
bindings!(false; TextProp, OptTextProp, String, Option<String>, &'static str, Text, Signal<FlatStr>);
macro_rules! handles {
    ($($handle:ident),+) => {$(
        bindings!(false; $handle<String>, $handle<Option<String>>, $handle<Text>,
            $handle<Option<Text>>, $handle<&'static str>, $handle<Option<&'static str>>);
    )+};
}
handles!(LocalSignal, ReadSignal, Memo, CopyProp);
bindings!(false; FieldSignal<String>, FieldSignal<Option<String>>, FieldSignal<Text>, FieldSignal<Option<Text>>);
bindings!(true; SharedSignal<String>, SharedSignal<Option<String>>,
    SharedSignalHandle<String>, SharedSignalHandle<Option<String>>,
    SharedAtomHandle<String>, SharedAtomHandle<Option<String>>);

trait Projection {
    type Marker;
}
impl Projection for String {
    type Marker = FnTextMarker<Self>;
}
impl Projection for &'static str {
    type Marker = FnTextMarker<Self>;
}
impl Projection for Text {
    type Marker = FnTextMarker<Self>;
}
impl<S> Projection for Option<S> {
    type Marker = FnOptTextMarker<S>;
}

impl<F, R: Projection> From<F> for MaskBinding
where
    F: Fn() -> R + IntoOptTextProp<R::Marker>,
{
    fn from(read: F) -> Self {
        read.into_opt_text_prop().into()
    }
}

#[cfg(feature = "origins")]
impl nativeview_view::origins::template::LiveScalar for MaskBinding {
    fn from_live_expr(expr: &nativeview_view::__macro_support::LiveExpr) -> Result<Self, String> {
        use nativeview_view::origins::template::{LiveProp, LivePropL7TextProp};
        (&&&&&&LiveProp::<OptTextProp>::new())
            .nv_live_parse(expr)
            .map(Self::from)
    }
}
