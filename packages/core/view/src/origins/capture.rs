//! Dev-only (`origins` feature) repeatable input capture for `#[component]` via autoref
//! specialization, plus labelled slot placeholders for `AnyView` inputs.
//!
//! Zero bounds (`Clone`, `'static`) are added to user component signatures: concrete repeatable
//! props (`VariantCases` enums/bools, `Prop<T>`, `OptProp<T>`, `TextProp`, `OptTextProp`,
//! `AnyView`, `Option<AnyView>`, `Clone + 'static` values, signals, `Callback`, `ChildrenFn`)
//! are captured losslessly without eagerly evaluating `Prop::Derived` closures or bumping
//! `Rc`/`Arc` strong reference counts, while non-repeatable inputs (`FnOnce`, `Rc`/`Arc`,
//! non-`Clone` structs) fall back to [`FieldCapture::Missing`] for an honest data-only view.

use core::cell::Cell;
use std::borrow::Cow;
use std::rc::Rc;
use std::sync::Arc;

use nativeview_abi::{ColorRgba, FlexAlign};
use nativeview_engine::devtools::ComponentPageAxisInfo;
use nativeview_reactive::untrack;
use nativeview_style::{BorderStyle, TypedStyle, VariantCases};

use crate::modifier::ModifierList;
use crate::node::{Node, Text};
use crate::origins::Place;
use crate::prop::{OptProp, OptTextProp, Prop, TextProp};
use crate::view::AnyView;

thread_local! {
    static COMPONENT_PAGE_MOUNT_DEPTH: Cell<u32> = const { Cell::new(0) };
}

/// RAII guard active while the Component Page mounts preview instances of a component,
/// preventing those preview mounts from polluting the app's live component-use registry.
pub(crate) struct ComponentPageMountGuard;

impl ComponentPageMountGuard {
    #[inline]
    pub(crate) fn enter() -> Self {
        COMPONENT_PAGE_MOUNT_DEPTH.with(|d| d.set(d.get().saturating_add(1)));
        Self
    }
}

impl Drop for ComponentPageMountGuard {
    #[inline]
    fn drop(&mut self) {
        COMPONENT_PAGE_MOUNT_DEPTH.with(|d| d.set(d.get().saturating_sub(1)));
    }
}

/// Returns `true` while mounting preview instances inside the Component Page overlay.
#[doc(hidden)]
#[inline]
pub fn in_component_page_mount() -> bool {
    COMPONENT_PAGE_MOUNT_DEPTH.with(|d| d.get() > 0)
}

/// Wraps a rendered component view into [`AnyView`] without overwriting its recorded source places.
#[doc(hidden)]
#[inline]
pub fn wrap_rendered_view<V: crate::view::View + 'static>(view: V) -> AnyView {
    AnyView::passed_on(view)
}

/// One overrideable enum or boolean axis captured from a live `#[component]` mount.
#[derive(Clone)]
pub struct CapturedAxis {
    /// Zero-based index of the prop in the component's parameter list.
    pub prop_index: usize,
    /// Parameter name in the component signature.
    pub prop_name: &'static str,
    /// `true` for boolean props, `false` for multi-case enums.
    pub is_bool: bool,
    /// Canonical case names in declaration order.
    pub cases: Vec<&'static str>,
    /// Lazy reactive reader returning the currently active case index (`None` for unset `OptProp`).
    active_case_fn: Rc<dyn Fn() -> Option<usize>>,
}

impl core::fmt::Debug for CapturedAxis {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("CapturedAxis")
            .field("prop_index", &self.prop_index)
            .field("prop_name", &self.prop_name)
            .field("is_bool", &self.is_bool)
            .field("cases", &self.cases)
            .finish()
    }
}

impl CapturedAxis {
    /// Reads the currently active case index (subscribing reactively if backed by a signal,
    /// and returning `None` when an `OptProp` is unset).
    #[inline]
    pub fn active_case(&self) -> Option<usize> {
        (self.active_case_fn)()
    }

    /// Converts this axis into its DevTools wire summary without subscribing to signals.
    pub fn to_wire(&self) -> ComponentPageAxisInfo {
        ComponentPageAxisInfo {
            name: self.prop_name.to_owned(),
            is_bool: self.is_bool,
            cases: self.cases.iter().map(|&c| c.to_owned()).collect(),
            active_case: untrack(|| self.active_case()).map(|i| i as u32),
        }
    }
}

/// Repeatable factory function taking `(prop_index, case_index)` overrides and producing a fresh
/// [`AnyView`] of the captured component use.
pub type RepeatableComponentFactory = Rc<dyn Fn(&[(usize, usize)]) -> AnyView>;

/// First-mount / live-use capture record stored on [`crate::devtools::ComponentTrace`].
#[derive(Clone)]
pub struct CapturedComponentUse {
    /// Rust component name.
    pub name: &'static str,
    /// Definition location of the `#[component]` function.
    pub defined: Place,
    /// Call-site location where this use was constructed, if recorded.
    pub used: Option<Place>,
    /// Discovered overrideable axes (recipe enums, registered `VariantCases` enums, `bool`s).
    pub axes: Vec<CapturedAxis>,
    /// Non-repeatable parameter names that prevented constructing a repeatable factory.
    pub missing_inputs: Vec<&'static str>,
    /// Repeatable component renderer (`Some` iff `missing_inputs.is_empty()`).
    pub factory: Option<RepeatableComponentFactory>,
}

impl core::fmt::Debug for CapturedComponentUse {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("CapturedComponentUse")
            .field("name", &self.name)
            .field("defined", &self.defined)
            .field("used", &self.used)
            .field("axes", &self.axes)
            .field("missing_inputs", &self.missing_inputs)
            .field("repeatable", &self.factory.is_some())
            .finish()
    }
}

/// Result of capturing one component input field.
#[doc(hidden)]
pub enum FieldCapture<T> {
    /// Input can be reproduced arbitrarily many times, optionally overriding its variant axis.
    Repeatable {
        /// Discovered axis metadata if this field implements [`VariantCases`].
        axis: Option<CapturedAxis>,
        /// Produces a fresh `T` given an optional override case index for `axis`.
        make: Rc<dyn Fn(Option<usize>) -> T>,
    },
    /// Input is not repeatable (e.g. `FnOnce`, `Rc`/`Arc`, non-`Clone` struct).
    Missing(&'static str),
}

/// Single-slot wrapper enabling 6-level autoref specialization without requiring `&mut self`.
#[doc(hidden)]
pub struct Cap<T>(Cell<Option<T>>);

impl<T> Cap<T> {
    /// Wraps `value` for one-shot capture via `(&&&&&Cap::new(value)).nv_capture(idx, name)`.
    #[inline]
    pub fn new(value: T) -> Self {
        Self(Cell::new(Some(value)))
    }

    #[inline]
    fn take(&self) -> T {
        self.0.take().expect("Cap::nv_capture called once")
    }
}

/// Level 6 (highest priority): direct [`VariantCases`] enum or `bool` prop.
#[doc(hidden)]
pub trait CapL6Variant {
    type Inner;
    fn nv_capture(&self, prop_index: usize, name: &'static str) -> (Self::Inner, FieldCapture<Self::Inner>);
}

impl<T: VariantCases> CapL6Variant for &&&&&Cap<T> {
    type Inner = T;

    fn nv_capture(&self, prop_index: usize, name: &'static str) -> (T, FieldCapture<T>) {
        let val = self.take();
        let active_case = T::ALL.iter().position(|c| *c == val);
        let axis = CapturedAxis {
            prop_index,
            prop_name: name,
            is_bool: T::IS_BOOL,
            cases: T::ALL.iter().map(|c| c.case_name()).collect(),
            active_case_fn: Rc::new(move || active_case),
        };
        let make: Rc<dyn Fn(Option<usize>) -> T> =
            Rc::new(move |ov| ov.and_then(|idx| T::ALL.get(idx).copied()).unwrap_or(val));
        (val, FieldCapture::Repeatable { axis: Some(axis), make })
    }
}

/// Level 5: reactive `Prop<T>` or `OptProp<T>` where `T: VariantCases`.
///
/// Never evaluates `Prop::Derived` / `OptProp::Derived` closures eagerly during capture; instead
/// exposes a lazy reactive reader evaluated only when the Component Page inspects or renders.
#[doc(hidden)]
pub trait CapL5PropVariant {
    type Inner;
    fn nv_capture(&self, prop_index: usize, name: &'static str) -> (Self::Inner, FieldCapture<Self::Inner>);
}

impl<T: VariantCases> CapL5PropVariant for &&&&Cap<Prop<T>> {
    type Inner = Prop<T>;

    fn nv_capture(&self, prop_index: usize, name: &'static str) -> (Prop<T>, FieldCapture<Prop<T>>) {
        let (orig, repeater, reader) = split_prop_with_reader(self.take());
        let axis = CapturedAxis {
            prop_index,
            prop_name: name,
            is_bool: T::IS_BOOL,
            cases: T::ALL.iter().map(|c| c.case_name()).collect(),
            active_case_fn: Rc::new(move || {
                let cur = reader();
                T::ALL.iter().position(|c| *c == cur)
            }),
        };
        let make: Rc<dyn Fn(Option<usize>) -> Prop<T>> = Rc::new(move |ov| match ov
            .and_then(|idx| T::ALL.get(idx).copied())
        {
            Some(v) => Prop::Static(v),
            None => repeater(),
        });
        (orig, FieldCapture::Repeatable { axis: Some(axis), make })
    }
}

impl<T: VariantCases> CapL5PropVariant for &&&&Cap<OptProp<T>> {
    type Inner = OptProp<T>;

    fn nv_capture(
        &self,
        prop_index: usize,
        name: &'static str,
    ) -> (OptProp<T>, FieldCapture<OptProp<T>>) {
        let (orig, repeater, reader) = split_opt_prop_with_reader(self.take());
        let axis = CapturedAxis {
            prop_index,
            prop_name: name,
            is_bool: T::IS_BOOL,
            cases: T::ALL.iter().map(|c| c.case_name()).collect(),
            active_case_fn: Rc::new(move || {
                let cur = reader()?;
                T::ALL.iter().position(|c| *c == cur)
            }),
        };
        let make: Rc<dyn Fn(Option<usize>) -> OptProp<T>> = Rc::new(move |ov| match ov
            .and_then(|idx| T::ALL.get(idx).copied())
        {
            Some(v) => OptProp::Static(Some(v)),
            None => repeater(),
        });
        (orig, FieldCapture::Repeatable { axis: Some(axis), make })
    }
}

/// Level 4: built-in non-`Clone` view/prop types (`TextProp`, `OptTextProp`, `AnyView`,
/// `Option<AnyView>`, `ModifierList`) and reference-counted handles (`Rc`/`Arc`) whose strong
/// counts must never be perturbed by dev recording (preserving `Rc::try_unwrap` semantics).
#[doc(hidden)]
pub trait CapL4Special {
    type Inner;
    fn nv_capture(&self, prop_index: usize, name: &'static str) -> (Self::Inner, FieldCapture<Self::Inner>);
}

impl CapL4Special for &&&Cap<TextProp> {
    type Inner = TextProp;

    fn nv_capture(&self, _prop_index: usize, _name: &'static str) -> (TextProp, FieldCapture<TextProp>) {
        let (orig, repeater) = split_text_prop(self.take());
        (orig, FieldCapture::Repeatable { axis: None, make: Rc::new(move |_| repeater()) })
    }
}

impl CapL4Special for &&&Cap<OptTextProp> {
    type Inner = OptTextProp;

    fn nv_capture(
        &self,
        _prop_index: usize,
        _name: &'static str,
    ) -> (OptTextProp, FieldCapture<OptTextProp>) {
        let (orig, repeater) = split_opt_text_prop(self.take());
        (orig, FieldCapture::Repeatable { axis: None, make: Rc::new(move |_| repeater()) })
    }
}

impl CapL4Special for &&&Cap<AnyView> {
    type Inner = AnyView;

    fn nv_capture(&self, _prop_index: usize, name: &'static str) -> (AnyView, FieldCapture<AnyView>) {
        let orig = self.take();
        let was_empty = orig.is_empty();
        let make: Rc<dyn Fn(Option<usize>) -> AnyView> = Rc::new(move |_| {
            if was_empty {
                AnyView::empty()
            } else {
                placeholder_slot_view(name)
            }
        });
        (orig, FieldCapture::Repeatable { axis: None, make })
    }
}

impl CapL4Special for &&&Cap<Option<AnyView>> {
    type Inner = Option<AnyView>;

    fn nv_capture(
        &self,
        _prop_index: usize,
        name: &'static str,
    ) -> (Option<AnyView>, FieldCapture<Option<AnyView>>) {
        let orig = self.take();
        let had_view = orig.as_ref().is_some_and(|v| !v.is_empty());
        let make: Rc<dyn Fn(Option<usize>) -> Option<AnyView>> = Rc::new(move |_| {
            had_view.then(|| placeholder_slot_view(name))
        });
        (orig, FieldCapture::Repeatable { axis: None, make })
    }
}

impl CapL4Special for &&&Cap<ModifierList> {
    type Inner = ModifierList;

    fn nv_capture(
        &self,
        _prop_index: usize,
        name: &'static str,
    ) -> (ModifierList, FieldCapture<ModifierList>) {
        let orig = self.take();
        if orig.is_empty() {
            (
                orig,
                FieldCapture::Repeatable {
                    axis: None,
                    make: Rc::new(|_| ModifierList::new()),
                },
            )
        } else {
            (orig, FieldCapture::Missing(name))
        }
    }
}

macro_rules! impl_non_repeatable_ref {
    ($ty:ty) => {
        impl<T: ?Sized + 'static> CapL4Special for &&&Cap<$ty> {
            type Inner = $ty;
            fn nv_capture(&self, _: usize, name: &'static str) -> ($ty, FieldCapture<$ty>) {
                (self.take(), FieldCapture::Missing(name))
            }
        }
        impl<T: ?Sized + 'static> CapL4Special for &&&Cap<Option<$ty>> {
            type Inner = Option<$ty>;
            fn nv_capture(&self, _: usize, name: &'static str) -> (Option<$ty>, FieldCapture<Option<$ty>>) {
                let orig = self.take();
                if orig.is_none() {
                    (orig, FieldCapture::Repeatable { axis: None, make: Rc::new(|_| None) })
                } else {
                    (orig, FieldCapture::Missing(name))
                }
            }
        }
    };
}

impl_non_repeatable_ref!(Rc<T>);
impl_non_repeatable_ref!(Arc<T>);

/// Level 3: reactive `Prop<T>` / `OptProp<T>` where `T: Clone + 'static`.
#[doc(hidden)]
pub trait CapL3PropClone {
    type Inner;
    fn nv_capture(&self, prop_index: usize, name: &'static str) -> (Self::Inner, FieldCapture<Self::Inner>);
}

impl<T: Clone + 'static> CapL3PropClone for &&Cap<Prop<T>> {
    type Inner = Prop<T>;

    fn nv_capture(&self, _prop_index: usize, _name: &'static str) -> (Prop<T>, FieldCapture<Prop<T>>) {
        let (orig, repeater, _) = split_prop_with_reader(self.take());
        (orig, FieldCapture::Repeatable { axis: None, make: Rc::new(move |_| repeater()) })
    }
}

impl<T: Clone + 'static> CapL3PropClone for &&Cap<OptProp<T>> {
    type Inner = OptProp<T>;

    fn nv_capture(
        &self,
        _prop_index: usize,
        _name: &'static str,
    ) -> (OptProp<T>, FieldCapture<OptProp<T>>) {
        let (orig, repeater, _) = split_opt_prop_with_reader(self.take());
        (orig, FieldCapture::Repeatable { axis: None, make: Rc::new(move |_| repeater()) })
    }
}

/// Level 2: any `Clone + 'static` value (signals, memos, callbacks, `ChildrenFn`, scalars,
/// strings, owned structs/enums).
#[doc(hidden)]
pub trait CapL2Clone {
    type Inner;
    fn nv_capture(&self, prop_index: usize, name: &'static str) -> (Self::Inner, FieldCapture<Self::Inner>);
}

impl<T: Clone + 'static> CapL2Clone for &Cap<T> {
    type Inner = T;

    fn nv_capture(&self, _prop_index: usize, _name: &'static str) -> (T, FieldCapture<T>) {
        let val = self.take();
        let cloned = val.clone();
        (
            val,
            FieldCapture::Repeatable {
                axis: None,
                make: Rc::new(move |_| cloned.clone()),
            },
        )
    }
}

/// Level 1 (blanket fallback): any non-repeatable type (e.g. `FnOnce`, non-`Clone` struct).
#[doc(hidden)]
pub trait CapL1Fallback {
    type Inner;
    fn nv_capture(&self, prop_index: usize, name: &'static str) -> (Self::Inner, FieldCapture<Self::Inner>);
}

impl<T> CapL1Fallback for Cap<T> {
    type Inner = T;

    fn nv_capture(&self, _prop_index: usize, name: &'static str) -> (T, FieldCapture<Self::Inner>) {
        (self.take(), FieldCapture::Missing(name))
    }
}

/// Builds a clean labelled slot placeholder for an [`AnyView`] input on repeated Component Page
/// instances (e.g. `children`, `icon`, `header`).
pub fn placeholder_slot_view(slot_name: &'static str) -> AnyView {
    let tid = format!("nv-comp-page-slot-{slot_name}");
    AnyView::passed_on(
        Node::new()
            .test_id(tid)
            .style(
                TypedStyle::new()
                    .flex_row()
                    .align_items(FlexAlign::Center)
                    .padding_xy(8.0, 4.0)
                    .border_radius(6.0)
                    .border_width(1.0)
                    .border_style(BorderStyle::Dashed)
                    .border_color(ColorRgba::rgba(148, 163, 184, 180))
                    .bg(ColorRgba::rgba(148, 163, 184, 28))
                    .font_size(11.0)
                    .text_color(ColorRgba::rgb(100, 116, 139)),
            )
            .child(Text(slot_name)),
    )
}

#[allow(clippy::type_complexity)]
fn split_prop_with_reader<T: Clone + 'static>(
    prop: Prop<T>,
) -> (Prop<T>, Rc<dyn Fn() -> Prop<T>>, Rc<dyn Fn() -> T>) {
    match prop {
        Prop::Static(v) => {
            let copy_rep = v.clone();
            let copy_read = v.clone();
            (
                Prop::Static(v),
                Rc::new(move || Prop::Static(copy_rep.clone())),
                Rc::new(move || copy_read.clone()),
            )
        }
        Prop::Signal(sig) => (
            Prop::Signal(sig),
            Rc::new(move || Prop::Signal(sig)),
            Rc::new(move || sig.get()),
        ),
        Prop::Derived(f) => {
            let shared: Rc<dyn Fn() -> T> = Rc::from(f);
            let f1 = Rc::clone(&shared);
            let orig = Prop::Derived(Box::new(move || f1()));
            let shared_rep = Rc::clone(&shared);
            let repeater: Rc<dyn Fn() -> Prop<T>> = Rc::new(move || {
                let f2 = Rc::clone(&shared_rep);
                Prop::Derived(Box::new(move || f2()))
            });
            (orig, repeater, shared)
        }
    }
}

#[allow(clippy::type_complexity)]
fn split_opt_prop_with_reader<T: Clone + 'static>(
    prop: OptProp<T>,
) -> (OptProp<T>, Rc<dyn Fn() -> OptProp<T>>, Rc<dyn Fn() -> Option<T>>) {
    match prop {
        OptProp::Static(v) => {
            let copy_rep = v.clone();
            let copy_read = v.clone();
            (
                OptProp::Static(v),
                Rc::new(move || OptProp::Static(copy_rep.clone())),
                Rc::new(move || copy_read.clone()),
            )
        }
        OptProp::Signal(sig) => (
            OptProp::Signal(sig),
            Rc::new(move || OptProp::Signal(sig)),
            Rc::new(move || sig.get()),
        ),
        OptProp::SignalSome(sig) => (
            OptProp::SignalSome(sig),
            Rc::new(move || OptProp::SignalSome(sig)),
            Rc::new(move || Some(sig.get())),
        ),
        OptProp::Derived(f) => {
            let shared: Rc<dyn Fn() -> Option<T>> = Rc::from(f);
            let f1 = Rc::clone(&shared);
            let orig = OptProp::Derived(Box::new(move || f1()));
            let shared_rep = Rc::clone(&shared);
            let repeater: Rc<dyn Fn() -> OptProp<T>> = Rc::new(move || {
                let f2 = Rc::clone(&shared_rep);
                OptProp::Derived(Box::new(move || f2()))
            });
            (orig, repeater, shared)
        }
    }
}

fn split_text_prop(prop: TextProp) -> (TextProp, Rc<dyn Fn() -> TextProp>) {
    match prop {
        TextProp::Static(c) => {
            let copy = c.clone();
            (TextProp::Static(c), Rc::new(move || TextProp::Static(copy.clone())))
        }
        TextProp::SignalFlat(s) => (TextProp::SignalFlat(s), Rc::new(move || TextProp::SignalFlat(s))),
        TextProp::SignalString(s) => {
            (TextProp::SignalString(s), Rc::new(move || TextProp::SignalString(s)))
        }
        TextProp::SignalCow(s) => (TextProp::SignalCow(s), Rc::new(move || TextProp::SignalCow(s))),
        TextProp::SignalStaticStr(s) => {
            (TextProp::SignalStaticStr(s), Rc::new(move || TextProp::SignalStaticStr(s)))
        }
        TextProp::MemoString(m) => {
            (TextProp::MemoString(m), Rc::new(move || TextProp::MemoString(m)))
        }
        TextProp::MemoCow(m) => (TextProp::MemoCow(m), Rc::new(move || TextProp::MemoCow(m))),
        TextProp::MemoStaticStr(m) => {
            (TextProp::MemoStaticStr(m), Rc::new(move || TextProp::MemoStaticStr(m)))
        }
        TextProp::Derived(f) => {
            let shared: Rc<dyn Fn() -> Cow<'static, str>> = Rc::from(f);
            let f1 = Rc::clone(&shared);
            let orig = TextProp::Derived(Box::new(move || f1()));
            let repeater: Rc<dyn Fn() -> TextProp> = Rc::new(move || {
                let f2 = Rc::clone(&shared);
                TextProp::Derived(Box::new(move || f2()))
            });
            (orig, repeater)
        }
    }
}

fn split_opt_text_prop(prop: OptTextProp) -> (OptTextProp, Rc<dyn Fn() -> OptTextProp>) {
    match prop {
        OptTextProp::Static(c) => {
            let copy = c.clone();
            (OptTextProp::Static(c), Rc::new(move || OptTextProp::Static(copy.clone())))
        }
        OptTextProp::SignalFlat(s) => {
            (OptTextProp::SignalFlat(s), Rc::new(move || OptTextProp::SignalFlat(s)))
        }
        OptTextProp::SignalString(s) => {
            (OptTextProp::SignalString(s), Rc::new(move || OptTextProp::SignalString(s)))
        }
        OptTextProp::SignalOptString(s) => {
            (OptTextProp::SignalOptString(s), Rc::new(move || OptTextProp::SignalOptString(s)))
        }
        OptTextProp::SignalCow(s) => {
            (OptTextProp::SignalCow(s), Rc::new(move || OptTextProp::SignalCow(s)))
        }
        OptTextProp::SignalOptCow(s) => {
            (OptTextProp::SignalOptCow(s), Rc::new(move || OptTextProp::SignalOptCow(s)))
        }
        OptTextProp::SignalStaticStr(s) => {
            (OptTextProp::SignalStaticStr(s), Rc::new(move || OptTextProp::SignalStaticStr(s)))
        }
        OptTextProp::SignalOptStaticStr(s) => (
            OptTextProp::SignalOptStaticStr(s),
            Rc::new(move || OptTextProp::SignalOptStaticStr(s)),
        ),
        OptTextProp::MemoString(m) => {
            (OptTextProp::MemoString(m), Rc::new(move || OptTextProp::MemoString(m)))
        }
        OptTextProp::MemoOptString(m) => {
            (OptTextProp::MemoOptString(m), Rc::new(move || OptTextProp::MemoOptString(m)))
        }
        OptTextProp::MemoCow(m) => {
            (OptTextProp::MemoCow(m), Rc::new(move || OptTextProp::MemoCow(m)))
        }
        OptTextProp::MemoOptCow(m) => {
            (OptTextProp::MemoOptCow(m), Rc::new(move || OptTextProp::MemoOptCow(m)))
        }
        OptTextProp::MemoStaticStr(m) => {
            (OptTextProp::MemoStaticStr(m), Rc::new(move || OptTextProp::MemoStaticStr(m)))
        }
        OptTextProp::MemoOptStaticStr(m) => (
            OptTextProp::MemoOptStaticStr(m),
            Rc::new(move || OptTextProp::MemoOptStaticStr(m)),
        ),
        OptTextProp::Derived(f) => {
            let shared: Rc<dyn Fn() -> Option<Cow<'static, str>>> = Rc::from(f);
            let f1 = Rc::clone(&shared);
            let orig = OptTextProp::Derived(Box::new(move || f1()));
            let repeater: Rc<dyn Fn() -> OptTextProp> = Rc::new(move || {
                let f2 = Rc::clone(&shared);
                OptTextProp::Derived(Box::new(move || f2()))
            });
            (orig, repeater)
        }
    }
}
