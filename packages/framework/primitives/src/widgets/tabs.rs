//! Unstyled compound Tabs primitive (`tabs::{Root, List, Trigger, Panel}`), projecting tab
//! selection, roving `tabIndex`, and keyboard navigation from [`crate::widgets::choice_group`].
//!
//! Emits WAI-ARIA `tablist`/`tab`/`tabpanel`, `aria-selected`, `aria-controls`,
//! `aria-labelledby`, and `data-slot="tabs-*"` with zero visual opinions.

use std::borrow::Cow;

use nativeview_reactive::{Callback, CopyProp, provide_context, try_use_context, untrack};
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::tables::AriaRole;
use nativeview_view::{
    AnyView, AriaProps, ChildrenFn, ModifierList, Node, OptProp, OptTextProp, Prop, Show, View,
    component, use_controlled_signal, use_node_ref,
};

use crate::focus::Orientation;
use crate::id::use_instance_id;
use crate::widgets::choice_group::{
    self, ChoiceActivation, ChoiceGroupConfig, ChoiceGroupContext, ChoiceRole, use_choice_group,
};

#[derive(Clone)]
struct TabsMetaContext {
    id_prefix: String,
}

/// Root provider managing active tab value for a compound Tabs interface.
#[component]
pub fn Root(
    #[prop(default)] value: OptProp<String>,
    #[prop(default, into)] default_value: String,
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
    let root_node = use_node_ref();
    let nv_copy = nv_style.into_copy();

    ChoiceGroupContext::provide_single(
        active,
        true,
        ChoiceGroupConfig {
            role: ChoiceRole::TabList,
            orientation: CopyProp::from_static(orientation),
            direction: CopyProp::from_static(None),
            activation: ChoiceActivation::Automatic,
            loop_navigation: true,
            disabled: CopyProp::from_static(false),
            root_node,
        },
    );
    provide_context(TabsMetaContext { id_prefix });

    let mut node = Node::new()
        .node_ref(root_node)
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
    choice_group::List::builder()
        .accessibility_label(accessibility_label)
        .data_slot("tabs-list")
        .class(class)
        .nv_style(nv_style)
        .with(with)
        .children(children)
        .build()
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
    let meta = try_use_context::<TabsMetaContext>();
    let mut b = choice_group::Item::builder()
        .value(value.clone())
        .disabled(disabled)
        .test_id(test_id)
        .data_slot("tabs-trigger")
        .class(class)
        .nv_style(nv_style)
        .with(with)
        .children(children);
    if let Some(m) = meta.as_ref() {
        b = b
            .id(OptTextProp::Static(Some(Cow::Owned(format!(
                "{}-tab-{value}",
                m.id_prefix
            )))))
            .aria_controls(OptTextProp::Static(Some(Cow::Owned(format!(
                "{}-panel-{value}",
                m.id_prefix
            )))));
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
    let group = use_choice_group();
    let meta = try_use_context::<TabsMetaContext>();
    let class_copy = class.into_copy();
    let nv_style_copy = nv_style.into_copy();
    let tid_copy = test_id.into_copy();
    let is_active = Prop::Derived(Box::new({
        let group = group.clone();
        let v = value.clone();
        move || group.as_ref().is_some_and(|c| c.is_selected(&v))
    }));
    Show::new(is_active, move || {
        let mut aria = AriaProps::new().role(AriaRole::TabPanel);
        let mut panel_id = None;
        if let Some(m) = meta.as_ref() {
            aria = aria.labelled_by(format!("{}-tab-{value}", m.id_prefix));
            panel_id = Some(format!("{}-panel-{value}", m.id_prefix));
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
