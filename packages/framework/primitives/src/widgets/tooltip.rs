//! Unstyled compound Tooltip primitive (`tooltip::{Root, Trigger, Content}`) over the shared
//! [`crate::hover_intent`]: open delay, close grace, and the safe-polygon corridor that keeps the
//! content reachable. [`super::hover_card`] is the same machinery for rich, interactive cards.

use std::borrow::Cow;

use nativeview_abi::InteractionEvent;
use nativeview_reactive::{Callback, CopyProp, provide_context, try_use_context, untrack};
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::tables::{AriaRole, AriaTriState, OverlayLayer};
use nativeview_view::{
    AnyView, AriaProps, ChildrenFn, ControlledSignal, ModifierList, Node, OptProp, OptTextProp,
    Prop, Show, View, component, use_controlled_signal,
};

use crate::hover_intent::{
    HoverIntentController, HoverIntentGroupConfig, HoverIntentKind, TOOLTIP_CLOSE_DELAY_MS,
    TOOLTIP_OPEN_DELAY_MS, provide_hover_intent_group_for, use_hover_intent_group,
    use_hover_intent_with_kind,
};
use crate::id::use_instance_id;
use crate::overlay::{overlay_modifiers, use_close_latch};

/// Which hover-triggered overlay a compound root drives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum HoverOverlayKind {
    /// Plain description (`role="tooltip"`, `aria-describedby`); closes only on close requests.
    Tooltip,
    /// Rich interactive card (`aria-expanded` / `aria-controls`); an outside press closes it.
    Card,
}

#[derive(Clone)]
struct HoverOverlayContext {
    open: ControlledSignal<bool>,
    intent: HoverIntentController,
    content_id: String,
    kind: HoverOverlayKind,
}

pub(super) fn group(
    kind: HoverOverlayKind,
    open_delay_ms: Option<u32>,
    close_delay_ms: Option<u32>,
    warm_window_ms: Option<u32>,
    children: AnyView,
) -> AnyView {
    let intent_kind = match kind {
        HoverOverlayKind::Tooltip => HoverIntentKind::Tooltip,
        HoverOverlayKind::Card => HoverIntentKind::HoverCard,
    };
    let config = HoverIntentGroupConfig {
        open_delay_ms,
        close_delay_ms,
        warm_window_ms,
    };
    let _ = provide_hover_intent_group_for(intent_kind, config);
    children
}

#[allow(clippy::too_many_arguments)]
pub(super) fn root(
    kind: HoverOverlayKind,
    open: OptProp<bool>,
    default_open: bool,
    on_open_change: Option<Callback<bool>>,
    id: OptTextProp,
    open_delay_ms: OptProp<u32>,
    close_delay_ms: OptProp<u32>,
    default_open_delay_ms: u32,
    default_close_delay_ms: u32,
    children: AnyView,
) -> AnyView {
    let open_sig = use_controlled_signal(open, default_open, on_open_change);
    let open_copy = CopyProp::from_derived({
        let s = open_sig.clone();
        move || s.get()
    });
    let latch = use_close_latch(open_copy);
    let set_open = Callback::new({
        let s = open_sig.clone();
        move |next: bool| {
            if next {
                if !untrack(|| s.get()) {
                    s.set(true);
                }
            } else {
                let s = s.clone();
                let _ = latch.close(move || s.set(false));
            }
        }
    });
    let intent_kind = match kind {
        HoverOverlayKind::Tooltip => HoverIntentKind::Tooltip,
        HoverOverlayKind::Card => HoverIntentKind::HoverCard,
    };
    let active_group = use_hover_intent_group(intent_kind);
    let (od, cd) = (open_delay_ms.into_copy(), close_delay_ms.into_copy());
    let intent = use_hover_intent_with_kind(
        intent_kind,
        move || open_copy.get(),
        move || {
            let (open_ms, close_ms, _) = active_group.resolve_timings(
                od.get(),
                cd.get(),
                default_open_delay_ms,
                default_close_delay_ms,
            );
            (open_ms, close_ms)
        },
        set_open,
    );
    let explicit_id = untrack(|| id.get()).map(Cow::into_owned);
    let prefix = match kind {
        HoverOverlayKind::Tooltip => "nv-tooltip",
        HoverOverlayKind::Card => "nv-hover-card",
    };
    let base_id = use_instance_id(prefix, explicit_id.as_deref());
    provide_context(HoverOverlayContext {
        open: open_sig,
        intent,
        content_id: format!("{base_id}-content"),
        kind,
    });
    children
}

pub(super) fn trigger(
    test_id: OptTextProp,
    class: Prop<StyleSpec>,
    nv_style: OptProp<TypedStyle>,
    with: ModifierList,
    children: AnyView,
) -> Node {
    let ctx = try_use_context::<HoverOverlayContext>();
    let nv_copy = nv_style.into_copy();
    let slot = match ctx.as_ref().map(|c| c.kind) {
        Some(HoverOverlayKind::Card) => "hover-card-trigger",
        _ => "tooltip-trigger",
    };
    let tid = test_id.into_copy();
    let mut node = Node::new()
        .test_id(move || tid.get())
        .data_slot(slot)
        .class(class);
    if let Some(c) = ctx {
        let aria = match c.kind {
            HoverOverlayKind::Tooltip => AriaProps::new().described_by(c.content_id.clone()),
            HoverOverlayKind::Card => {
                let open = c.open.clone();
                AriaProps::new()
                    .expanded(move || {
                        Some(if open.get() {
                            AriaTriState::True
                        } else {
                            AriaTriState::False
                        })
                    })
                    .controls(c.content_id.clone())
            }
        };
        let intent = c.intent;
        node = intent
            .bind_trigger(node.aria(aria))
            .on_key(InteractionEvent::KeyDown, move |cx| {
                intent.escape_key(cx);
            });
    }
    node = node.with(with);
    if nv_copy.is_reactive() || untrack(|| nv_copy.get().is_some()) {
        node = node.style(move || nv_copy.get().unwrap_or_default());
    }
    node.child(children)
}

pub(super) fn content(
    test_id: OptTextProp,
    class: Prop<StyleSpec>,
    nv_style: OptProp<TypedStyle>,
    children: ChildrenFn,
) -> AnyView {
    let ctx = try_use_context::<HoverOverlayContext>();
    let class_copy = class.into_copy();
    let nv_style_copy = nv_style.into_copy();
    let tid_copy = test_id.into_copy();
    let is_open = Prop::Derived(Box::new({
        let ctx = ctx.clone();
        move || ctx.as_ref().is_some_and(|c| c.open.get())
    }));
    AnyView::new(Show::new(is_open, move || {
        let mut node = Node::new()
            .test_id(move || tid_copy.get())
            .class(move || class_copy.get());
        if let Some(c) = ctx.as_ref() {
            let open_copy = CopyProp::from_derived({
                let s = c.open.clone();
                move || s.get()
            });
            let (slot, role, light_dismiss) = match c.kind {
                HoverOverlayKind::Tooltip => ("tooltip-content", AriaRole::Tooltip, false),
                HoverOverlayKind::Card => ("hover-card-content", AriaRole::Dialog, true),
            };
            node = c.intent.bind_content(
                node.data_slot(slot)
                    .aria(AriaProps::new().role(role))
                    .debug_id(c.content_id.clone())
                    .with(overlay_modifiers(
                        OverlayLayer::Hint,
                        open_copy,
                        CopyProp::from_static(true),
                        CopyProp::from_static(light_dismiss),
                    )),
            );
        }
        if nv_style_copy.is_reactive() || untrack(|| nv_style_copy.get().is_some()) {
            node = node.style(move || nv_style_copy.get().unwrap_or_default());
        }
        node.child(children.call())
    }))
}

/// Scoped group provider for sibling [`Root`] tooltips: shares warm-group handoff, immediate
/// peer dismissal, and optional default timing overrides.
#[component]
pub fn Group(
    /// Default cold-hover open delay (ms) for tooltips inside this group.
    #[prop(optional, strip_option)]
    open_delay_ms: Option<u32>,
    /// Default close grace (ms) for tooltips inside this group.
    #[prop(optional, strip_option)]
    close_delay_ms: Option<u32>,
    /// Warm-group window (ms) after a close during which siblings open instantly (`0` disables).
    #[prop(optional, strip_option)]
    warm_window_ms: Option<u32>,
    children: AnyView,
) -> impl View {
    group(
        HoverOverlayKind::Tooltip,
        open_delay_ms,
        close_delay_ms,
        warm_window_ms,
        children,
    )
}

/// Root provider managing controlled or uncontrolled visibility and hover timing of a Tooltip.
#[component]
pub fn Root(
    #[prop(default)] open: OptProp<bool>,
    #[prop(default = false)] default_open: bool,
    #[prop(optional, strip_option, into)] on_open_change: Option<Callback<bool>>,
    #[prop(default)] id: OptTextProp,
    /// Hover open delay in ms (inherits from an enclosing [`Group`] or [`TOOLTIP_OPEN_DELAY_MS`]).
    #[prop(default)]
    open_delay_ms: OptProp<u32>,
    /// Close grace in ms while the pointer travels from the trigger to the content.
    #[prop(default)]
    close_delay_ms: OptProp<u32>,
    children: AnyView,
) -> impl View {
    root(
        HoverOverlayKind::Tooltip,
        open,
        default_open,
        on_open_change,
        id,
        open_delay_ms,
        close_delay_ms,
        TOOLTIP_OPEN_DELAY_MS,
        TOOLTIP_CLOSE_DELAY_MS,
        children,
    )
}

/// Hover/focus trigger of the enclosing [`Root`]: binds `aria-describedby`, hover intent,
/// focus/blur, and `Escape`. Touch contacts never open it by hover; focus does.
#[component]
pub fn Trigger(
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    trigger(test_id, class, nv_style, with, children)
}

/// Returns `true` when the enclosing [`Root`] opened via a warm-group handoff and should skip
/// entrance animations.
#[inline]
pub fn use_is_instant() -> bool {
    try_use_context::<HoverOverlayContext>().is_some_and(|c| c.intent.is_instant())
}

/// Floating tooltip content in the hint overlay layer (`OverlayLayer::Hint`) while [`Root`] is
/// open. The pointer may move onto it without closing the tooltip.
#[component]
pub fn Content(
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    children: ChildrenFn,
) -> impl View {
    content(test_id, class, nv_style, children)
}
