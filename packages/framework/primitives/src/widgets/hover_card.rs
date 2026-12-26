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

/// Scoped group provider for sibling [`Root`] hover cards: shares warm-group handoff, immediate
/// peer dismissal, and optional default timing overrides.
#[component]
pub fn Group(
    /// Default cold-hover open delay (ms) for hover cards inside this group.
    #[prop(optional, strip_option)]
    open_delay_ms: Option<u32>,
    /// Default close grace (ms) for hover cards inside this group.
    #[prop(optional, strip_option)]
    close_delay_ms: Option<u32>,
    /// Warm-group window (ms) after a close during which siblings open instantly (`0` disables).
    #[prop(optional, strip_option)]
    warm_window_ms: Option<u32>,
    children: AnyView,
) -> impl View {
    tooltip::group(
        HoverOverlayKind::Card,
        open_delay_ms,
        close_delay_ms,
        warm_window_ms,
        children,
    )
}

/// Root provider managing controlled or uncontrolled visibility and hover timing of a HoverCard.
#[component]
pub fn Root(
    #[prop(default)] open: OptProp<bool>,
    #[prop(default = false)] default_open: bool,
    #[prop(optional, strip_option, into)] on_open_change: Option<Callback<bool>>,
    #[prop(default)] id: OptTextProp,
    /// Hover open delay in ms (inherits from an enclosing [`Group`] or [`HOVER_CARD_OPEN_DELAY_MS`]).
    #[prop(default)]
    open_delay_ms: OptProp<u32>,
    /// Close grace in ms while the pointer travels from the trigger to the card.
    #[prop(default)]
    close_delay_ms: OptProp<u32>,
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
        HOVER_CARD_OPEN_DELAY_MS,
        HOVER_CARD_CLOSE_DELAY_MS,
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

/// Returns `true` when the enclosing [`Root`] opened via a warm-group handoff and should skip
/// entrance animations.
#[inline]
pub fn use_is_instant() -> bool {
    tooltip::use_is_instant()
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
