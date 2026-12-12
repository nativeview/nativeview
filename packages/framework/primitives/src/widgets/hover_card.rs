//! Unstyled compound HoverCard primitive (`hover_card::{Root, Trigger, Content}`).

use nativeview_reactive::Callback;
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_view::{component, AnyView, ChildrenFn, ModifierList, OptProp, OptTextProp, Prop, View};

use super::tooltip;

/// Root provider managing controlled or uncontrolled visibility for a HoverCard.
#[component]
pub fn Root(
    #[prop(default)] open: OptProp<bool>,
    #[prop(default = false)] default_open: bool,
    #[prop(optional, strip_option, into)] on_open_change: Option<Callback<bool>>,
    #[prop(default)] id: OptTextProp,
    children: AnyView,
) -> impl View {
    let mut b = tooltip::Root::builder()
        .open(open)
        .default_open(default_open)
        .id(id)
        .children(children);
    if let Some(cb) = on_open_change {
        b = b.on_open_change(cb);
    }
    b.build()
}

/// Hover/focus trigger opening the enclosing [`Root`] hover card.
#[component]
pub fn Trigger(
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    tooltip::Trigger::builder()
        .class(class)
        .nv_style(nv_style)
        .with(with)
        .children(children)
        .build()
}

/// Floating hover card content mounted while [`Root`] is open.
#[component]
pub fn Content(
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    children: ChildrenFn,
) -> impl View {
    tooltip::Content::builder()
        .test_id(test_id)
        .class(class)
        .nv_style(nv_style)
        .children(children)
        .build()
}
