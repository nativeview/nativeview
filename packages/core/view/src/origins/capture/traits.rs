//! 9-level autoref specialization traits (`CapL9Variant`..`CapL1Fallback`) for repeatable
//! component-input capture (`origins` feature).

use std::rc::Rc;

use nativeview_style::{RepeatableInput, VariantCases};

use super::split::{
    split_opt_prop_with_reader, split_opt_text_prop, split_prop_with_reader, split_text_prop,
};
use super::{Cap, CapturedAxis, FieldCapture, PropIndex, placeholder_slot_view};
use crate::modifier::ModifierList;
use crate::prop::{OptProp, OptTextProp, Prop, TextProp};
use crate::view::AnyView;

/// Level 9 (highest priority): direct [`VariantCases`] enum or `bool` prop.
#[doc(hidden)]
pub trait CapL9Variant {
    type Inner;
    fn nv_capture(
        &self,
        prop_index: usize,
        name: &'static str,
    ) -> (Self::Inner, FieldCapture<Self::Inner>);
}

impl<T: VariantCases> CapL9Variant for &&&&&&&&Cap<T> {
    type Inner = T;

    fn nv_capture(&self, prop_index: usize, name: &'static str) -> (T, FieldCapture<T>) {
        let val = self.take();
        let active_case = T::ALL.iter().position(|c| *c == val);
        let axis = CapturedAxis {
            prop_index: PropIndex(prop_index),
            prop_name: name,
            is_bool: T::IS_BOOL,
            cases: T::ALL.iter().map(|c| c.case_name()).collect(),
            active_case_fn: Rc::new(move || active_case),
        };
        let make: Rc<dyn Fn(Option<usize>) -> T> =
            Rc::new(move |ov| ov.and_then(|idx| T::ALL.get(idx).copied()).unwrap_or(val));
        (
            val,
            FieldCapture::Repeatable {
                axis: Some(axis),
                make,
            },
        )
    }
}

/// Level 8: reactive `Prop<T>` or `OptProp<T>` where `T: VariantCases`.
///
/// Never evaluates `Prop::Derived` / `OptProp::Derived` closures eagerly during capture; instead
/// exposes a lazy reactive reader evaluated only when the Component Page inspects or renders.
#[doc(hidden)]
pub trait CapL8PropVariant {
    type Inner;
    fn nv_capture(
        &self,
        prop_index: usize,
        name: &'static str,
    ) -> (Self::Inner, FieldCapture<Self::Inner>);
}

impl<T: VariantCases> CapL8PropVariant for &&&&&&&Cap<Prop<T>> {
    type Inner = Prop<T>;

    fn nv_capture(
        &self,
        prop_index: usize,
        name: &'static str,
    ) -> (Prop<T>, FieldCapture<Prop<T>>) {
        let (orig, repeater, reader) = split_prop_with_reader(self.take());
        let axis = CapturedAxis {
            prop_index: PropIndex(prop_index),
            prop_name: name,
            is_bool: T::IS_BOOL,
            cases: T::ALL.iter().map(|c| c.case_name()).collect(),
            active_case_fn: Rc::new(move || {
                let cur = reader();
                T::ALL.iter().position(|c| *c == cur)
            }),
        };
        let make: Rc<dyn Fn(Option<usize>) -> Prop<T>> =
            Rc::new(
                move |ov| match ov.and_then(|idx| T::ALL.get(idx).copied()) {
                    Some(v) => Prop::Static(v),
                    None => repeater(),
                },
            );
        (
            orig,
            FieldCapture::Repeatable {
                axis: Some(axis),
                make,
            },
        )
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
            prop_index: PropIndex(prop_index),
            prop_name: name,
            is_bool: T::IS_BOOL,
            cases: T::ALL.iter().map(|c| c.case_name()).collect(),
            active_case_fn: Rc::new(move || {
                let cur = reader()?;
                T::ALL.iter().position(|c| *c == cur)
            }),
        };
        let make: Rc<dyn Fn(Option<usize>) -> OptProp<T>> =
            Rc::new(
                move |ov| match ov.and_then(|idx| T::ALL.get(idx).copied()) {
                    Some(v) => OptProp::Static(Some(v)),
                    None => repeater(),
                },
            );
        (
            orig,
            FieldCapture::Repeatable {
                axis: Some(axis),
                make,
            },
        )
    }
}

/// Level 7: concrete built-in non-`Copy` view/prop types (`TextProp`, `OptTextProp`, `AnyView`,
/// `Option<AnyView>`, `ModifierList`).
#[doc(hidden)]
pub trait CapL7Special {
    type Inner;
    fn nv_capture(
        &self,
        prop_index: usize,
        name: &'static str,
    ) -> (Self::Inner, FieldCapture<Self::Inner>);
}

impl CapL7Special for &&&&&&Cap<TextProp> {
    type Inner = TextProp;

    fn nv_capture(
        &self,
        _prop_index: usize,
        _name: &'static str,
    ) -> (TextProp, FieldCapture<TextProp>) {
        let (orig, repeater) = split_text_prop(self.take());
        (
            orig,
            FieldCapture::Repeatable {
                axis: None,
                make: Rc::new(move |_| repeater()),
            },
        )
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
        (
            orig,
            FieldCapture::Repeatable {
                axis: None,
                make: Rc::new(move |_| repeater()),
            },
        )
    }
}

impl CapL7Special for &&&&&&Cap<AnyView> {
    type Inner = AnyView;

    fn nv_capture(
        &self,
        _prop_index: usize,
        name: &'static str,
    ) -> (AnyView, FieldCapture<AnyView>) {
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
        let make: Rc<dyn Fn(Option<usize>) -> Option<AnyView>> =
            Rc::new(move |_| had_view.then(|| placeholder_slot_view(name)));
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
    fn nv_capture(
        &self,
        prop_index: usize,
        name: &'static str,
    ) -> (Self::Inner, FieldCapture<Self::Inner>);
}

impl<T: RepeatableInput> CapL6RepeatableProp for &&&&&Cap<Prop<T>> {
    type Inner = Prop<T>;

    fn nv_capture(
        &self,
        _prop_index: usize,
        _name: &'static str,
    ) -> (Prop<T>, FieldCapture<Prop<T>>) {
        let (orig, repeater, _) = split_prop_with_reader(self.take());
        (
            orig,
            FieldCapture::Repeatable {
                axis: None,
                make: Rc::new(move |_| repeater()),
            },
        )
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
        (
            orig,
            FieldCapture::Repeatable {
                axis: None,
                make: Rc::new(move |_| repeater()),
            },
        )
    }
}

/// Level 5: explicitly opted-in [`RepeatableInput`] values (`String`, `Cow<'static, str>`,
/// `StyleSpec`, `TypedStyle`, `ChildrenFn`, `recipe!` `*Slots`, and `Option<T>` thereof).
#[doc(hidden)]
pub trait CapL5Repeatable {
    type Inner;
    fn nv_capture(
        &self,
        prop_index: usize,
        name: &'static str,
    ) -> (Self::Inner, FieldCapture<Self::Inner>);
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
    fn nv_capture(
        &self,
        prop_index: usize,
        name: &'static str,
    ) -> (Self::Inner, FieldCapture<Self::Inner>);
}

impl<T: Copy + 'static> CapL4PropCopy for &&&Cap<Prop<T>> {
    type Inner = Prop<T>;

    fn nv_capture(
        &self,
        _prop_index: usize,
        _name: &'static str,
    ) -> (Prop<T>, FieldCapture<Prop<T>>) {
        let (orig, repeater, _) = split_prop_with_reader(self.take());
        (
            orig,
            FieldCapture::Repeatable {
                axis: None,
                make: Rc::new(move |_| repeater()),
            },
        )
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
        (
            orig,
            FieldCapture::Repeatable {
                axis: None,
                make: Rc::new(move |_| repeater()),
            },
        )
    }
}

/// Level 3: any `Copy + 'static` value (signals, memos, callbacks, scalars, handles, `Copy`
/// enums/structs — zero heap clones and never perturbs `Rc`/`Arc` strong counts).
#[doc(hidden)]
pub trait CapL3Copy {
    type Inner;
    fn nv_capture(
        &self,
        prop_index: usize,
        name: &'static str,
    ) -> (Self::Inner, FieldCapture<Self::Inner>);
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
    fn nv_capture(
        &self,
        prop_index: usize,
        name: &'static str,
    ) -> (Self::Inner, FieldCapture<Self::Inner>);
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
            (
                orig,
                FieldCapture::Repeatable {
                    axis: None,
                    make: Rc::new(|_| None),
                },
            )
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
    fn nv_capture(
        &self,
        prop_index: usize,
        name: &'static str,
    ) -> (Self::Inner, FieldCapture<Self::Inner>);
}

impl<T> CapL1Fallback for Cap<T> {
    type Inner = T;

    fn nv_capture(&self, _prop_index: usize, name: &'static str) -> (T, FieldCapture<Self::Inner>) {
        (self.take(), FieldCapture::Missing(name))
    }
}
