//! Accessible anchored [`HoverCard`] overlay wrapping an arbitrary trigger view and presenting a
//! rich interactive card on pointer hover (with open delay + hover-grace bridge over card content),
//! optional click toggle, keyboard focus, and `Escape` dismissal.

use nativeview_abi::InteractionEvent;
use nativeview_interop::traits::{ContainerSize, use_trait};
use nativeview_primitives::hover_intent::{
    HOVER_CARD_CLOSE_DELAY_MS, HOVER_CARD_OPEN_DELAY_MS, HoverIntentGroupConfig, HoverIntentKind,
    provide_hover_intent_group_for, use_hover_intent_group, use_hover_intent_with_kind,
};
use nativeview_reactive::{Callback, CopyProp, Signal, untrack};
use nativeview_style::{SlotRecipe, StyleSpec, TypedStyle};
use nativeview_tables::tables::{AriaRole, AriaTriState, OverlayLayer};
use nativeview_view::{
    AnyView, AriaProps, ChildrenFn, ModifierList, Node, OptProp, OptTextProp, Prop, Show, View,
    component,
};

use crate::components::actions::is_activation_key;
use crate::components::interactive::{InteractionProps, use_instance_id};
use crate::components::overlays::{
    anchored_position_data, apply_anchored_viewport_bounds, lookup_popover_anchor_rect,
    resolve_anchored_position,
};
use crate::parts::{
    OverlayGeometry, OverlayMotionConfig, OverlayMotionOptions, OverlaySpec,
    provide_overlay_placement, resolve_visit_surface, use_is_rtl, use_overlay_motion_with,
};
use crate::positioning::{Placement, PositionOptions, Rect, Size, Viewport};
use crate::recipes::{
    HoverCardRecipe, HoverCardRecipeProps, HoverCardSlots, merge_slot_and_class,
    try_use_recipe_theme,
};
use crate::theme::{Layer, use_theme};

/// Scoped provider for a group of sibling [`HoverCard`]s: shares warm-group handoff, immediate
/// peer dismissal, and optional default timing overrides.
#[component]
pub fn HoverCardGroup(
    /// Default cold-hover open delay (ms) for hover cards in this group.
    #[prop(optional, strip_option)]
    open_delay_ms: Option<u32>,
    /// Default close grace (ms) for hover cards in this group.
    #[prop(optional, strip_option)]
    close_delay_ms: Option<u32>,
    /// Warm-group window (ms) after a close during which siblings open instantly (`0` disables).
    #[prop(optional, strip_option)]
    warm_window_ms: Option<u32>,
    children: AnyView,
) -> impl View {
    let _ = provide_hover_intent_group_for(
        HoverIntentKind::HoverCard,
        HoverIntentGroupConfig {
            open_delay_ms,
            close_delay_ms,
            warm_window_ms,
        },
    );
    children
}

/// Anchored rich hover/click card wrapping an arbitrary `trigger` view.
///
/// Unlike [`crate::Tooltip`] (plain text only, `role="tooltip"`), `HoverCard` hosts arbitrary
/// interactive `children` (links, actions, metadata previews) with hover-grace bridging and optional
/// click toggle (`open_on_click`). The pointer may cross the gap between trigger and card along
/// the safe-polygon corridor without the card closing (`nativeview_primitives::hover_intent`).
/// The card sits in the hint overlay layer (`OverlayLayer::Hint`, `popover="hint"` on Web), so
/// opening it never closes an open popover or menu; an outside press or `Escape` closes it.
/// Touch contacts never open it by hover: use `open_on_click` or keyboard focus.
///
/// Positioning is resolved automatically at runtime via `Overlay::anchor_id` (CSS Anchor
/// Positioning / JS fallback on Web; `LaidOutScene::reconcile_overlays_with_transform` across Skia and all
/// native hosts, including inline [`crate::TextSpan`] anchors). Pass `anchor_id` to anchor to an
/// external node instead of the wrapped trigger; `anchor_rect` and `viewport` are purely optional
/// overrides for deterministic SSR/headless clamping.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn HoverCard(
    trigger: AnyView,
    #[prop(default)] open: OptProp<bool>,
    #[prop(optional, strip_option, into)] on_open_change: Option<Callback<bool>>,
    #[prop(default)] open_delay_ms: OptProp<u32>,
    #[prop(default)] close_delay_ms: OptProp<u32>,
    #[prop(default = false)] open_on_click: Prop<bool>,
    #[prop(default = true)] close_on_escape: Prop<bool>,
    #[prop(default = false)] keep_mounted: bool,
    #[prop(default = false)] inline: bool,
    #[prop(default)] anchor_id: OptTextProp,
    #[prop(default)] placement: OptProp<Placement>,
    #[prop(default)] anchor_rect: OptProp<Rect>,
    #[prop(default)] overlay_size: OptProp<Size>,
    #[prop(default)] viewport: OptProp<Viewport>,
    #[prop(default)] position_options: OptProp<PositionOptions>,
    #[prop(default)] motion_config: OptProp<OverlayMotionConfig>,
    #[prop(default)] visit_surface: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] slots: HoverCardSlots,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: ChildrenFn,
) -> impl View {
    let tid_str = untrack(|| test_id.get()).map(std::borrow::Cow::into_owned);
    let resolved_visit = resolve_visit_surface(
        untrack(|| visit_surface.get()),
        tid_str.clone().map(std::borrow::Cow::Owned),
    );
    let base_id = use_instance_id("nv-hover-card", tid_str.as_deref());
    let trigger_id = format!("{base_id}-trigger");
    let content_id = format!("{base_id}-content");

    let open_copy = open.into_copy();
    let open_delay_copy = open_delay_ms.into_copy();
    let close_delay_copy = close_delay_ms.into_copy();
    let open_on_click_copy = open_on_click.into_copy();
    let close_esc_copy = close_on_escape.into_copy();
    let anchor_id_copy = anchor_id.into_copy();
    let placement_copy = placement.into_copy();
    let anchor_rect = anchor_rect.into_copy();
    let overlay_size = overlay_size.into_copy();
    let viewport = viewport.into_copy();
    let position_options = position_options.into_copy();
    let motion_config = motion_config.into_copy();
    let class_copy = class.into_copy();
    let nv_style = nv_style.into_copy();
    let recipe_theme = try_use_recipe_theme();
    let HoverCardSlots {
        root: slot_root,
        trigger: slot_trigger,
        content: slot_content,
    } = slots;

    let internal_open = Signal::new(false);
    let is_open = move || open_copy.get().unwrap_or_else(|| internal_open.get());

    let set_open = Callback::new(move |next: bool| {
        let controlled = untrack(|| open_copy.get());
        let cur = controlled.unwrap_or_else(|| internal_open.peek());
        if cur == next {
            return;
        }
        if controlled.is_none() {
            let _ = internal_open.try_set(next);
        }
        if let Some(handler) = on_open_change {
            let _ = handler.try_call(next);
        }
    });
    let active_group = use_hover_intent_group(HoverIntentKind::HoverCard);
    let intent = use_hover_intent_with_kind(
        HoverIntentKind::HoverCard,
        is_open,
        move || {
            let (od, cd, _) = active_group.resolve_timings(
                open_delay_copy.get(),
                close_delay_copy.get(),
                HOVER_CARD_OPEN_DELAY_MS,
                HOVER_CARD_CLOSE_DELAY_MS,
            );
            (od, cd)
        },
        set_open,
    );

    let resolve_hc = move || {
        let props = HoverCardRecipeProps {
            inline,
            instant: intent.is_instant(),
        };
        match recipe_theme {
            Some(sig) => sig.with(|rt| rt.resolve_hover_card(&props)),
            None => HoverCardRecipe.resolve_slots(&props),
        }
    };

    let open_signal_copy = CopyProp::from_derived(is_open);
    let motion_cfg = CopyProp::from_derived(move || {
        motion_config.get().unwrap_or(OverlayMotionConfig::STANDARD)
    });
    let mut motion_opts = OverlayMotionOptions::reactive(motion_cfg)
        .instant(move || intent.is_instant())
        .geometry(move || {
            let anchor = anchor_rect.get().or_else(|| {
                anchor_id_copy
                    .get()
                    .filter(|s| !s.is_empty())
                    .and_then(|aid| lookup_popover_anchor_rect(aid.as_ref()))
                    .or_else(|| {
                        intent
                            .trigger_layout_rect()
                            .filter(|r| r.width > 0.0 || r.height > 0.0)
                            .map(|r| Rect::new(r.x, r.y, r.width, r.height))
                    })
            });
            OverlayGeometry::from_measured_rect(anchor, intent.content_layout_rect())
        })
        .size_hint(move || {
            overlay_size
                .get()
                .map(OverlayGeometry::from_positioning_size)
        })
        .fallback_geometry(OverlayGeometry::from_size(280.0, 160.0));
    if let Some(surface) = resolved_visit {
        motion_opts = motion_opts.visit_surface(surface);
    }
    let motion = use_overlay_motion_with(open_signal_copy, motion_opts);

    let trigger_id_panel = trigger_id.clone();
    let content_id_panel = content_id.clone();
    let card_view = Show::new(
        Prop::Derived(Box::new(move || keep_mounted || motion.is_mounted())),
        move || {
            let tid_inner = trigger_id_panel.clone();
            let cid_inner = content_id_panel.clone();
            let children = children.clone();

            let compute_pos = move || {
                let theme = use_theme();
                let opts = position_options.get().unwrap_or_else(|| {
                    PositionOptions::new(placement_copy.get().unwrap_or(Placement::BottomStart))
                        .with_offset(8.0)
                });
                let est_scale = theme.text_scale.clamp(1.0, 2.5);
                let live_anchor = anchor_rect.get().or_else(|| {
                    anchor_id_copy
                        .get()
                        .filter(|s| !s.is_empty())
                        .and_then(|aid| lookup_popover_anchor_rect(aid.as_ref()))
                        .or_else(|| {
                            intent
                                .trigger_layout_rect()
                                .filter(|r| r.width > 0.0 || r.height > 0.0)
                                .map(|r| Rect::new(r.x, r.y, r.width, r.height))
                        })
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
                    Size::new(280.0 * est_scale, 160.0 * est_scale),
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

            let card_mod = crate::parts::html_popover_mod(move || {
                let mounted_now = motion.is_mounted();
                let logical_open = is_open();
                let is_exiting = mounted_now && !logical_open;
                let (opts, computed) = compute_pos();
                let mut data = anchored_position_data(opts.placement, computed);
                if intent.is_instant() {
                    data.push(("instant".to_owned(), "true".to_owned()));
                }
                let effective_anchor = anchor_id_copy
                    .get()
                    .filter(|s| !s.is_empty())
                    .map(std::borrow::Cow::into_owned)
                    .unwrap_or_else(|| tid_inner.clone());
                (
                    mounted_now,
                    OverlaySpec::anchored(OverlayLayer::Hint, effective_anchor, mounted_now, opts)
                        .with_close_on_escape(!is_exiting && close_esc_copy.get())
                        .with_light_dismiss(!is_exiting)
                        .with_manual(is_exiting),
                    data,
                )
            });

            let sc = slot_content.clone();
            intent
                .bind_content(Node::new())
                .debug_id(cid_inner.clone())
                .test_id(cid_inner)
                .data_slot("hover-card-content")
                .with(card_mod)
                .with(motion.modifier(
                    move || {
                        let (opts, computed) = compute_pos();
                        computed.map_or(opts.placement, |p| p.placement)
                    },
                    || use_is_rtl(None),
                ))
                .aria(AriaProps::new().role(AriaRole::Dialog))
                .with(InteractionProps::new().focusable(true).tab_index(-1i16))
                .class(move || resolve_hc().content.merge(sc.clone()))
                .style(move || {
                    let (_, computed) = compute_pos();
                    apply_anchored_viewport_bounds(
                        TypedStyle::new().z_index(Layer::Popover.z()),
                        computed,
                    )
                })
                .child(children.call())
        },
    );

    Node::new()
        .test_id(base_id)
        .data_slot("hover-card")
        .with(with)
        .class(move || merge_slot_and_class(resolve_hc().root, slot_root.clone(), class_copy.get()))
        .style(move || {
            let base = if inline {
                TypedStyle::new().display(nativeview_tables::tables::Display::Inline)
            } else {
                TypedStyle::new()
            };
            base.merge_opt(nv_style.get().as_ref())
        })
        .child(
            intent
                .bind_trigger_with_id(Some(trigger_id.clone()), Node::new())
                .debug_id(trigger_id.clone())
                .test_id(trigger_id)
                .data_slot("hover-card-trigger")
                .class(move || resolve_hc().trigger.merge(slot_trigger.clone()))
                .style(move || {
                    if inline {
                        TypedStyle::new().display(nativeview_tables::tables::Display::Inline)
                    } else {
                        TypedStyle::new()
                    }
                })
                .aria(
                    AriaProps::new()
                        .expanded(move || {
                            Some(if is_open() {
                                AriaTriState::True
                            } else {
                                AriaTriState::False
                            })
                        })
                        .controls(content_id),
                )
                .on_press(move |_| {
                    if untrack(|| open_on_click_copy.get()) {
                        intent.toggle();
                    }
                })
                .on_key(InteractionEvent::KeyDown, move |cx| {
                    if untrack(|| close_esc_copy.get()) && intent.escape_key(cx) {
                        return;
                    }
                    if untrack(|| open_on_click_copy.get()) && is_activation_key(cx.event()) {
                        cx.stop_propagation();
                        intent.toggle();
                    }
                })
                .child(trigger),
        )
        .child(card_view)
}
