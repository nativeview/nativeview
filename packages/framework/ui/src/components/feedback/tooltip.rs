//! Accessible `Tooltip` component with `accessibilityRole="tooltip"`, `aria-describedby`
//! delivered onto the real focusable control via [`TooltipTriggerContext`], live pointer hover
//! (350ms delay, 0ms warm-group skip, 100ms close grace with a safe-polygon corridor onto the
//! tooltip text) from the shared `nativeview_primitives::hover_intent`, keyboard focus/blur,
//! `Escape` dismissal without moving focus, and top-layer `popover="hint"` + `OverlayLayer::Hint`
//! anchoring.

#[cfg(feature = "overlays")]
use nativeview_abi::InteractionEvent;
#[cfg(feature = "overlays")]
use nativeview_interop::traits::{ContainerSize, use_trait};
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
use nativeview_tables::tables::{AriaRole, OverlayLayer};
#[cfg(feature = "overlays")]
use nativeview_view::{
    AnyView, AriaProps, ChildrenFn, ModifierList, Node, OptProp, OptTextProp, Prop, Show, Text,
    View, component,
};

pub use crate::components::feedback::tooltip_trigger::{
    TooltipTrigger, TooltipTriggerContext, apply_tooltip_disabled_pointer_events,
    merge_aria_describedby, use_tooltip_trigger,
};
#[cfg(feature = "overlays")]
use crate::components::interactive::{InteractionProps, use_instance_id};
#[cfg(feature = "overlays")]
use crate::components::overlays::resolve_anchored_position;
#[cfg(feature = "overlays")]
use crate::parts::{
    OverlayGeometry, OverlayMotionConfig, OverlayMotionOptions, OverlaySpec,
    provide_overlay_placement, resolve_visit_surface, use_is_rtl, use_overlay_motion_with,
};
#[cfg(feature = "overlays")]
use crate::positioning::{Placement, PositionOptions, Rect, Size, Viewport};
#[cfg(feature = "overlays")]
use crate::recipes::{
    TooltipRecipe, TooltipRecipeProps, TooltipSlots, merge_slot_and_class, try_use_recipe_theme,
};
#[cfg(feature = "overlays")]
use crate::theme::{Layer, use_theme};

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
    #[prop(default)] anchor_rect: OptProp<Rect>,
    #[prop(default)] overlay_size: OptProp<Size>,
    #[prop(default)] viewport: OptProp<Viewport>,
    #[prop(default)] position_options: OptProp<PositionOptions>,
    #[prop(default)] motion_config: OptProp<OverlayMotionConfig>,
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
        .geometry(move || {
            let anchor = anchor_rect.get().or_else(|| {
                intent
                    .trigger_layout_rect()
                    .filter(|r| r.width > 0.0 || r.height > 0.0)
                    .map(|r| Rect::new(r.x, r.y, r.width, r.height))
            });
            OverlayGeometry::from_measured_rect(anchor, intent.content_layout_rect())
        })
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

    let bubble_id_show = bubble_id.clone();
    let trigger_id_show = trigger_id.clone();
    let bubble_view = Show::new(
        Prop::Derived(Box::new(move || motion.is_mounted())),
        move || {
            let bubble_id_inner = bubble_id_show.clone();
            let trigger_id_inner = trigger_id_show.clone();
            let sb = slot_bubble.clone();
            let sl = slot_label.clone();
            let rich_content = content_view.clone();

            let compute_pos = move || {
                let theme = use_theme();
                let opts = position_options
                    .get()
                    .unwrap_or_else(|| PositionOptions::new(Placement::Top).with_offset(6.0));
                let est_scale = theme.text_scale.clamp(1.0, 3.0);
                let live_anchor = anchor_rect.get().or_else(|| {
                    intent
                        .trigger_layout_rect()
                        .filter(|r| r.width > 0.0 || r.height > 0.0)
                        .map(|r| Rect::new(r.x, r.y, r.width, r.height))
                });
                let live_size = overlay_size.get().or_else(|| {
                    intent
                        .content_layout_rect()
                        .filter(|r| r.width > 1.0 && r.height > 1.0)
                        .map(|r| Size::new(r.width, r.height))
                });
                let live_vp = viewport.get().or_else(|| {
                    let cs = use_trait::<ContainerSize>();
                    (cs.width > 1.0 && cs.height > 1.0).then(|| Viewport::new(cs.width, cs.height))
                });
                let computed = resolve_anchored_position(
                    live_anchor,
                    live_size,
                    live_vp,
                    Some(opts.clone()),
                    Size::new(160.0 * est_scale, 32.0 * est_scale),
                );
                (opts, computed)
            };

            provide_overlay_placement(
                CopyProp::from_derived(move || {
                    let (opts, computed) = compute_pos();
                    computed.map_or(opts.placement, |p| p.placement)
                }),
                CopyProp::from_derived(move || {
                    let (_, computed) = compute_pos();
                    computed.map(|p| (p.arrow_x, p.arrow_y))
                }),
            );

            let tip_mod = crate::parts::html_popover_mod(move || {
                let (default_tip_opts, computed) = compute_pos();
                let is_mounted = motion.is_mounted();
                let logical_open = is_open();
                let pos_placement = computed
                    .map(|p| p.placement.to_string())
                    .unwrap_or_else(|| default_tip_opts.placement.to_string());
                let mut tip_data = vec![("placement".to_owned(), pos_placement)];
                if intent.is_instant() {
                    tip_data.push(("instant".to_owned(), "true".to_owned()));
                }
                if let Some(pos) = computed {
                    tip_data.push(("x".to_owned(), format!("{:.2}", pos.x)));
                    tip_data.push(("y".to_owned(), format!("{:.2}", pos.y)));
                    tip_data.push((
                        "flipped".to_owned(),
                        if pos.flipped { "true" } else { "false" }.to_owned(),
                    ));
                    tip_data.push((
                        "shifted".to_owned(),
                        if pos.shifted { "true" } else { "false" }.to_owned(),
                    ));
                    if let Some(ax) = pos.arrow_x {
                        tip_data.push(("arrow-x".to_owned(), format!("{ax:.2}")));
                    }
                    if let Some(ay) = pos.arrow_y {
                        tip_data.push(("arrow-y".to_owned(), format!("{ay:.2}")));
                    }
                }
                (
                    is_mounted,
                    OverlaySpec::anchored(
                        OverlayLayer::Hint,
                        trigger_id_inner.clone(),
                        is_mounted,
                        default_tip_opts,
                    )
                    .with_close_on_escape(logical_open)
                    .with_manual(!logical_open),
                    tip_data,
                )
            });

            let inner_view = match rich_content {
                Some(render_fn) => render_fn.call(),
                None => AnyView::new(
                    Text(move || content_copy.get().unwrap_or(std::borrow::Cow::Borrowed("")))
                        .data_slot("tooltip-label")
                        .class(move || resolve_tip().label.merge(sl.clone())),
                ),
            };

            intent
                .bind_content(Node::new())
                .debug_id(bubble_id_inner.clone())
                .test_id(bubble_id_inner)
                .data_slot("tooltip-bubble")
                .aria(AriaProps::new().role(AriaRole::Tooltip))
                .with(tip_mod)
                .with(motion.modifier(
                    move || {
                        let (opts, computed) = compute_pos();
                        computed.map_or(opts.placement, |p| p.placement)
                    },
                    || use_is_rtl(None),
                ))
                .class(move || resolve_tip().bubble.merge(sb.clone()))
                .style(move || {
                    let (_, computed) = compute_pos();
                    crate::components::overlays::apply_anchored_viewport_bounds(
                        TypedStyle::new().z_index(Layer::Tooltip.z()),
                        computed,
                    )
                })
                .child(inner_view)
        },
    );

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
