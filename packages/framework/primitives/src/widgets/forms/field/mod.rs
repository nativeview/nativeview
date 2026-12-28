//! Unstyled compound Field primitive (`field::{Root, Label, Control, Description, Error,
//! FieldContext, use_field_context}`).
//!
//! Automatically wires `id`, `aria-labelledby` (only when [`Label`] is mounted),
//! `aria-describedby` (including `description_id` only when [`Description`] is mounted and
//! `error_id` only when [`Error`] is mounted), `aria-invalid`, `aria-required`, and
//! `Interaction::disabled` across arbitrary form controls.

use std::borrow::Cow;

use nativeview_engine::focus_query::{
    is_focusable_node, is_subtree_closed_overlay, is_subtree_disabled,
};
use nativeview_engine::semantics::{
    SemanticStyleOracle, StaticSemanticOracle, resolve_effective_visibility_hidden,
};
use nativeview_reactive::{
    CopyProp, LocalSignal, create_effect_with_payload_in_scope, current_scope_id, on_cleanup,
    provide_context, try_use_context, untrack,
};
use nativeview_store::{MAX_TREE_DEPTH, NodeId, NodeStore};
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::tables::{
    AriaLive, AriaRole, Display, FocusRequestToken, Interaction, Overlay, OverlayFlags,
};
use nativeview_view::{
    AnyModifier, AnyView, AriaProps, ChildrenFn, ModifierList, Node, OptProp, OptTextProp, Prop,
    Show, View, component, table_effect, use_node_ref, with_mount_cx,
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
    /// When `true`, [`Description`] hides while invalid and an [`Error`] is mounted so only a
    /// single caption is visible and referenced by `aria-describedby`.
    pub single_caption: CopyProp<bool>,
    label_count: LocalSignal<u32>,
    description_count: LocalSignal<u32>,
    error_count: LocalSignal<u32>,
    focus_request: LocalSignal<u32>,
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

    /// Registers a mounted error region with the enclosing [`Root`] field so
    /// [`Self::described_by`] includes `self.error_id` for the lifetime of the current reactive
    /// scope, returning the `error_id` to attach via `.debug_id(...)`.
    pub fn mount_error_registration(&self) -> String {
        let count = self.error_count;
        count.set(untrack(|| count.get()).saturating_add(1));
        on_cleanup(move || {
            if count.is_alive() {
                count.with_mut(|n| *n = n.saturating_sub(1));
            }
        });
        self.error_id.clone()
    }

    /// Requests edge-triggered focus on this field's [`Control`] (or its first focusable
    /// interactive leaf descendant) via [`FocusRequestToken::next`]. Ignored while `disabled`.
    pub fn request_focus(&self) {
        if !untrack(|| self.disabled.get()) {
            self.focus_request
                .with_mut(|seq| *seq = seq.wrapping_add(1).max(1));
        }
    }

    /// Monotonic counter incremented each time focus is requested on this field's control.
    #[inline]
    pub fn focus_request_gen(&self) -> u32 {
        self.focus_request.get()
    }
    /// Returns `true` when [`Description`] should be visible (suppressed in `single_caption` mode
    /// while an [`Error`] is actively shown).
    #[inline]
    pub fn shows_description(&self) -> bool {
        self.has_description()
            && !(self.single_caption.get() && self.invalid.get() && self.has_error())
    }

    /// Builds the space-separated `aria-describedby` token list, including `description_id` only
    /// when a [`Description`] is visible and `error_id` only when an [`Error`] is mounted.
    #[must_use]
    pub fn described_by(&self) -> Option<String> {
        let has_desc = self.shows_description();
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
    #[prop(default = false)] single_caption: Prop<bool>,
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
        single_caption: single_caption.into_copy(),
        label_count: LocalSignal::new(0),
        description_count: LocalSignal::new(0),
        error_count: LocalSignal::new(0),
        focus_request: LocalSignal::new(0),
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
        count.set(untrack(|| count.get()).saturating_add(1));
        on_cleanup(move || {
            if count.is_alive() {
                count.with_mut(|n| *n = n.saturating_sub(1));
            }
        });
        let label_id = c.label_id.clone();
        node = node.debug_id(label_id).on_press(move |_| c.request_focus());
    }
    if nv_copy.is_reactive() || untrack(|| nv_copy.get().is_some()) {
        node = node.style(move || nv_copy.get().unwrap_or_default());
    }
    node.child(children)
}

fn first_focusable_target(store: &NodeStore, root: NodeId) -> Option<NodeId> {
    let oracle = StaticSemanticOracle;
    if !store.is_live(root)
        || oracle.is_subtree_display_none(store, root)
        || is_subtree_closed_overlay(store, root)
        || is_subtree_disabled(store, root)
    {
        return None;
    }
    let root_hidden = resolve_effective_visibility_hidden(store, &oracle, root);
    let mut stack: Vec<(NodeId, usize, bool)> = store
        .children(root)
        .iter()
        .rev()
        .map(|&id| (id, 1, root_hidden))
        .collect();
    while let Some((node, depth, parent_hidden)) = stack.pop() {
        if depth > MAX_TREE_DEPTH
            || !store.is_live(node)
            || oracle.is_display_none(store, node)
            || store
                .try_row::<Overlay>(node)
                .is_some_and(|ov| !ov.options().contains(OverlayFlags::OPEN))
            || store
                .try_row::<Interaction>(node)
                .is_some_and(|i| i.disabled())
        {
            continue;
        }
        let eff_hidden = oracle.visibility(store, node).resolve(parent_hidden);
        if !eff_hidden && !oracle.is_inert(store, node) && is_focusable_node(store, &oracle, node) {
            return Some(node);
        }
        for &child in store.children(node).iter().rev() {
            stack.push((child, depth + 1, eff_hidden));
        }
    }
    (!root_hidden && !oracle.is_inert(store, root) && is_focusable_node(store, &oracle, root))
        .then_some(root)
}

/// Wrapper slot for the form control carrying `aria-labelledby`, `aria-describedby`,
/// `aria-invalid`, `aria-required`, `Interaction::disabled`, and edge-triggered
/// `Interaction::focus_request` routing from [`Label`].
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
    let ctrl_ref = use_node_ref();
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
        let focus_req = c.focus_request;
        aria = aria
            .labelled_by(move || c_lbl.labelled_by().map(Cow::Owned))
            .described_by(move || c_desc.described_by().map(Cow::Owned))
            .invalid(move || inv.get())
            .required(move || req.get());
        let dis_prop = Prop::Derived(Box::new(move || dis.get()));
        mods.push(AnyModifier::new(table_effect(
            dis_prop,
            move |tx, node, &d: &bool| {
                tx.edit::<Interaction>(node).disabled(d);
            },
        )));
        let scope = current_scope_id();
        let last_seq = LocalSignal::new(untrack(|| focus_req.get()));
        create_effect_with_payload_in_scope(scope, move |payload| {
            let seq = focus_req.get();
            if seq == 0 || seq == untrack(|| last_seq.get()) {
                return;
            }
            last_seq.set(seq);
            if untrack(|| dis.get()) {
                return;
            }
            let Some(root_node) = ctrl_ref.get() else {
                return;
            };
            let _ = with_mount_cx(payload, |cx| {
                if let Some(target) = first_focusable_target(cx.tx.store(), root_node) {
                    let prev = cx
                        .tx
                        .store()
                        .try_row::<Interaction>(target)
                        .map_or(FocusRequestToken::None, |i| i.focus_request());
                    cx.tx.edit::<Interaction>(target).focus_request(prev.next());
                }
            });
        });
    }
    mods.extend_list(with);

    let mut node = Node::new()
        .node_ref(ctrl_ref)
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
    let mut hidden_by_error_ctx = None;
    if let Some(c) = ctx {
        let count = c.description_count;
        count.set(untrack(|| count.get()).saturating_add(1));
        on_cleanup(move || {
            if count.is_alive() {
                count.with_mut(|n| *n = n.saturating_sub(1));
            }
        });
        node = node.debug_id(c.description_id.clone());
        hidden_by_error_ctx = Some(c);
    }
    if hidden_by_error_ctx.is_some() || nv_copy.is_reactive() || untrack(|| nv_copy.get().is_some())
    {
        node = node.style(move || {
            let mut st = nv_copy.get().unwrap_or_default();
            if let Some(ref c) = hidden_by_error_ctx
                && !c.shows_description()
            {
                st = st.display(Display::None);
            }
            st
        });
    }
    node.child(children)
}

/// Validation error message region (`role="status"`, `aria-live="polite"`), mounted only when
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
            .aria(
                AriaProps::new()
                    .role(AriaRole::Status)
                    .live(AriaLive::Polite),
            )
            .class(move || class_copy.get());
        if let Some(c) = ctx.as_ref() {
            node = node.debug_id(c.mount_error_registration());
        }
        if nv_copy.is_reactive() || untrack(|| nv_copy.get().is_some()) {
            node = node.style(move || nv_copy.get().unwrap_or_default());
        }
        node.child(children.call())
    })
}

#[cfg(test)]
mod tests;
