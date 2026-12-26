//! Dev-only (`origins` feature) repeatable input capture for `#[component]` via autoref
//! specialization, plus labelled slot placeholders for `AnyView` inputs.
//!
//! Zero bounds (`Clone`, `'static`) are added to user component signatures: concrete repeatable
//! props (`VariantCases` enums/bools, `Prop<T>`, `OptProp<T>`, `TextProp`, `OptTextProp`,
//! `AnyView`, `Option<AnyView>`, `Clone + 'static` values, signals, `Callback`, `ChildrenFn`)
//! are captured losslessly without eagerly evaluating `Prop::Derived` closures or bumping
//! `Rc`/`Arc` strong reference counts, while non-repeatable inputs (`FnOnce`, `Rc`/`Arc`,
//! non-`Clone` structs) fall back to [`FieldCapture::Missing`] for an honest data-only view.

mod split;

use core::cell::Cell;
use std::rc::Rc;

use nativeview_abi::{ColorRgba, FlexAlign};
use nativeview_engine::devtools::ComponentPageAxisInfo;
use nativeview_reactive::{try_use_context, untrack};
use nativeview_style::{BorderStyle, RepeatableInput, TypedStyle, VariantCases};

use split::{
    split_opt_prop_with_reader, split_opt_text_prop, split_prop_with_reader, split_text_prop,
};
use crate::modifier::{ModifierFn, ModifierList};
use crate::node::{Node, Text};
use crate::origins::Place;
use crate::prop::{OptProp, OptTextProp, Prop, TextProp};
use crate::view::{AnyView, ChildrenFn};

impl RepeatableInput for ChildrenFn {}
impl RepeatableInput for ModifierFn {}

/// Ambient marker context installed on the Component Page overlay scope so dynamic children
/// mounted later (e.g. via `Show` / `For` / `Match` effects inside preview cells) are recognized
/// as preview mounts and never pollute the live app's `ComponentTrace` (`active_uses`).
#[derive(Clone, Copy)]
pub(crate) struct InComponentPagePreview;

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

/// Returns `true` while mounting preview instances (or their dynamic `Show`/`For` descendants)
/// inside the Component Page overlay.
#[doc(hidden)]
#[inline]
pub fn in_component_page_mount() -> bool {
    COMPONENT_PAGE_MOUNT_DEPTH.with(|d| d.get() > 0)
        || try_use_context::<InComponentPagePreview>().is_some()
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

/// Single-slot wrapper enabling 9-level autoref specialization without requiring `&mut self`.
#[doc(hidden)]
pub struct Cap<T>(Cell<Option<T>>);

impl<T> Cap<T> {
    /// Wraps `value` for one-shot capture via `(&&&&&&&&Cap::new(value)).nv_capture(idx, name)`.
    #[inline]
    pub fn new(value: T) -> Self {
        Self(Cell::new(Some(value)))
    }

    #[inline]
    fn take(&self) -> T {
        self.0.take().expect("Cap::nv_capture called once")
    }
}

/// Level 9 (highest priority): direct [`VariantCases`] enum or `bool` prop.
#[doc(hidden)]
pub trait CapL9Variant {
    type Inner;
    fn nv_capture(&self, prop_index: usize, name: &'static str) -> (Self::Inner, FieldCapture<Self::Inner>);
}

impl<T: VariantCases> CapL9Variant for &&&&&&&&Cap<T> {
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

/// Level 8: reactive `Prop<T>` or `OptProp<T>` where `T: VariantCases`.
///
/// Never evaluates `Prop::Derived` / `OptProp::Derived` closures eagerly during capture; instead
/// exposes a lazy reactive reader evaluated only when the Component Page inspects or renders.
#[doc(hidden)]
pub trait CapL8PropVariant {
    type Inner;
    fn nv_capture(&self, prop_index: usize, name: &'static str) -> (Self::Inner, FieldCapture<Self::Inner>);
}

impl<T: VariantCases> CapL8PropVariant for &&&&&&&Cap<Prop<T>> {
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

impl<T: VariantCases> CapL8PropVariant for &&&&&&&Cap<OptProp<T>> {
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

/// Level 7: concrete built-in non-`Copy` view/prop types (`TextProp`, `OptTextProp`, `AnyView`,
/// `Option<AnyView>`, `ModifierList`).
#[doc(hidden)]
pub trait CapL7Special {
    type Inner;
    fn nv_capture(&self, prop_index: usize, name: &'static str) -> (Self::Inner, FieldCapture<Self::Inner>);
}

impl CapL7Special for &&&&&&Cap<TextProp> {
    type Inner = TextProp;

    fn nv_capture(&self, _prop_index: usize, _name: &'static str) -> (TextProp, FieldCapture<TextProp>) {
        let (orig, repeater) = split_text_prop(self.take());
        (orig, FieldCapture::Repeatable { axis: None, make: Rc::new(move |_| repeater()) })
    }
}

impl CapL7Special for &&&&&&Cap<OptTextProp> {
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

impl CapL7Special for &&&&&&Cap<AnyView> {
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

impl CapL7Special for &&&&&&Cap<Option<AnyView>> {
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

impl CapL7Special for &&&&&&Cap<ModifierList> {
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

/// Level 6: reactive `Prop<T>` / `OptProp<T>` where `T: RepeatableInput`.
#[doc(hidden)]
pub trait CapL6RepeatableProp {
    type Inner;
    fn nv_capture(&self, prop_index: usize, name: &'static str) -> (Self::Inner, FieldCapture<Self::Inner>);
}

impl<T: RepeatableInput> CapL6RepeatableProp for &&&&&Cap<Prop<T>> {
    type Inner = Prop<T>;

    fn nv_capture(&self, _prop_index: usize, _name: &'static str) -> (Prop<T>, FieldCapture<Prop<T>>) {
        let (orig, repeater, _) = split_prop_with_reader(self.take());
        (orig, FieldCapture::Repeatable { axis: None, make: Rc::new(move |_| repeater()) })
    }
}

impl<T: RepeatableInput> CapL6RepeatableProp for &&&&&Cap<OptProp<T>> {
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

/// Level 5: explicitly opted-in [`RepeatableInput`] values (`String`, `Cow<'static, str>`,
/// `StyleSpec`, `TypedStyle`, `ChildrenFn`, `recipe!` `*Slots`, and `Option<T>` thereof).
#[doc(hidden)]
pub trait CapL5Repeatable {
    type Inner;
    fn nv_capture(&self, prop_index: usize, name: &'static str) -> (Self::Inner, FieldCapture<Self::Inner>);
}

impl<T: RepeatableInput> CapL5Repeatable for &&&&Cap<T> {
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

/// Level 4: reactive `Prop<T>` / `OptProp<T>` where `T: Copy + 'static` (zero heap clones).
#[doc(hidden)]
pub trait CapL4PropCopy {
    type Inner;
    fn nv_capture(&self, prop_index: usize, name: &'static str) -> (Self::Inner, FieldCapture<Self::Inner>);
}

impl<T: Copy + 'static> CapL4PropCopy for &&&Cap<Prop<T>> {
    type Inner = Prop<T>;

    fn nv_capture(&self, _prop_index: usize, _name: &'static str) -> (Prop<T>, FieldCapture<Prop<T>>) {
        let (orig, repeater, _) = split_prop_with_reader(self.take());
        (orig, FieldCapture::Repeatable { axis: None, make: Rc::new(move |_| repeater()) })
    }
}

impl<T: Copy + 'static> CapL4PropCopy for &&&Cap<OptProp<T>> {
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

/// Level 3: any `Copy + 'static` value (signals, memos, callbacks, scalars, handles, `Copy`
/// enums/structs — zero heap clones and never perturbs `Rc`/`Arc` strong counts).
#[doc(hidden)]
pub trait CapL3Copy {
    type Inner;
    fn nv_capture(&self, prop_index: usize, name: &'static str) -> (Self::Inner, FieldCapture<Self::Inner>);
}

impl<T: Copy + 'static> CapL3Copy for &&Cap<T> {
    type Inner = T;

    fn nv_capture(&self, _prop_index: usize, _name: &'static str) -> (T, FieldCapture<T>) {
        let val = self.take();
        (
            val,
            FieldCapture::Repeatable {
                axis: None,
                make: Rc::new(move |_| val),
            },
        )
    }
}

/// Level 2: unset `Option<T>::None` or `OptProp<T>::Static(None)` for any `T: 'static`
/// (repeatable with zero cloning when unset; marks `Missing` when `Some(...)` so unknown
/// non-`Copy` wrappers around `Rc`/`Arc` are never cloned).
#[doc(hidden)]
pub trait CapL2OptNone {
    type Inner;
    fn nv_capture(&self, prop_index: usize, name: &'static str) -> (Self::Inner, FieldCapture<Self::Inner>);
}

impl<T: 'static> CapL2OptNone for &Cap<Option<T>> {
    type Inner = Option<T>;

    fn nv_capture(
        &self,
        _prop_index: usize,
        name: &'static str,
    ) -> (Option<T>, FieldCapture<Option<T>>) {
        let orig = self.take();
        if orig.is_none() {
            (orig, FieldCapture::Repeatable { axis: None, make: Rc::new(|_| None) })
        } else {
            (orig, FieldCapture::Missing(name))
        }
    }
}

impl<T: 'static> CapL2OptNone for &Cap<OptProp<T>> {
    type Inner = OptProp<T>;

    fn nv_capture(
        &self,
        _prop_index: usize,
        name: &'static str,
    ) -> (OptProp<T>, FieldCapture<OptProp<T>>) {
        let orig = self.take();
        if matches!(orig, OptProp::Static(None)) {
            (
                orig,
                FieldCapture::Repeatable {
                    axis: None,
                    make: Rc::new(|_| OptProp::Static(None)),
                },
            )
        } else {
            (orig, FieldCapture::Missing(name))
        }
    }
}

/// Level 1 (blanket fallback): any non-repeatable type (`FnOnce`, `Rc`/`Arc`, arbitrary non-`Copy`
/// structs that may wrap `Rc`/`Arc`, `Vec`, etc.).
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
