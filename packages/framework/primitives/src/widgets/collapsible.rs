//! Unstyled compound Collapsible primitive (`collapsible::{Root, Trigger, Content}`).

use std::borrow::Cow;

use nativeview_reactive::{provide_context, try_use_context, untrack, Callback, CopyProp};
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::tables::AriaTriState;
use nativeview_view::{
    component, use_controlled_signal, AnyView, ChildrenFn, ControlledSignal, ModifierList, Node,
    OptProp, OptTextProp, Prop, Show, View,
};

use crate::id::use_instance_id;
use crate::pressable::Pressable;

#[derive(Clone)]
struct CollapsibleContext {
    open: ControlledSignal<bool>,
    disabled: CopyProp<bool>,
    content_id: String,
}

/// Root provider managing controlled or uncontrolled open state for a Collapsible section.
#[component]
pub fn Root(
    #[prop(default)] open: OptProp<bool>,
    #[prop(default = false)] default_open: bool,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(optional, strip_option, into)] on_open_change: Option<Callback<bool>>,
    #[prop(default)] id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let open_sig = use_controlled_signal(open, default_open, on_open_change);
    let explicit_id = untrack(|| id.get()).map(Cow::into_owned);
    let base_id = use_instance_id("nv-collapsible", explicit_id.as_deref());
    let nv_copy = nv_style.into_copy();
    provide_context(CollapsibleContext {
        open: open_sig,
        disabled: disabled.into_copy(),
        content_id: format!("{base_id}-content"),
    });

    let mut node = Node::new()
        .data_slot("collapsible-root")
        .class(class)
        .with(with);
    if nv_copy.is_reactive() || untrack(|| nv_copy.get().is_some()) {
        node = node.style(move || nv_copy.get().unwrap_or_default());
    }
    node.child(children)
}

/// Interactive button toggling the enclosing [`Root`] collapsible section.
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
    let ctx = try_use_context::<CollapsibleContext>();
    let dis_prop = disabled.into_copy();
    let effective_disabled = Prop::Derived(Box::new({
        let ctx = ctx.clone();
        move || dis_prop.get() || ctx.as_ref().is_some_and(|c| c.disabled.get())
    }));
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
    let on_press = ctx.map(|c| {
        Callback::new(move |()| {
            let cur = untrack(|| c.open.get());
            c.open.set(!cur);
        })
    });

    let mut b = Pressable::builder()
        .disabled(effective_disabled)
        .test_id(test_id)
        .data_slot("collapsible-trigger")
        .accessibility_label(accessibility_label)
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

/// Content region shown while the enclosing [`Root`] is open.
#[component]
pub fn Content(
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    children: ChildrenFn,
) -> impl View {
    let ctx = try_use_context::<CollapsibleContext>();
    let class_copy = class.into_copy();
    let nv_style_copy = nv_style.into_copy();
    let tid_copy = test_id.into_copy();
    let is_open = Prop::Derived(Box::new({
        let ctx = ctx.clone();
        move || ctx.as_ref().is_some_and(|c| c.open.get())
    }));
    Show::new(is_open, move || {
        let mut node = Node::new()
            .test_id(move || tid_copy.get())
            .data_slot("collapsible-content")
            .class(move || class_copy.get());
        if let Some(c) = ctx.as_ref() {
            node = node.debug_id(c.content_id.clone());
        }
        if nv_style_copy.is_reactive() || untrack(|| nv_style_copy.get().is_some()) {
            node = node.style(move || nv_style_copy.get().unwrap_or_default());
        }
        node.child(children.call())
    })
}
