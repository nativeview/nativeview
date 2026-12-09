//! Marker-parameterized conversion trait ([`IntoStyleSpecProp`]) for `.class(...)` props
//! accepting static [`IntoStyleSpec`] values (including [`StyleSpec`], [`TypedStyle`],
//! [`PackedStyle`], [`StyleList`], `Option`, and tuples), reactive handles, and reactive closures.

use std::cell::OnceCell;

use nativeview_reactive::{
    CopyProp, FieldSignal, LocalSignal, Memo, ReadSignal, SharedAtomHandle, SharedSignal,
    SharedSignalHandle,
};
use nativeview_style::{IntoStyleSpec, StyleSpec};

use super::into::markers::*;
use super::{OptProp, Prop};

/// Additional marker types used exclusively by [`IntoStyleSpecProp`].
pub mod style_markers {
    use core::marker::PhantomData;

    /// Marker for any static value implementing [`nativeview_style::IntoStyleSpec`].
    pub struct IntoStyleSpecMarker;
    /// Marker for lifting [`crate::OptProp<StyleSpec>`] into [`crate::Prop<StyleSpec>`].
    pub struct OptStyleSpecMarker;
    /// Marker for reactive closures returning any `S: IntoStyleSpec`.
    pub struct FnStyleSpecMarker<S>(PhantomData<fn() -> S>);
}

use style_markers::*;

/// Converts any static [`IntoStyleSpec`] value (such as [`StyleSpec`], `tw!(...)`, [`TypedStyle`],
/// [`PackedStyle`], [`StyleList`], `Option<S>`, or tuples up to 6 elements), reactive handle, or
/// `Fn() -> S` closure into a [`Prop<StyleSpec>`] for `.class(...)`.
pub trait IntoStyleSpecProp<M> {
    /// Converts `self` into a [`Prop<StyleSpec>`].
    fn into_style_spec_prop(self) -> Prop<StyleSpec>;
}

impl IntoStyleSpecProp<IdentityMarker> for Prop<StyleSpec> {
    #[inline]
    fn into_style_spec_prop(self) -> Prop<StyleSpec> {
        self
    }
}

impl IntoStyleSpecProp<OptStyleSpecMarker> for OptProp<StyleSpec> {
    #[inline]
    fn into_style_spec_prop(self) -> Prop<StyleSpec> {
        match self {
            OptProp::Static(Some(spec)) => Prop::Static(spec),
            OptProp::Static(None) => Prop::Static(StyleSpec::Empty),
            OptProp::SignalSome(sig) => Prop::Signal(sig),
            OptProp::MemoSome(memo) => Prop::Memo(memo),
            reactive => Prop::Derived(Box::new(move || reactive.get().unwrap_or(StyleSpec::Empty))),
        }
    }
}

impl<S: IntoStyleSpec> IntoStyleSpecProp<IntoStyleSpecMarker> for S {
    #[inline]
    fn into_style_spec_prop(self) -> Prop<StyleSpec> {
        Prop::Static(self.into_style_spec())
    }
}

impl IntoStyleSpecProp<LocalSignalMarker> for LocalSignal<StyleSpec> {
    #[inline]
    fn into_style_spec_prop(self) -> Prop<StyleSpec> {
        Prop::Signal(self.read_only())
    }
}

impl IntoStyleSpecProp<ReadSignalMarker> for ReadSignal<StyleSpec> {
    #[inline]
    fn into_style_spec_prop(self) -> Prop<StyleSpec> {
        Prop::Signal(self)
    }
}

impl IntoStyleSpecProp<MemoMarker> for Memo<StyleSpec> {
    #[inline]
    fn into_style_spec_prop(self) -> Prop<StyleSpec> {
        Prop::Memo(self)
    }
}

impl IntoStyleSpecProp<FieldSignalMarker> for FieldSignal<StyleSpec> {
    #[inline]
    fn into_style_spec_prop(self) -> Prop<StyleSpec> {
        Prop::Signal(self.read_only())
    }
}

impl IntoStyleSpecProp<CopyPropMarker> for CopyProp<StyleSpec> {
    #[inline]
    fn into_style_spec_prop(self) -> Prop<StyleSpec> {
        Prop::Derived(Box::new(move || self.get()))
    }
}

impl IntoStyleSpecProp<SharedAtomMarker> for SharedAtomHandle<StyleSpec> {
    #[inline]
    fn into_style_spec_prop(self) -> Prop<StyleSpec> {
        Prop::Derived(Box::new(move || self.get()))
    }
}

impl IntoStyleSpecProp<SharedSignalHandleMarker> for SharedSignalHandle<StyleSpec> {
    #[inline]
    fn into_style_spec_prop(self) -> Prop<StyleSpec> {
        Prop::Derived(Box::new(move || self.get()))
    }
}

impl IntoStyleSpecProp<SharedSignalOwnedMarker> for SharedSignal<StyleSpec> {
    #[inline]
    fn into_style_spec_prop(self) -> Prop<StyleSpec> {
        let handle = OnceCell::new();
        Prop::Derived(Box::new(move || {
            handle.get_or_init(|| self.subscribe()).get()
        }))
    }
}

impl<S: IntoStyleSpec + 'static, F: Fn() -> S + 'static>
    IntoStyleSpecProp<FnStyleSpecMarker<S>> for F
{
    #[inline]
    fn into_style_spec_prop(self) -> Prop<StyleSpec> {
        Prop::Derived(Box::new(move || self().into_style_spec()))
    }
}
