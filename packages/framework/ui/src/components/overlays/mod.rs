//! Accessible overlay components: [`Dialog`] / [`Modal`], [`Popover`], [`PopoverAnchor`],
//! [`PopoverArrow`], [`Tooltip`], [`TooltipArrow`], [`HoverCard`], [`ContextMenu`], and
//! re-exported [`DropdownMenu`] / [`MenuItem`].

#[cfg(feature = "button")]
pub mod alert_dialog;
pub mod arrow;
pub mod bottom_sheet;
pub(crate) mod close;
pub mod context_menu;
pub mod dialog;
pub mod drawer;
pub mod dropdown;
pub mod helpers;
pub(crate) mod hover_anchor;
pub mod hover_card;
pub mod menu;
pub mod sheet;

use std::borrow::Cow;

use nativeview_abi::InteractionEvent;
use nativeview_interop::traits::{ContainerSize, use_trait};
use nativeview_reactive::{Callback, CopyProp, create_effect, untrack};
use nativeview_style::{SlotRecipe, StyleSpec, TypedStyle};
use nativeview_tables::tables::{AriaRole, AriaTriState, OverlayLayer};
use nativeview_view::{
    AnyView, AriaProps, ChildrenFn, ModifierList, Node, OptProp, OptTextProp, Prop, Show, Text,
    View, component, use_node_rect_when, use_node_ref,
};

#[cfg(feature = "button")]
pub use self::alert_dialog::AlertDialog;
pub use self::arrow::{
    OverlayArrowSurface, PopoverAnchor, PopoverArrow, TooltipArrow, lookup_popover_anchor_rect,
};
pub use self::bottom_sheet::{
    BottomSheet, SheetObstructionProvider, use_sheet_obstruction_height,
};
pub use self::context_menu::ContextMenu;
pub use self::dialog::{Dialog, Modal};
pub use self::drawer::Drawer;
pub use self::helpers::{
    TrapCleanupState, anchored_position_data, apply_anchored_viewport_bounds,
    register_trap_cleanup, resolve_anchored_position,
};
pub use self::hover_card::{HoverCard, HoverCardGroup};
pub use crate::components::dropdown::{DropdownMenu, MenuItem};
pub use crate::components::feedback::tooltip::TooltipGroup;
use crate::components::interactive::{InteractionProps, use_instance_id};
pub use crate::components::tooltip::Tooltip;
pub use crate::parts::MenuItemKind;
use crate::parts::{
    OverlayGeometry, OverlayMotionConfig, OverlayMotionOptions, OverlaySpec,
    provide_overlay_placement, resolve_visit_surface, use_close_latch, use_is_rtl,
    use_overlay_motion_with,
};
use crate::positioning::{Placement, PositionOptions, Rect, Size, Viewport};
use crate::recipes::{
    PopoverRecipe, PopoverRecipeProps, PopoverSlots, merge_slot_and_class, try_use_recipe_theme,
};
use crate::theme::{Layer, use_theme};
pub use nativeview_primitives::hover_intent::{
    HOVER_CARD_CLOSE_DELAY_MS, HOVER_CARD_OPEN_DELAY_MS,
};

/// Accessible anchored popover (`aria-expanded`, `aria-controls`, `Escape` dismiss) with
/// custom trigger body support (`trigger: AnyView` preserving `trigger_label` as accessible name),
/// external anchoring (`anchor_id` / [`PopoverAnchor`]), [`PopoverArrow`] placement context,
/// and origin-aware interruptible enter/exit motion.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn Popover(
    open: Prop<bool>,
    #[prop(default)] trigger_label: OptTextProp,
    #[prop(optional, strip_option)] trigger: Option<AnyView>,
    #[prop(optional, strip_option, into)] on_open_change: Option<Callback<bool>>,
    #[prop(default = true)] close_on_escape: Prop<bool>,
    #[prop(default = false)] keep_mounted: bool,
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
    #[prop(default)] slots: PopoverSlots,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: ChildrenFn,
) -> impl View {
    let open_copy = open.into_copy();
    let trigger_label_copy = trigger_label.into_copy();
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
    let PopoverSlots {
        root: slot_root,
        trigger: slot_trigger,
        trigger_label: slot_trigger_label,
        content: slot_content,
    } = slots;

    let resolve_popover = move || {
        let props = PopoverRecipeProps {
            open: open_copy.get(),
            ..PopoverRecipeProps::default()
        };
        match recipe_theme {
            Some(sig) => sig.with(|rt| rt.resolve_popover(&props)),
            None => PopoverRecipe.resolve_slots(&props),
        }
    };

    let tid_init = untrack(|| test_id.get()).map(Cow::into_owned);
    let resolved_visit = resolve_visit_surface(
        untrack(|| visit_surface.get()),
        tid_init.clone().map(Cow::Owned),
    );
    let base_id = use_instance_id("nv-popover", tid_init.as_deref());
    let trigger_id = format!("{base_id}-trigger");
    let content_id = format!("{base_id}-content");

    let latch = use_close_latch(open_copy);
    let motion_cfg = CopyProp::from_derived(move || {
        motion_config.get().unwrap_or(OverlayMotionConfig::STANDARD)
    });
    let mut motion_opts = OverlayMotionOptions::reactive(motion_cfg)
        .size_hint(move || {
            overlay_size
                .get()
                .map(OverlayGeometry::from_positioning_size)
        })
        .fallback_geometry(OverlayGeometry::from_size(240.0, 140.0));
    if let Some(surface) = resolved_visit {
        motion_opts = motion_opts.visit_surface(surface);
    }
    let motion = use_overlay_motion_with(open_copy, motion_opts);
    let trigger_ref = use_node_ref();
    let trigger_rect =
        use_node_rect_when(trigger_ref, move || open_copy.get() || motion.is_mounted());
    let content_ref = use_node_ref();
    let content_rect =
        use_node_rect_when(content_ref, move || open_copy.get() || motion.is_mounted());
    create_effect(move || {
        let anchor = anchor_rect.get().or_else(|| {
            anchor_id_copy
                .get()
                .filter(|s| !s.is_empty())
                .and_then(|aid| lookup_popover_anchor_rect(aid.as_ref()))
                .or_else(|| {
                    trigger_rect
                        .get()
                        .filter(|r| r.width > 0.0 || r.height > 0.0)
                        .map(|r| Rect::new(r.x, r.y, r.width, r.height))
                })
        });
        motion.record_geometry(OverlayGeometry::from_measured_rect(
            anchor,
            content_rect.get(),
        ));
    });

    let controlled = on_open_change.is_some();
    let trigger_invoker = crate::parts::html_invoker_mod(
        OptTextProp::Static(Some(Cow::Borrowed("button"))),
        OptTextProp::default(),
        OptTextProp::default(),
        OptTextProp::Static((!controlled).then_some(Cow::Borrowed("toggle-popover"))),
        OptTextProp::Static((!controlled).then(|| Cow::Owned(content_id.clone()))),
        OptTextProp::Static((!controlled).then(|| Cow::Owned(content_id.clone()))),
        OptTextProp::Static((!controlled).then_some(Cow::Borrowed("toggle"))),
    );

    let trigger_id_panel = trigger_id.clone();
    let content_id_panel = content_id.clone();
    let content_view = Show::new(
        Prop::Derived(Box::new(move || keep_mounted || motion.is_mounted())),
        move || {
            let tid_inner = trigger_id_panel.clone();
            let cid_inner = content_id_panel.clone();
            let children = children.clone();

            let compute_pos = move || {
                let theme = use_theme();
                let opts = position_options.get().unwrap_or_else(|| {
                    placement_copy
                        .get()
                        .map(PositionOptions::new)
                        .unwrap_or_default()
                });
                let est_scale = theme.text_scale.clamp(1.0, 2.5);
                let live_anchor = anchor_rect.get().or_else(|| {
                    anchor_id_copy
                        .get()
                        .filter(|s| !s.is_empty())
                        .and_then(|aid| lookup_popover_anchor_rect(aid.as_ref()))
                        .or_else(|| {
                            trigger_rect
                                .get()
                                .filter(|r| r.width > 0.0 || r.height > 0.0)
                                .map(|r| Rect::new(r.x, r.y, r.width, r.height))
                        })
                });
                let live_size = overlay_size.get().or_else(|| {
                    content_rect
                        .get()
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
                    Size::new(240.0 * est_scale, 140.0 * est_scale),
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

            let popover_mod = crate::parts::html_popover_mod(move || {
                let is_mounted = motion.is_mounted();
                let is_logical_open = open_copy.get();
                let is_exiting = is_mounted && !is_logical_open;
                let (opts, computed) = compute_pos();
                let data = anchored_position_data(opts.placement, computed);
                let effective_anchor = anchor_id_copy
                    .get()
                    .filter(|s| !s.is_empty())
                    .map(Cow::into_owned)
                    .unwrap_or_else(|| tid_inner.clone());
                (
                    is_mounted,
                    OverlaySpec::anchored(
                        OverlayLayer::Popover,
                        effective_anchor,
                        is_mounted,
                        opts,
                    )
                    .with_close_on_escape(!is_exiting && close_esc_copy.get())
                    .with_light_dismiss(!is_exiting)
                    .with_manual(is_exiting),
                    data,
                )
            });

            let sc = slot_content.clone();
            Node::new()
                .node_ref(content_ref)
                .debug_id(cid_inner.clone())
                .test_id(cid_inner)
                .data_slot("popover-content")
                .with(popover_mod)
                .with(motion.modifier(
                    move || {
                        let (opts, computed) = compute_pos();
                        computed.map_or(opts.placement, |p| p.placement)
                    },
                    || use_is_rtl(None),
                ))
                .aria(AriaProps::new().role(AriaRole::Dialog))
                .with(InteractionProps::new().focusable(true).tab_index(-1i16))
                .class(move || resolve_popover().content.merge(sc.clone()))
                .style(move || {
                    let (_, computed) = compute_pos();
                    let style = TypedStyle::new().z_index(Layer::Popover.z()).focus_mark_none();
                    apply_anchored_viewport_bounds(style, computed)
                })
                .on_custom("close", move |_| {
                    let _ = latch.close_callback(on_open_change);
                })
                .child(children.call())
        },
    );

    let has_custom_trigger = trigger.is_some();
    let trigger_body = match trigger {
        Some(custom) => custom,
        None => AnyView::new(
            Text(move || trigger_label_copy.get().unwrap_or(Cow::Borrowed("")))
                .data_slot("popover-trigger-label")
                .class(move || {
                    resolve_popover()
                        .trigger_label
                        .merge(slot_trigger_label.clone())
                }),
        ),
    };

    let trigger_aria_label = OptTextProp::Derived(Box::new(move || {
        has_custom_trigger
            .then(|| trigger_label_copy.get())
            .flatten()
    }));

    Node::new()
        .test_id(base_id)
        .data_slot("popover")
        .with(with)
        .class(move || {
            merge_slot_and_class(resolve_popover().root, slot_root.clone(), class_copy.get())
        })
        .style(move || TypedStyle::new().merge_opt(nv_style.get().as_ref()))
        .child(
            Node::new()
                .node_ref(trigger_ref)
                .debug_id(trigger_id.clone())
                .test_id(trigger_id)
                .data_slot("popover-trigger")
                .with(trigger_invoker)
                .aria(
                    AriaProps::new()
                        .role(AriaRole::Button)
                        .label(trigger_aria_label)
                        .expanded(move || {
                            Some(if open_copy.get() {
                                AriaTriState::True
                            } else {
                                AriaTriState::False
                            })
                        })
                        .controls(content_id),
                )
                .with(InteractionProps::new().focusable(true).tab_index(0i16))
                .class(move || resolve_popover().trigger.merge(slot_trigger.clone()))
                .on_press(move |_| latch.toggle_callback(on_open_change))
                .on_key(InteractionEvent::KeyDown, move |cx| {
                    if nativeview_primitives::is_activation_key(cx.event()) {
                        cx.stop_propagation();
                        latch.toggle_callback(on_open_change);
                    }
                })
                .child(trigger_body),
        )
        .child(content_view)
}
