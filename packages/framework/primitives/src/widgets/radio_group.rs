//! Unstyled compound RadioGroup primitive (`radio_group::{Root, Item, Indicator}`).

use nativeview_reactive::{provide_context, try_use_context, untrack, Callback, CopyProp};
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::tables::{AriaOrientation, AriaRole, AriaTriState};
use nativeview_view::{
    component, use_controlled_signal, AnyView, AriaProps, ChildrenFn, ControlledSignal,
    ModifierList, Node, OptProp, OptTextProp, Prop, Show, View,
};

use crate::focus::Orientation;
use crate::pressable::{PressActivationKeys, Pressable};

#[derive(Clone)]
struct RadioGroupContext {
    value: ControlledSignal<String>,
    disabled: CopyProp<bool>,
}

#[derive(Clone)]
struct RadioItemContext {
    value: String,
}

/// Root container managing single selection across [`Item`] radios.
#[component]
pub fn Root(
    #[prop(default)] value: OptProp<String>,
    #[prop(default)] default_value: String,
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
    let sig = use_controlled_signal(value, default_value, on_value_change);
    let nv_copy = nv_style.into_copy();
    provide_context(RadioGroupContext {
        value: sig,
        disabled: disabled.into_copy(),
    });

    let aria_orient = match orientation {
        Orientation::Horizontal => AriaOrientation::Horizontal,
        Orientation::Vertical => AriaOrientation::Vertical,
    };
    let mut node = Node::new()
        .test_id(test_id)
        .data_slot("radio-group-root")
        .aria(
            AriaProps::new()
                .role(AriaRole::RadioGroup)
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
    let group = try_use_context::<RadioGroupContext>();
    provide_context(RadioItemContext {
        value: value.clone(),
    });

    let dis_prop = disabled.into_copy();
    let effective_disabled = Prop::Derived(Box::new({
        let group = group.clone();
        move || dis_prop.get() || group.as_ref().is_some_and(|g| g.disabled.get())
    }));

    let aria_checked = group.as_ref().map(|g| {
        let s = g.value.clone();
        let v = value.clone();
        OptProp::Derived(Box::new(move || {
            Some(if s.get() == v {
                AriaTriState::True
            } else {
                AriaTriState::False
            })
        }))
    });

    let on_press = group.map(|g| {
        let v = value.clone();
        Callback::new(move |()| {
            if untrack(|| g.value.get()) != v {
                g.value.set(v.clone());
            }
        })
    });

    let mut b = Pressable::builder()
        .disabled(effective_disabled)
        .role(AriaRole::Radio)
        .activation_keys(PressActivationKeys::SpaceOnly)
        .test_id(test_id)
        .data_slot("radio-group-item")
        .accessibility_label(accessibility_label)
        .class(class)
        .nv_style(nv_style)
        .with(with)
        .children(children);
    if let Some(ac) = aria_checked {
        b = b.aria_checked(ac);
    }
    if let Some(cb) = on_press {
        b = b.on_press(cb);
    }
    b.build()
}

/// Indicator mounted only while the enclosing [`Item`] is selected.
#[component]
pub fn Indicator(
    #[prop(default = false)] force_mount: bool,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    children: ChildrenFn,
) -> impl View {
    let group = try_use_context::<RadioGroupContext>();
    let item = try_use_context::<RadioItemContext>();
    let class_copy = class.into_copy();
    let nv_style_copy = nv_style.into_copy();
    let visible = Prop::Derived(Box::new(move || {
        force_mount
            || match (group.as_ref(), item.as_ref()) {
                (Some(g), Some(i)) => g.value.get() == i.value,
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
