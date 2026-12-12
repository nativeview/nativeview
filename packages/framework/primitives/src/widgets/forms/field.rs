//! Unstyled compound Field primitive (`field::{Root, Label, Control, Description, Error,
//! FieldContext, use_field_context}`).
//!
//! Automatically wires `id`, `aria-labelledby`, `aria-describedby`, `aria-invalid`, `required`,
//! and `disabled` across arbitrary input controls without monolithic prop-bags.

use std::borrow::Cow;

use nativeview_reactive::{provide_context, try_use_context, untrack, CopyProp};
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::tables::{AriaLive, AriaRole};
use nativeview_view::{
    component, AnyView, AriaProps, ModifierList, Node, OptProp, OptTextProp, Prop, View,
};

use crate::id::use_instance_id;

/// Shared accessibility & validation context for all parts of a [`Root`] form field.
#[derive(Clone)]
pub struct FieldContext {
    /// Control element ID (`for` / `id`).
    pub control_id: String,
    /// Label element ID (`aria-labelledby`).
    pub label_id: String,
    /// Description element ID (`aria-describedby`).
    pub description_id: String,
    /// Error message element ID (`aria-describedby` when invalid).
    pub error_id: String,
    /// Reactive invalid state.
    pub invalid: CopyProp<bool>,
    /// Reactive required state.
    pub required: CopyProp<bool>,
    /// Reactive disabled state.
    pub disabled: CopyProp<bool>,
}

impl FieldContext {
    /// Builds the space-separated `aria-describedby` token list (`description_id` + optional `error_id`).
    #[must_use]
    pub fn described_by(&self) -> String {
        if self.invalid.get() {
            format!("{} {}", self.description_id, self.error_id)
        } else {
            self.description_id.clone()
        }
    }
}

/// Returns the enclosing [`FieldContext`], if mounted inside a [`Root`] field.
#[inline]
pub fn use_field_context() -> Option<FieldContext> {
    try_use_context::<FieldContext>()
}

/// Root container providing shared ARIA IDs and reactive `invalid` / `required` / `disabled`
/// state to [`Label`], [`Control`], [`Description`], and [`Error`].
#[component]
pub fn Root(
    #[prop(default = false)] invalid: Prop<bool>,
    #[prop(default = false)] required: Prop<bool>,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(default)] id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let explicit = untrack(|| id.get()).map(Cow::into_owned);
    let base = use_instance_id("nv-field", explicit.as_deref());
    let nv_copy = nv_style.into_copy();
    provide_context(FieldContext {
        control_id: format!("{base}-control"),
        label_id: format!("{base}-label"),
        description_id: format!("{base}-description"),
        error_id: format!("{base}-error"),
        invalid: invalid.into_copy(),
        required: required.into_copy(),
        disabled: disabled.into_copy(),
    });

    let mut node = Node::new()
        .data_slot("field-root")
        .class(class)
        .with(with);
    if nv_copy.is_reactive() || untrack(|| nv_copy.get().is_some()) {
        node = node.style(move || nv_copy.get().unwrap_or_default());
    }
    node.child(children)
}

/// Accessible label bound to [`Control`] via `aria-labelledby`.
#[component]
pub fn Label(
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let ctx = use_field_context();
    let nv_copy = nv_style.into_copy();
    let mut node = Node::new()
        .data_slot("field-label")
        .class(class)
        .with(with);
    if let Some(c) = ctx {
        node = node.debug_id(c.label_id);
    }
    if nv_copy.is_reactive() || untrack(|| nv_copy.get().is_some()) {
        node = node.style(move || nv_copy.get().unwrap_or_default());
    }
    node.child(children)
}

/// Wrapper slot for the form control carrying `aria-labelledby`, `aria-describedby`, and
/// `aria-invalid`.
#[component]
pub fn Control(
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let ctx = use_field_context();
    let nv_copy = nv_style.into_copy();
    let mut aria = AriaProps::new();
    let mut cid = None;
    if let Some(c) = ctx {
        cid = Some(c.control_id.clone());
        let c_desc = c.clone();
        aria = aria
            .labelled_by(c.label_id)
            .described_by(move || Some(Cow::Owned(c_desc.described_by())))
            .invalid(move || c.invalid.get());
    }
    let mut node = Node::new()
        .data_slot("field-control")
        .aria(aria)
        .class(class)
        .with(with);
    if let Some(id) = cid {
        node = node.debug_id(id);
    }
    if nv_copy.is_reactive() || untrack(|| nv_copy.get().is_some()) {
        node = node.style(move || nv_copy.get().unwrap_or_default());
    }
    node.child(children)
}

/// Helper text description linked via `aria-describedby`.
#[component]
pub fn Description(
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let ctx = use_field_context();
    let nv_copy = nv_style.into_copy();
    let mut node = Node::new()
        .data_slot("field-description")
        .class(class)
        .with(with);
    if let Some(c) = ctx {
        node = node.debug_id(c.description_id);
    }
    if nv_copy.is_reactive() || untrack(|| nv_copy.get().is_some()) {
        node = node.style(move || nv_copy.get().unwrap_or_default());
    }
    node.child(children)
}

/// Validation error message region (`role="alert"`, `aria-live="assertive"`).
#[component]
pub fn Error(
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let ctx = use_field_context();
    let nv_copy = nv_style.into_copy();
    let mut node = Node::new()
        .data_slot("field-error")
        .aria(AriaProps::new().role(AriaRole::Alert).live(AriaLive::Assertive))
        .class(class)
        .with(with);
    if let Some(c) = ctx {
        node = node.debug_id(c.error_id);
    }
    if nv_copy.is_reactive() || untrack(|| nv_copy.get().is_some()) {
        node = node.style(move || nv_copy.get().unwrap_or_default());
    }
    node.child(children)
}
