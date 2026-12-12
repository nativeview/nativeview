//! Unstyled compound Tabs primitive (`tabs::{Root, List, Trigger, Panel}`).
//!
//! Emits WAI-ARIA `tablist`/`tab`/`tabpanel`, `aria-selected`, `aria-controls`,
//! `aria-labelledby`, and `data-slot="tabs-*"` with zero visual opinions.

use std::borrow::Cow;

use nativeview_reactive::{provide_context, try_use_context, untrack, Callback};
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::tables::{AriaOrientation, AriaRole, AriaTriState};
use nativeview_view::{
    component, use_controlled_signal, AnyView, AriaProps, ChildrenFn, ControlledSignal,
    ModifierList, Node, OptProp, OptTextProp, Prop, Show, View,
};

use crate::focus::Orientation;
use crate::id::use_instance_id;
use crate::pressable::Pressable;

#[derive(Clone)]
struct TabsContext {
    active: ControlledSignal<String>,
    orientation: Orientation,
    id_prefix: String,
}

/// Root provider managing active tab value for a compound Tabs interface.
#[component]
pub fn Root(
    #[prop(default)] value: OptProp<String>,
    #[prop(default)] default_value: String,
    #[prop(default)] orientation: Orientation,
    #[prop(optional, strip_option, into)] on_value_change: Option<Callback<String>>,
    #[prop(default)] id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let active = use_controlled_signal(value, default_value, on_value_change);
    let explicit_id = untrack(|| id.get()).map(Cow::into_owned);
    let id_prefix = use_instance_id("nv-tabs", explicit_id.as_deref());
    let nv_copy = nv_style.into_copy();
    provide_context(TabsContext {
        active,
        orientation,
        id_prefix,
    });

    let mut node = Node::new()
        .data_slot("tabs-root")
        .class(class)
        .with(with);
    if nv_copy.is_reactive() || untrack(|| nv_copy.get().is_some()) {
        node = node.style(move || nv_copy.get().unwrap_or_default());
    }
    node.child(children)
}

/// Container for [`Trigger`] buttons (`role="tablist"`).
#[component]
pub fn List(
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let orient = try_use_context::<TabsContext>()
        .map_or(Orientation::Horizontal, |c| c.orientation);
    let aria_orient = match orient {
        Orientation::Horizontal => AriaOrientation::Horizontal,
        Orientation::Vertical => AriaOrientation::Vertical,
    };
    let nv_copy = nv_style.into_copy();
    let mut node = Node::new()
        .data_slot("tabs-list")
        .aria(
            AriaProps::new()
                .role(AriaRole::TabList)
                .orientation(aria_orient)
                .label(accessibility_label),
        )
        .class(class)
        .with(with);
    if nv_copy.is_reactive() || untrack(|| nv_copy.get().is_some()) {
        node = node.style(move || nv_copy.get().unwrap_or_default());
    }
    node.child(children)
}

/// Individual tab button selecting `value` (`role="tab"`).
#[component]
pub fn Trigger(
    #[prop(into)] value: String,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let ctx = try_use_context::<TabsContext>();
    let selected = ctx.as_ref().map(|c| {
        let s = c.active.clone();
        let v = value.clone();
        OptProp::Derived(Box::new(move || {
            Some(if s.get() == v {
                AriaTriState::True
            } else {
                AriaTriState::False
            })
        }))
    });
    let on_press = ctx.as_ref().map(|c| {
        let s = c.active.clone();
        let v = value.clone();
        Callback::new(move |()| {
            if untrack(|| s.get()) != v {
                s.set(v.clone());
            }
        })
    });

    let mut b = Pressable::builder()
        .disabled(disabled)
        .role(AriaRole::Tab)
        .test_id(test_id)
        .data_slot("tabs-trigger")
        .class(class)
        .nv_style(nv_style)
        .with(with)
        .children(children);
    if let Some(c) = ctx.as_ref() {
        b = b
            .id(OptTextProp::Static(Some(Cow::Owned(format!(
                "{}-tab-{value}",
                c.id_prefix
            )))))
            .aria_controls(OptTextProp::Static(Some(Cow::Owned(format!(
                "{}-panel-{value}",
                c.id_prefix
            )))));
    }
    if let Some(sel) = selected {
        b = b.aria_selected(sel);
    }
    if let Some(cb) = on_press {
        b = b.on_press(cb);
    }
    b.build()
}

/// Content panel displayed while its `value` matches the active tab (`role="tabpanel"`).
#[component]
pub fn Panel(
    #[prop(into)] value: String,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    children: ChildrenFn,
) -> impl View {
    let ctx = try_use_context::<TabsContext>();
    let class_copy = class.into_copy();
    let nv_style_copy = nv_style.into_copy();
    let tid_copy = test_id.into_copy();
    let is_active = Prop::Derived(Box::new({
        let ctx = ctx.clone();
        let v = value.clone();
        move || ctx.as_ref().is_some_and(|c| c.active.get() == v)
    }));
    Show::new(is_active, move || {
        let mut aria = AriaProps::new().role(AriaRole::TabPanel);
        let mut panel_id = None;
        if let Some(c) = ctx.as_ref() {
            aria = aria.labelled_by(format!("{}-tab-{value}", c.id_prefix));
            panel_id = Some(format!("{}-panel-{value}", c.id_prefix));
        }
        let mut node = Node::new()
            .test_id(move || tid_copy.get())
            .data_slot("tabs-panel")
            .aria(aria)
            .class(move || class_copy.get());
        if let Some(pid) = panel_id {
            node = node.debug_id(pid);
        }
        if nv_style_copy.is_reactive() || untrack(|| nv_style_copy.get().is_some()) {
            node = node.style(move || nv_style_copy.get().unwrap_or_default());
        }
        node.child(children.call())
    })
}
