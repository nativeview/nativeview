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
mod traits;

pub use traits::{
    CapL1Fallback, CapL2OptNone, CapL3Copy, CapL4PropCopy, CapL5Repeatable, CapL6RepeatableProp,
    CapL7Special, CapL8PropVariant, CapL9Variant,
};

use core::cell::Cell;
use std::rc::Rc;

use nativeview_abi::{ColorRgba, FlexAlign};
use nativeview_engine::devtools::ComponentPageAxisInfo;
use nativeview_reactive::{try_use_context, untrack};
use nativeview_style::{BorderStyle, RepeatableInput, TypedStyle};

use crate::modifier::ModifierFn;
use crate::node::{Node, Text};
use crate::origins::Place;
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

/// Zero-based parameter index of a captured `#[component]` prop.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PropIndex(pub usize);

impl PropIndex {
    /// Returns the parameter index as `usize`.
    #[inline(always)]
    pub const fn as_usize(self) -> usize {
        self.0
    }
}

/// One overrideable enum or boolean axis captured from a live `#[component]` mount.
#[derive(Clone)]
pub struct CapturedAxis {
    /// Zero-based index of the prop in the component's parameter list.
    pub prop_index: PropIndex,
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
    pub(super) fn take(&self) -> T {
        self.0.take().expect("Cap::nv_capture called once")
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
