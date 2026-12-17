//! Unstyled compound HoverCard primitive (`hover_card::{Root, Trigger, Content}`): a rich,
//! interactive card opened by hover or focus, kept open while the pointer crosses to it, and
//! closed by `Escape` or an outside press. It shares [`super::tooltip`]'s hover intent and sits in
//! the hint overlay layer, so opening it never closes an open popover or menu.

use nativeview_reactive::Callback;
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_view::{
    AnyView, ChildrenFn, ModifierList, OptProp, OptTextProp, Prop, View, component,
};

use super::tooltip::{self, HoverOverlayKind};
use crate::hover_intent::{HOVER_CARD_CLOSE_DELAY_MS, HOVER_CARD_OPEN_DELAY_MS};

/// Root provider managing controlled or uncontrolled visibility and hover timing of a HoverCard.
#[component]
pub fn Root(
    #[prop(default)] open: OptProp<bool>,
    #[prop(default = false)] default_open: bool,
    #[prop(optional, strip_option, into)] on_open_change: Option<Callback<bool>>,
    #[prop(default)] id: OptTextProp,
    /// Hover open delay in ms.
    #[prop(default = HOVER_CARD_OPEN_DELAY_MS)]
    open_delay_ms: Prop<u32>,
    /// Close grace in ms while the pointer travels from the trigger to the card.
    #[prop(default = HOVER_CARD_CLOSE_DELAY_MS)]
    close_delay_ms: Prop<u32>,
    children: AnyView,
) -> impl View {
    tooltip::root(
        HoverOverlayKind::Card,
        open,
        default_open,
        on_open_change,
        id,
        open_delay_ms,
        close_delay_ms,
        children,
    )
}

/// Hover/focus trigger of the enclosing [`Root`] (`aria-expanded`, `aria-controls`).
#[component]
pub fn Trigger(
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    tooltip::trigger(test_id, class, nv_style, with, children)
}

/// Floating card content (`role="dialog"`) mounted while [`Root`] is open.
#[component]
pub fn Content(
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    children: ChildrenFn,
) -> impl View {
    tooltip::content(test_id, class, nv_style, children)
}
