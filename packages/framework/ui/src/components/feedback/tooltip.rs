//! Accessible `Tooltip` component with `accessibilityRole="tooltip"`, `aria-describedby`
//! delivered onto the real focusable control via [`TooltipTriggerContext`], live pointer hover
//! (350ms delay, 0ms warm-group skip, 100ms close grace with a safe-polygon corridor onto the
//! tooltip text) from the shared `nativeview_primitives::hover_intent`, keyboard focus/blur,
//! `Escape` dismissal without moving focus, and top-layer `popover="hint"` + `OverlayLayer::Hint`
//! anchoring.

#[cfg(feature = "overlays")]
use nativeview_abi::InteractionEvent;
#[cfg(feature = "overlays")]
use nativeview_primitives::hover_intent::{
    HoverIntentGroupConfig, HoverIntentKind, TOOLTIP_CLOSE_DELAY_MS, TOOLTIP_OPEN_DELAY_MS,
    provide_hover_intent_group_for, use_hover_intent_group, use_hover_intent_with_kind,
};
#[cfg(feature = "overlays")]
use nativeview_reactive::{
    Callback, CopyProp, LocalSignal, Signal, create_effect, provide_context, untrack,
};
#[cfg(feature = "overlays")]
use nativeview_style::{SlotRecipe, StyleSpec, TypedStyle};
#[cfg(feature = "overlays")]
use nativeview_tables::tables::AriaRole;
#[cfg(feature = "overlays")]
use nativeview_view::{
    AnyView, AriaProps, ChildrenFn, ModifierList, Node, OptProp, OptTextProp, PortalKey, Prop, Text,
    View, component,
};

pub use crate::components::feedback::tooltip_trigger::{
    TooltipTrigger, TooltipTriggerContext, apply_tooltip_disabled_pointer_events,
    merge_aria_describedby, use_tooltip_trigger,
};
#[cfg(feature = "overlays")]
use crate::components::interactive::{InteractionProps, use_instance_id};
#[cfg(feature = "overlays")]
use crate::parts::{
    HoverAnchor, HoverContent, OverlayGeometry, OverlayMotionConfig, OverlayMotionOptions, resolve_visit_surface,
    use_overlay_motion_with,
};
#[cfg(feature = "overlays")]
use crate::positioning::{Placement, PositionOptions, Rect, Size, Viewport};
#[cfg(feature = "overlays")]
use crate::recipes::{
    TooltipRecipe, TooltipRecipeProps, TooltipSlots, merge_slot_and_class, try_use_recipe_theme,
};
#[cfg(feature = "overlays")]
use crate::theme::Layer;

/// Scoped provider for a group of sibling [`Tooltip`]s (e.g. a toolbar): shares warm-group
/// handoff (0ms delay + skipped entrance animation when moving between neighboring triggers),
/// immediate dismissal of the previous tooltip on switch, and optional default timing overrides.
#[cfg(feature = "overlays")]
#[component]
pub fn TooltipGroup(
    /// Default cold-hover open delay (ms) for tooltips in this group.
    #[prop(optional, strip_option)]
    open_delay_ms: Option<u32>,
    /// Default hover-grace delay (ms) for tooltips in this group.
    #[prop(optional, strip_option)]
    hover_grace_ms: Option<u32>,
    /// Warm-group window (ms) after a close during which siblings open instantly (`0` disables).
    #[prop(optional, strip_option)]
    warm_window_ms: Option<u32>,
    children: AnyView,
) -> impl View {
    let _ = provide_hover_intent_group_for(
        HoverIntentKind::Tooltip,
        HoverIntentGroupConfig {
            open_delay_ms,
            close_delay_ms: hover_grace_ms,
            warm_window_ms,
        },
    );
    children
}

/// Accessible tooltip (`accessibilityRole="tooltip"`, `aria-describedby` on the real focusable
/// control, hover open delay with warm-group skip & hover-grace bridge, keyboard focus + `Escape`
/// dismiss) anchored in the top layer (`popover="hint"` + `OverlayLayer::Hint`).
#[cfg(feature = "overlays")]
#[component]
#[allow(clippy::too_many_arguments)]
pub fn Tooltip(
    #[prop(default)] content: OptTextProp,
    /// Optional rich child content rendered inside the tooltip bubble (e.g. text + `<Kbd>` chips
    /// + [`crate::TooltipArrow`]); overrides plain `content` text when supplied.
    #[prop(optional, strip_option)]
    content_view: Option<ChildrenFn>,
    #[prop(default)] open: OptProp<bool>,
    #[prop(optional, strip_option, into)] on_open_change: Option<Callback<bool>>,
    /// The focusable trigger: [`TooltipTrigger::Control`] (default) for an enabled control,
    /// [`TooltipTrigger::Wrapper`] for static content or a disabled control.
    #[prop(default)]
    trigger: Prop<TooltipTrigger>,
    /// Hover open delay in ms (inherits from an enclosing [`TooltipGroup`] or `350ms` default;
    /// `0ms` while the warm group is active).
    #[prop(default)]
    open_delay_ms: OptProp<u32>,
    /// Hover-grace delay in ms (inherits from an enclosing [`TooltipGroup`] or `100ms` default)
    /// for pointer travel onto the tooltip text.
    #[prop(default)]
    hover_grace_ms: OptProp<u32>,
    /// `id` of an element that the tooltip points at, in place of the trigger.
    #[prop(default)]
    anchor_id: OptTextProp,
    #[prop(default)] anchor_rect: OptProp<Rect>,
    #[prop(default)] overlay_size: OptProp<Size>,
    #[prop(default)] viewport: OptProp<Viewport>,
    #[prop(default)] position_options: OptProp<PositionOptions>,
    #[prop(default)] motion_config: OptProp<OverlayMotionConfig>,
    /// Shows the content at the [`nativeview_view::PortalTarget`] with this key, for example in a status bar. While there is no
    /// such place, it floats beside the trigger as usual.
    #[prop(optional, strip_option)]
    portal: Option<PortalKey>,
    #[prop(default)] visit_surface: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] slots: TooltipSlots,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let tid_str = untrack(|| test_id.get()).map(std::borrow::Cow::into_owned);
    let resolved_visit = resolve_visit_surface(
        untrack(|| visit_surface.get()),
        tid_str.clone().map(std::borrow::Cow::Owned),
    );
    let base_id = use_instance_id("nv-tooltip", tid_str.as_deref());
    let trigger_id = format!("{base_id}-trigger");
    let bubble_id = format!("{base_id}-bubble");

    let open_copy = open.into_copy();
    let trigger_copy = trigger.into_copy();
    let open_delay_copy = open_delay_ms.into_copy();
    let hover_grace_copy = hover_grace_ms.into_copy();
    let anchor_id = anchor_id.into_copy();
    let anchor_rect = anchor_rect.into_copy();
    let overlay_size = overlay_size.into_copy();
    let viewport = viewport.into_copy();
    let position_options = position_options.into_copy();
    let motion_config = motion_config.into_copy();
    let class_copy = class.into_copy();
    let nv_style = nv_style.into_copy();
    let content_copy = content.into_copy();
    let recipe_theme = try_use_recipe_theme();
    let TooltipSlots {
        root: slot_root,
        trigger: slot_trigger,
        bubble: slot_bubble,
        label: slot_label,
    } = slots;

    let internal_open = Signal::new(false);
    let is_open = move || open_copy.get().unwrap_or_else(|| internal_open.get());

    let ctx_described_by: LocalSignal<Option<String>> =
        LocalSignal::new(untrack(is_open).then(|| bubble_id.clone()));
    let ctx_wrapper_trigger =
        Signal::new(untrack(|| trigger_copy.get()) == TooltipTrigger::Wrapper);

    let bubble_id_eff = bubble_id.clone();
    create_effect(move || {
        let open_now = is_open();
        let wrap = trigger_copy.get() == TooltipTrigger::Wrapper;
        let next_desc = open_now.then(|| bubble_id_eff.clone());
        ctx_described_by.set_if_changed(next_desc);
        let _ = ctx_wrapper_trigger.try_set(wrap);
    });

    let bubble_id_set = bubble_id.clone();
    let set_open = Callback::new(move |next: bool| {
        let controlled = untrack(|| open_copy.get());
        let cur = controlled.unwrap_or_else(|| internal_open.peek());
        if cur == next {
            return;
        }
        if controlled.is_none() {
            let _ = internal_open.try_set(next);
            ctx_described_by.set_if_changed(next.then(|| bubble_id_set.clone()));
        }
        if let Some(handler) = on_open_change {
            let _ = handler.try_call(next);
        }
    });

    let active_group = use_hover_intent_group(HoverIntentKind::Tooltip);
    let intent = use_hover_intent_with_kind(
        HoverIntentKind::Tooltip,
        is_open,
        move || {
            let (od, cd, _) = active_group.resolve_timings(
                open_delay_copy.get(),
                hover_grace_copy.get(),
                TOOLTIP_OPEN_DELAY_MS,
                TOOLTIP_CLOSE_DELAY_MS,
            );
            (od, cd)
        },
        set_open,
    );

    let trigger_id_focus = trigger_id.clone();
    let trigger_id_target = trigger_id.clone();
    let on_child_focus = Callback::new(move |()| intent.focus_for(Some(&trigger_id_focus)));
    let on_child_focus_target = Callback::new(move |control_id: Option<String>| {
        if let Some(cid) = control_id.as_deref() {
            intent.focus_for_targets(&[trigger_id_target.as_str(), cid]);
        } else {
            intent.focus_for(Some(&trigger_id_target));
        }
    });
    let on_child_blur = Callback::new(move |()| intent.blur());
    provide_context(TooltipTriggerContext {
        described_by: ctx_described_by,
        wrapper_trigger: ctx_wrapper_trigger,
        on_focus: on_child_focus,
        on_focus_target: on_child_focus_target,
        on_blur: on_child_blur,
    });

    let anchor = HoverAnchor {
        intent,
        anchor_id,
        anchor_rect,
        overlay_size,
        viewport,
        options: CopyProp::from_derived(move || {
            position_options.get().unwrap_or_else(|| PositionOptions::new(Placement::Top).with_offset(6.0))
        }),
        estimate: (Size::new(160.0, 32.0), 3.0),
    };
    intent.set_origin(move || anchor.rect());
    let resolve_tip = move || {
        let props = TooltipRecipeProps {
            wrapper_trigger: ctx_wrapper_trigger.get(),
            instant: intent.is_instant(),
        };
        match recipe_theme {
            Some(sig) => sig.with(|rt| rt.resolve_tooltip(&props)),
            None => TooltipRecipe.resolve_slots(&props),
        }
    };

    let open_signal_copy = CopyProp::from_derived(is_open);
    let motion_cfg = CopyProp::from_derived(move || {
        motion_config.get().unwrap_or(OverlayMotionConfig::TOOLTIP)
    });
    let mut motion_opts = OverlayMotionOptions::reactive(motion_cfg)
        .instant(move || intent.is_instant())
        .morph_delta(move || intent.morph_delta())
        .geometry(move || anchor.geometry())
        .size_hint(move || {
            overlay_size
                .get()
                .map(OverlayGeometry::from_positioning_size)
        })
        .fallback_geometry(OverlayGeometry::from_size(160.0, 32.0));
    if let Some(surface) = resolved_visit {
        motion_opts = motion_opts.visit_surface(surface);
    }
    let motion = use_overlay_motion_with(open_signal_copy, motion_opts);

    let bubble = HoverContent {
        anchor,
        motion,
        portal,
        trigger_id: trigger_id.clone(),
        id: bubble_id,
        slot: "tooltip-bubble",
        style: TypedStyle::new(),
        z_index: Layer::Tooltip.z(),
        is_open: open_signal_copy,
        close_on_escape: CopyProp::from_static(true),
        close_on_press_outside: false,
        keep_mounted: false,
    };
    let bubble_view = bubble.view(move |node, is_placed| {
        // In a place, only the slots of the app apply: the text looks like its surroundings.
        let own = slot_bubble.clone();
        let label = slot_label.clone();
        let text = match &content_view {
            Some(render) => render.call(),
            None => AnyView::new(
                Text(move || content_copy.get().unwrap_or(std::borrow::Cow::Borrowed("")))
                    .data_slot("tooltip-label")
                    .class(move || if is_placed.get() { label.clone() } else { resolve_tip().label.merge(label.clone()) }),
            ),
        };
        node.aria(AriaProps::new().role(AriaRole::Tooltip))
            .class(move || if is_placed.get() { own.clone() } else { resolve_tip().bubble.merge(own.clone()) })
            .child(text)
    });

    let wrapper_desc = OptTextProp::Derived(Box::new(move || {
        if ctx_wrapper_trigger.get() {
            ctx_described_by.get().map(std::borrow::Cow::Owned)
        } else {
            None
        }
    }));

    Node::new()
        .test_id(base_id)
        .data_slot("tooltip")
        .with(with)
        .class(move || {
            merge_slot_and_class(resolve_tip().root, slot_root.clone(), class_copy.get())
        })
        .style(move || TypedStyle::new().merge_opt(nv_style.get().as_ref()))
        .child(
            intent
                .bind_trigger_with_id(Some(trigger_id.clone()), Node::new())
                .debug_id(trigger_id.clone())
                .test_id(trigger_id)
                .data_slot("tooltip-trigger")
                .aria(AriaProps::new().described_by(wrapper_desc))
                .with(
                    InteractionProps::new()
                        .tab_index(move || ctx_wrapper_trigger.get().then_some(0i16)),
                )
                .class(move || resolve_tip().trigger.merge(slot_trigger.clone()))
                .on_key(InteractionEvent::KeyDown, move |cx| {
                    intent.escape_key(cx);
                })
                .child(children),
        )
        .child(bubble_view)
}
