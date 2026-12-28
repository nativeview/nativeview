//! Unstyled compound Dialog primitive (`dialog::{Root, Trigger, Backdrop, Content, Title,
//! Description, Close}`).
//!
//! Supports both standard modal dialogs (`AriaRole::Dialog`) and alert confirmation dialogs
//! (`AriaRole::AlertDialog`) via `Root`'s `role`, `has_description`, `content_id`, and
//! `on_dismiss` props so styled components (`Dialog`, `AlertDialog`) compose the headless
//! primitive directly without duplicating overlay, close-latch, or ARIA wiring.

use std::borrow::Cow;

use nativeview_reactive::{Callback, CopyProp, provide_context, try_use_context, untrack};
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::tables::{AriaHasPopup, AriaRole, AriaTriState, OverlayLayer};
use nativeview_view::{
    AnyView, AriaProps, ChildrenFn, ControlledSignal, ModifierFn, ModifierList, Node, NodeRef,
    OptProp, OptTextProp, Prop, Show, View, component, use_controlled_signal,
};

use crate::id::use_instance_id;
use crate::overlay::{CloseLatch, overlay_modifiers, use_close_latch, with_overlay_close};
use crate::pressable::Pressable;

/// Reactive dialog state shared from [`Root`] to compound descendants and styled wrappers.
#[derive(Clone)]
pub struct DialogContext {
    open: ControlledSignal<bool>,
    latch: CloseLatch,
    role: AriaRole,
    close_on_escape: CopyProp<bool>,
    close_on_backdrop: CopyProp<bool>,
    has_description: CopyProp<bool>,
    on_dismiss: Option<Callback<()>>,
    content_id: String,
    title_id: String,
    description_id: String,
}

impl DialogContext {
    /// Returns whether the dialog is currently open.
    #[must_use]
    pub fn is_open(&self) -> bool {
        self.open.get()
    }

    /// Returns whether the close latch currently treats the dialog as open and not yet closing.
    #[must_use]
    pub fn is_latch_open(&self) -> bool {
        self.latch.is_open()
    }

    /// Requests opening or closing the dialog through its guarded close latch.
    pub fn set_open(&self, next: bool) {
        self.latch.set_open(&self.open, next);
    }

    /// Closes the dialog through its deduplicated close latch without invoking `on_dismiss`;
    /// returns `true` if this call closed the dialog.
    pub fn close(&self) -> bool {
        let sig = self.open.clone();
        self.latch.close(move || sig.set(false))
    }

    /// Dismisses the dialog through its deduplicated close latch and, if this call closed it,
    /// invokes `on_dismiss` (used by backdrop clicks, Escape, native `"close"` events, and cancel).
    pub fn dismiss(&self) -> bool {
        let closed = self.close();
        if closed && let Some(cb) = self.on_dismiss {
            let _ = cb.try_call(());
        }
        closed
    }

    /// Returns the ARIA role configured on [`Root`] (`Dialog` or `AlertDialog`).
    #[must_use]
    pub const fn role(&self) -> AriaRole {
        self.role
    }

    /// Returns whether Escape dismissal is currently enabled.
    #[must_use]
    pub fn close_on_escape(&self) -> bool {
        self.close_on_escape.get()
    }

    /// Returns whether backdrop dismissal is currently enabled.
    #[must_use]
    pub fn close_on_backdrop(&self) -> bool {
        self.close_on_backdrop.get()
    }

    /// Returns the generated content element ID.
    #[must_use]
    pub fn content_id(&self) -> &str {
        &self.content_id
    }

    /// Returns the generated title element ID bound to `aria-labelledby`.
    #[must_use]
    pub fn title_id(&self) -> &str {
        &self.title_id
    }

    /// Returns the generated description element ID bound to `aria-describedby`.
    #[must_use]
    pub fn description_id(&self) -> &str {
        &self.description_id
    }
}

/// Reads the enclosing [`DialogContext`] provided by [`Root`], if any.
#[must_use]
pub fn use_dialog() -> Option<DialogContext> {
    try_use_context::<DialogContext>()
}

/// Root provider managing controlled or uncontrolled open state for a compound Dialog or
/// AlertDialog.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn Root(
    #[prop(default)] open: OptProp<bool>,
    #[prop(default = false)] default_open: bool,
    #[prop(optional, strip_option, into)] on_open_change: Option<Callback<bool>>,
    #[prop(optional, strip_option, into)] on_dismiss: Option<Callback<()>>,
    #[prop(default = true)] close_on_escape: Prop<bool>,
    #[prop(default = true)] close_on_backdrop: Prop<bool>,
    #[prop(default = AriaRole::Dialog)] role: AriaRole,
    #[prop(default = true)] has_description: Prop<bool>,
    #[prop(default)] id: OptTextProp,
    #[prop(default)] content_id: OptTextProp,
    children: AnyView,
) -> impl View {
    let open_sig = use_controlled_signal(open, default_open, on_open_change);
    let open_copy = CopyProp::from_derived({
        let s = open_sig.clone();
        move || s.get()
    });
    let latch = use_close_latch(open_copy);
    let explicit_id = untrack(|| id.get()).map(Cow::into_owned);
    let base_id = use_instance_id("nv-dialog", explicit_id.as_deref());
    let resolved_content_id = untrack(|| content_id.get())
        .filter(|s| !s.is_empty())
        .map(Cow::into_owned)
        .unwrap_or_else(|| format!("{base_id}-content"));

    provide_context(DialogContext {
        open: open_sig,
        latch,
        role,
        close_on_escape: close_on_escape.into_copy(),
        close_on_backdrop: close_on_backdrop.into_copy(),
        has_description: has_description.into_copy(),
        on_dismiss,
        content_id: resolved_content_id,
        title_id: format!("{base_id}-title"),
        description_id: format!("{base_id}-description"),
    });

    children
}

/// Interactive trigger opening the enclosing [`Root`] dialog; renders arbitrary `children`.
#[component]
pub fn Trigger(
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let ctx = try_use_context::<DialogContext>();
    let expanded = ctx.as_ref().map(|c| {
        let s = c.open.clone();
        OptProp::Derived(Box::new(move || {
            Some(if s.get() {
                AriaTriState::True
            } else {
                AriaTriState::False
            })
        }))
    });
    let controls = ctx
        .as_ref()
        .map(|c| OptTextProp::Static(Some(Cow::Owned(c.content_id.clone()))))
        .unwrap_or_default();
    let on_press = ctx.map(|c| Callback::new(move |()| c.set_open(true)));

    let mut b = Pressable::builder()
        .disabled(disabled)
        .test_id(test_id)
        .data_slot("dialog-trigger")
        .accessibility_label(accessibility_label)
        .aria_haspopup(AriaHasPopup::Dialog)
        .aria_controls(controls)
        .class(class)
        .nv_style(nv_style)
        .with(with)
        .children(children);
    if let Some(exp) = expanded {
        b = b.aria_expanded(exp);
    }
    if let Some(cb) = on_press {
        b = b.on_press(cb);
    }
    b.build()
}

/// Unstyled backdrop layer rendered while the dialog is open; clicking dismisses when
/// `close_on_backdrop` is enabled.
#[component]
pub fn Backdrop(
    #[prop(default)] test_id: OptTextProp,
    #[prop(default = "dialog-backdrop")] data_slot: &'static str,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default, into)] with: ModifierFn,
) -> impl View {
    let ctx = try_use_context::<DialogContext>();
    let class_copy = class.into_copy();
    let nv_style_copy = nv_style.into_copy();
    let tid_copy = test_id.into_copy();
    let is_open = Prop::Derived(Box::new({
        let ctx = ctx.clone();
        move || ctx.as_ref().is_some_and(|c| c.open.get())
    }));
    Show::new(is_open, move || {
        let ctx_click = ctx.clone();
        let extra = with.call();
        let mut node = Node::new()
            .test_id(move || tid_copy.get())
            .data_slot(data_slot)
            .class(move || class_copy.get())
            .with(extra)
            .on_press(move |_| {
                if let Some(c) = ctx_click.as_ref()
                    && untrack(|| c.close_on_backdrop.get())
                {
                    let _ = c.dismiss();
                }
            });
        if nv_style_copy.is_reactive() || untrack(|| nv_style_copy.get().is_some()) {
            node = node.style(move || nv_style_copy.get().unwrap_or_default());
        }
        node
    })
}

/// Modal dialog content surface mounted in the top layer while [`Root`] is open.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn Content(
    #[prop(optional, strip_option)] node_ref: Option<NodeRef>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default = "dialog-content")] data_slot: &'static str,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] aria_controls: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default, into)] with: ModifierFn,
    children: ChildrenFn,
) -> impl View {
    let ctx = try_use_context::<DialogContext>();
    let class_copy = class.into_copy();
    let nv_style_copy = nv_style.into_copy();
    let tid_copy = test_id.into_copy();
    let a11y_copy = accessibility_label.into_copy();
    let controls_copy = aria_controls.into_copy();
    let is_open = Prop::Derived(Box::new({
        let ctx = ctx.clone();
        move || ctx.as_ref().is_some_and(|c| c.open.get())
    }));
    Show::new(is_open, move || {
        let mut mods = ModifierList::new();
        let role = ctx.as_ref().map_or(AriaRole::Dialog, DialogContext::role);
        let mut aria = AriaProps::new()
            .role(role)
            .modal(true)
            .label(move || a11y_copy.get())
            .controls(OptTextProp::Derived(Box::new(move || controls_copy.get())));
        let mut content_id = None;
        let mut close_hook = None;

        if let Some(c) = ctx.as_ref() {
            let open_copy = CopyProp::from_derived({
                let s = c.open.clone();
                move || s.get()
            });
            let c_close = c.clone();
            let on_close = Callback::new(move |()| {
                let _ = c_close.dismiss();
            });
            mods.extend_list(overlay_modifiers(
                OverlayLayer::Modal,
                open_copy,
                c.close_on_escape,
                c.close_on_backdrop,
            ));
            let desc_id = c.description_id.clone();
            let has_desc = c.has_description;
            aria = aria
                .labelled_by(c.title_id.clone())
                .described_by(OptTextProp::Derived(Box::new(move || {
                    has_desc.get().then(|| Cow::Owned(desc_id.clone()))
                })));
            content_id = Some(c.content_id.clone());
            close_hook = Some((open_copy, on_close));
        }
        mods.extend_list(with.call());

        let mut node = Node::new()
            .test_id(move || tid_copy.get())
            .data_slot(data_slot)
            .aria(aria)
            .class(move || class_copy.get())
            .with(mods)
            .on_press(move |cx| cx.stop_propagation());
        if let Some(nr) = node_ref {
            node = node.node_ref(nr);
        }
        if let Some(cid) = content_id {
            node = node.debug_id(cid);
        }
        if let Some((open_copy, on_close)) = close_hook {
            node = with_overlay_close(node, open_copy, on_close);
        }
        if nv_style_copy.is_reactive() || untrack(|| nv_style_copy.get().is_some()) {
            node = node.style(move || nv_style_copy.get().unwrap_or_default());
        }
        node.child(children.call())
    })
}

/// Accessible dialog title bound to [`Content`]'s `aria-labelledby`.
#[component]
pub fn Title(
    #[prop(default)] test_id: OptTextProp,
    #[prop(default = "dialog-title")] data_slot: &'static str,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let title_id = try_use_context::<DialogContext>().map(|c| c.title_id);
    let nv_copy = nv_style.into_copy();
    let mut node = Node::new()
        .test_id(test_id)
        .data_slot(data_slot)
        .aria(AriaProps::new().role(AriaRole::Heading))
        .class(class)
        .with(with);
    if let Some(id) = title_id {
        node = node.debug_id(id);
    }
    if nv_copy.is_reactive() || untrack(|| nv_copy.get().is_some()) {
        node = node.style(move || nv_copy.get().unwrap_or_default());
    }
    node.child(children)
}

/// Accessible dialog description bound to [`Content`]'s `aria-describedby`.
#[component]
pub fn Description(
    #[prop(default)] test_id: OptTextProp,
    #[prop(default = "dialog-description")] data_slot: &'static str,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let desc_id = try_use_context::<DialogContext>().map(|c| c.description_id);
    let nv_copy = nv_style.into_copy();
    let mut node = Node::new()
        .test_id(test_id)
        .data_slot(data_slot)
        .class(class)
        .with(with);
    if let Some(id) = desc_id {
        node = node.debug_id(id);
    }
    if nv_copy.is_reactive() || untrack(|| nv_copy.get().is_some()) {
        node = node.style(move || nv_copy.get().unwrap_or_default());
    }
    node.child(children)
}

/// Interactive button closing the enclosing [`Root`] dialog.
#[component]
pub fn Close(
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let ctx = try_use_context::<DialogContext>();
    let on_press = ctx.map(|c| {
        Callback::new(move |()| {
            let _ = c.dismiss();
        })
    });
    let mut b = Pressable::builder()
        .disabled(disabled)
        .test_id(test_id)
        .data_slot("dialog-close")
        .accessibility_label(accessibility_label)
        .class(class)
        .nv_style(nv_style)
        .with(with)
        .children(children);
    if let Some(cb) = on_press {
        b = b.on_press(cb);
    }
    b.build()
}
