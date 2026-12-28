//! Unstyled compound RadioGroup primitive (`radio_group::{Root, Item, Indicator}`), projected
//! directly from [`crate::widgets::choice_group`].

use nativeview_reactive::{Callback, untrack};
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_view::{
    AnyView, ChildrenFn, ModifierList, Node, OptProp, OptTextProp, Prop, Show, View, component,
};

use crate::focus::Orientation;
use crate::widgets::choice_group::{
    self, ChoiceActivation, ChoiceRole, use_choice_group, use_choice_item_value,
};

/// Root container managing single selection across [`Item`] radios.
#[component]
pub fn Root(
    #[prop(default)] value: OptProp<String>,
    #[prop(default, into)] default_value: String,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(default)] orientation: Orientation,
    #[prop(optional, strip_option, into)] on_value_change: Option<Callback<String>>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let mut b = choice_group::Root::builder()
        .value(value)
        .default_value(default_value)
        .required(true)
        .role(ChoiceRole::RadioGroup)
        .orientation(orientation)
        .activation(ChoiceActivation::Automatic)
        .loop_navigation(true)
        .disabled(disabled)
        .test_id(test_id)
        .accessibility_label(accessibility_label)
        .data_slot("radio-group-root")
        .class(class)
        .nv_style(nv_style)
        .with(with)
        .children(children);
    if let Some(cb) = on_value_change {
        b = b.on_value_change(cb);
    }
    b.build()
}

/// Selectable radio option inside a [`Root`] radio group.
#[component]
pub fn Item(
    #[prop(into)] value: String,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    choice_group::Item::builder()
        .value(value)
        .disabled(disabled)
        .test_id(test_id)
        .accessibility_label(accessibility_label)
        .data_slot("radio-group-item")
        .class(class)
        .nv_style(nv_style)
        .with(with)
        .children(children)
        .build()
}

/// Indicator mounted only while the enclosing [`Item`] is selected.
#[component]
pub fn Indicator(
    #[prop(default = false)] force_mount: bool,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    children: ChildrenFn,
) -> impl View {
    let group = use_choice_group();
    let item_val = use_choice_item_value();
    let class_copy = class.into_copy();
    let nv_style_copy = nv_style.into_copy();
    let visible = Prop::Derived(Box::new(move || {
        force_mount
            || match (group.as_ref(), item_val.as_deref()) {
                (Some(g), Some(v)) => g.is_selected(v),
                _ => false,
            }
    }));
    Show::new(visible, move || {
        let mut node = Node::new()
            .data_slot("radio-group-indicator")
            .class(move || class_copy.get());
        if nv_style_copy.is_reactive() || untrack(|| nv_style_copy.get().is_some()) {
            node = node.style(move || nv_style_copy.get().unwrap_or_default());
        }
        node.child(children.call())
    })
}
