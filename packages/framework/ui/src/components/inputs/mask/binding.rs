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
    /// Returns the underlying text prop and whether unchanged derived reads should be
    /// deduplicated outside an active edit flush or held IME write.
    pub fn mount(self) -> (OptTextProp, bool) {
        let is_derived = matches!(self.text, OptTextProp::Derived(_)) && !self.shared;
        (self.text, is_derived)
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
