//! Unstyled compound Field primitive (`field::{Root, Label, Control, Description, Error,
//! FieldContext, use_field_context}`).
//!
//! Automatically wires `id`, `aria-labelledby` (only when [`Label`] is mounted),
//! `aria-describedby` (including `description_id` only when [`Description`] is mounted and
//! `error_id` only when [`Error`] is mounted), `aria-invalid`, `aria-required`, and
//! `Interaction::disabled` across arbitrary form controls.

use std::borrow::Cow;

use nativeview_reactive::{
    on_cleanup, provide_context, try_use_context, untrack, CopyProp, LocalSignal,
};
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::tables::{AriaLive, AriaRole, Interaction};
use nativeview_view::{
    component, table_effect, AnyModifier, AnyView, AriaProps, ChildrenFn, ModifierList, Node,
    OptProp, OptTextProp, Prop, Show, View,
};

use crate::id::use_instance_id;

/// Shared accessibility & validation context for all parts of a [`Root`] form field.
#[derive(Clone)]
pub struct FieldContext {
    /// Control element ID (`for` / `id`).
    pub control_id: String,
    /// Label element ID (`aria-labelledby`).
    pub label_id: String,
    /// Description element ID (`aria-describedby` when [`Description`] is mounted).
    pub description_id: String,
    /// Error message element ID (`aria-describedby` when `invalid` is `true`).
    pub error_id: String,
    /// Reactive invalid state.
    pub invalid: CopyProp<bool>,
    /// Reactive required state.
    pub required: CopyProp<bool>,
    /// Reactive disabled state.
    pub disabled: CopyProp<bool>,
    label_count: LocalSignal<u32>,
    description_count: LocalSignal<u32>,
    error_count: LocalSignal<u32>,
}

impl FieldContext {
    /// Returns `true` while at least one [`Label`] is mounted inside this field.
    #[inline]
    pub fn has_label(&self) -> bool {
        self.label_count.get() > 0
    }

    /// Returns `true` while at least one [`Description`] is mounted inside this field.
    #[inline]
    pub fn has_description(&self) -> bool {
        self.description_count.get() > 0
    }

    /// Returns `true` while at least one [`Error`] is mounted inside this field.
    #[inline]
    pub fn has_error(&self) -> bool {
        self.error_count.get() > 0
    }

    /// Returns `label_id` for `aria-labelledby` only while a [`Label`] is actually mounted.
    #[must_use]
    pub fn labelled_by(&self) -> Option<String> {
        self.has_label().then(|| self.label_id.clone())
    }

    /// Builds the space-separated `aria-describedby` token list, including `description_id` only
    /// when a [`Description`] is mounted and `error_id` only when an [`Error`] is mounted.
    #[must_use]
    pub fn described_by(&self) -> Option<String> {
        let has_desc = self.has_description();
        let has_err = self.has_error();
        match (has_desc, has_err) {
            (true, true) => Some(format!("{} {}", self.description_id, self.error_id)),
            (true, false) => Some(self.description_id.clone()),
            (false, true) => Some(self.error_id.clone()),
            (false, false) => None,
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
    #[prop(default)] test_id: OptTextProp,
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
        label_count: LocalSignal::new(0),
        description_count: LocalSignal::new(0),
        error_count: LocalSignal::new(0),
    });

    let mut node = Node::new()
        .test_id(test_id)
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
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let ctx = use_field_context();
    let nv_copy = nv_style.into_copy();
    let mut node = Node::new()
        .test_id(test_id)
        .data_slot("field-label")
        .class(class)
        .with(with);
    if let Some(c) = ctx {
        let count = c.label_count;
        let next = untrack(|| count.get()).saturating_add(1);
        count.set(next);
        on_cleanup(move || {
            if count.is_alive() {
                count.with_mut(|n| *n = n.saturating_sub(1));
            }
        });
        node = node.debug_id(c.label_id);
    }
    if nv_copy.is_reactive() || untrack(|| nv_copy.get().is_some()) {
        node = node.style(move || nv_copy.get().unwrap_or_default());
    }
    node.child(children)
}

/// Wrapper slot for the form control carrying `aria-labelledby`, `aria-describedby`,
/// `aria-invalid`, `aria-required`, and `Interaction::disabled`.
#[component]
pub fn Control(
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let ctx = use_field_context();
    let nv_copy = nv_style.into_copy();
    let mut aria = AriaProps::new();
    let mut cid = None;
    let mut mods = ModifierList::new();
    if let Some(c) = ctx {
        cid = Some(c.control_id.clone());
        let c_lbl = c.clone();
        let c_desc = c.clone();
        let inv = c.invalid;
        let req = c.required;
        let dis = c.disabled;
        aria = aria
            .labelled_by(move || c_lbl.labelled_by().map(Cow::Owned))
            .described_by(move || c_desc.described_by().map(Cow::Owned))
            .invalid(move || inv.get())
            .required(move || req.get());
        let dis_prop = Prop::Derived(Box::new(move || dis.get()));
        mods.push(AnyModifier::new(table_effect(
            dis_prop,
            move |tx, node, d: &bool| {
                tx.edit::<Interaction>(node).disabled(*d);
            },
        )));
    }
    mods.extend_list(with);

    let mut node = Node::new()
        .test_id(test_id)
        .data_slot("field-control")
        .aria(aria)
        .class(class)
        .with(mods);
    if let Some(id) = cid {
        node = node.debug_id(id);
    }
    if nv_copy.is_reactive() || untrack(|| nv_copy.get().is_some()) {
        node = node.style(move || nv_copy.get().unwrap_or_default());
    }
    node.child(children)
}

/// Helper text description linked via `aria-describedby` while mounted.
#[component]
pub fn Description(
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let ctx = use_field_context();
    let nv_copy = nv_style.into_copy();
    let mut node = Node::new()
        .test_id(test_id)
        .data_slot("field-description")
        .class(class)
        .with(with);
    if let Some(c) = ctx {
        let count = c.description_count;
        let next = untrack(|| count.get()).saturating_add(1);
        count.set(next);
        on_cleanup(move || {
            if count.is_alive() {
                count.with_mut(|n| *n = n.saturating_sub(1));
            }
        });
        node = node.debug_id(c.description_id);
    }
    if nv_copy.is_reactive() || untrack(|| nv_copy.get().is_some()) {
        node = node.style(move || nv_copy.get().unwrap_or_default());
    }
    node.child(children)
}

/// Validation error message region (`role="alert"`, `aria-live="assertive"`), mounted only when
/// the enclosing [`Root`] field has `invalid == true`.
#[component]
pub fn Error(
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    children: ChildrenFn,
) -> impl View {
    let ctx = use_field_context();
    let tid_copy = test_id.into_copy();
    let class_copy = class.into_copy();
    let nv_copy = nv_style.into_copy();
    let is_invalid = Prop::Derived(Box::new({
        let ctx = ctx.clone();
        move || ctx.as_ref().is_some_and(|c| c.invalid.get())
    }));

    Show::new(is_invalid, move || {
        let mut node = Node::new()
            .test_id(move || tid_copy.get())
            .data_slot("field-error")
            .aria(AriaProps::new().role(AriaRole::Alert).live(AriaLive::Assertive))
            .class(move || class_copy.get());
        if let Some(c) = ctx.as_ref() {
            let count = c.error_count;
            let next = untrack(|| count.get()).saturating_add(1);
            count.set(next);
            on_cleanup(move || {
                if count.is_alive() {
                    count.with_mut(|n| *n = n.saturating_sub(1));
                }
            });
            node = node.debug_id(c.error_id.clone());
        }
        if nv_copy.is_reactive() || untrack(|| nv_copy.get().is_some()) {
            node = node.style(move || nv_copy.get().unwrap_or_default());
        }
        node.child(children.call())
    })
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use nativeview_abi::{FrameId, SurfaceId};
    use nativeview_backend_headless::HeadlessBackend;
    use nativeview_reactive::Signal;
    use nativeview_tables::tables::{Accessibility, AriaRelations, Interaction};
    use nativeview_tables::TestIdExt;
    use nativeview_view::{ReactiveSurface, Text};

    use super::*;

    fn described_by_of(surface: &ReactiveSurface, test_id: &str) -> Option<String> {
        let node = surface.store().get_by_test_id(test_id).ok()?;
        let a11y = surface.store().try_row::<Accessibility>(node)?;
        let rel = surface.store().resource::<AriaRelations>(a11y.relations())?;
        let d = rel.described_by();
        (!d.is_empty()).then(|| d.to_owned())
    }

    fn labelled_by_of(surface: &ReactiveSurface, test_id: &str) -> Option<String> {
        let node = surface.store().get_by_test_id(test_id).ok()?;
        let a11y = surface.store().try_row::<Accessibility>(node)?;
        let rel = surface.store().resource::<AriaRelations>(a11y.relations())?;
        let l = rel.labelled_by();
        (!l.is_empty()).then(|| l.to_owned())
    }

    #[test]
    fn field_wires_required_disabled_mounted_description_and_conditional_error() {
        let inv_slot: Rc<Cell<Option<Signal<bool>>>> = Rc::new(Cell::new(None));
        let req_slot: Rc<Cell<Option<Signal<bool>>>> = Rc::new(Cell::new(None));
        let dis_slot: Rc<Cell<Option<Signal<bool>>>> = Rc::new(Cell::new(None));
        let desc_slot: Rc<Cell<Option<Signal<bool>>>> = Rc::new(Cell::new(None));

        let inv_cap = Rc::clone(&inv_slot);
        let req_cap = Rc::clone(&req_slot);
        let dis_cap = Rc::clone(&dis_slot);
        let desc_cap = Rc::clone(&desc_slot);

        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            let inv = Signal::new(false);
            let req = Signal::new(true);
            let dis = Signal::new(false);
            let desc = Signal::new(false);
            inv_cap.set(Some(inv));
            req_cap.set(Some(req));
            dis_cap.set(Some(dis));
            desc_cap.set(Some(desc));
            Root::builder()
                .id("email")
                .invalid(inv)
                .required(req)
                .disabled(dis)
                .children(AnyView::new((
                    Label::builder()
                        .test_id("f-label")
                        .children(AnyView::new(Text("Email")))
                        .build(),
                    Control::builder()
                        .test_id("f-ctrl")
                        .children(AnyView::new(Text("input")))
                        .build(),
                    Show::new(desc, move || {
                        Description::builder()
                            .test_id("f-desc")
                            .children(AnyView::new(Text("Work email")))
                            .build()
                    }),
                    Error::builder()
                        .test_id("f-err")
                        .children(ChildrenFn::new(|| Text("Invalid email")))
                        .build(),
                )))
                .build()
        });

        let mut headless = HeadlessBackend::new();
        surface.commit_to(FrameId(1), &mut headless).unwrap();

        let invalid = inv_slot.get().unwrap();
        let required = req_slot.get().unwrap();
        let disabled = dis_slot.get().unwrap();
        let show_desc = desc_slot.get().unwrap();

        // 1. Neither Description nor Error mounted -> aria-describedby is None; required=true, disabled=false.
        let ctrl = surface.store().get_by_test_id("f-ctrl").unwrap();
        let a11y = surface.store().try_row::<Accessibility>(ctrl).unwrap();
        assert!(a11y.required());
        assert!(!a11y.invalid());
        assert!(!surface.store().try_row::<Interaction>(ctrl).unwrap().disabled());
        assert_eq!(described_by_of(&surface, "f-ctrl"), None);
        assert!(surface.store().get_by_test_id("f-desc").is_err());
        assert!(surface.store().get_by_test_id("f-err").is_err());

        // 2. Mounting Description adds `email-description` to aria-describedby.
        surface.run_in_runtime(|| show_desc.set(true));
        surface.commit_to(FrameId(2), &mut headless).unwrap();
        assert!(surface.store().get_by_test_id("f-desc").is_ok());
        assert_eq!(
            described_by_of(&surface, "f-ctrl").as_deref(),
            Some("email-description")
        );

        // 3. Setting invalid=true and disabled=true mounts Error and updates ARIA + Interaction.
        surface.run_in_runtime(|| {
            invalid.set(true);
            disabled.set(true);
            required.set(false);
        });
        surface.commit_to(FrameId(3), &mut headless).unwrap();
        assert!(surface.store().get_by_test_id("f-err").is_ok());
        let a11y = surface.store().try_row::<Accessibility>(ctrl).unwrap();
        assert!(a11y.invalid());
        assert!(!a11y.required());
        assert!(surface.store().try_row::<Interaction>(ctrl).unwrap().disabled());
        assert_eq!(
            described_by_of(&surface, "f-ctrl").as_deref(),
            Some("email-description email-error")
        );

        // 4. Unmounting Description leaves only `email-error` in aria-describedby.
        surface.run_in_runtime(|| show_desc.set(false));
        surface.commit_to(FrameId(4), &mut headless).unwrap();
        assert!(surface.store().get_by_test_id("f-desc").is_err());
        assert_eq!(
            described_by_of(&surface, "f-ctrl").as_deref(),
            Some("email-error")
        );

        // 5. Clearing invalid unmounts Error and clears aria-describedby.
        surface.run_in_runtime(|| invalid.set(false));
        surface.commit_to(FrameId(5), &mut headless).unwrap();
        assert!(surface.store().get_by_test_id("f-err").is_err());
        assert_eq!(described_by_of(&surface, "f-ctrl"), None);
        assert_eq!(labelled_by_of(&surface, "f-ctrl").as_deref(), Some("email-label"));
    }

    #[test]
    fn field_omits_dangling_idrefs_when_label_or_error_not_mounted() {
        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || {
            Root::builder()
                .id("bare")
                .invalid(true)
                .children(AnyView::new(
                    Control::builder()
                        .test_id("bare-ctrl")
                        .children(AnyView::new(Text("input")))
                        .build(),
                ))
                .build()
        });
        let mut headless = HeadlessBackend::new();
        surface.commit_to(FrameId(1), &mut headless).unwrap();

        let ctrl = surface.store().get_by_test_id("bare-ctrl").unwrap();
        assert!(surface.store().try_row::<Accessibility>(ctrl).unwrap().invalid());
        assert_eq!(labelled_by_of(&surface, "bare-ctrl"), None);
        assert_eq!(described_by_of(&surface, "bare-ctrl"), None);
    }
}
