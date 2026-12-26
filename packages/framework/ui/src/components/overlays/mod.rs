//! Accessible overlay components: [`Dialog`] / [`Modal`], [`Popover`], [`Tooltip`],
//! and re-exported [`DropdownMenu`] / [`MenuItem`].

pub mod bottom_sheet;
pub(crate) mod close;
pub mod context_menu;
pub mod dialog;
pub mod dropdown;
pub(crate) mod dropdown_sub;
pub mod helpers;
pub mod hover_card;
pub mod sheet;

use std::borrow::Cow;

use nativeview_abi::InteractionEvent;
use nativeview_reactive::{untrack, Callback};
use nativeview_style::{SlotRecipe, StyleSpec, TypedStyle};
use nativeview_tables::tables::{AriaRole, AriaTriState, OverlayLayer};
use nativeview_view::{
    component, AriaProps, ChildrenFn, ModifierList, Node, OptProp, OptTextProp, Prop, Show, Text,
    TextProp, View,
};

pub use self::context_menu::ContextMenu;
pub use self::dialog::{Dialog, Modal};
pub use self::helpers::{
    anchored_position_data, apply_anchored_viewport_bounds, register_trap_cleanup,
    resolve_anchored_position, TrapCleanupState,
};
pub use self::hover_card::{HoverCard, HoverCardGroup};
pub use crate::components::feedback::tooltip::TooltipGroup;
pub use nativeview_primitives::hover_intent::{HOVER_CARD_CLOSE_DELAY_MS, HOVER_CARD_OPEN_DELAY_MS};
pub use crate::components::dropdown::{DropdownMenu, MenuItem};
use crate::parts::{use_close_latch, OverlaySpec};
use crate::components::interactive::{use_instance_id, InteractionProps};
pub use crate::components::tooltip::Tooltip;
use crate::positioning::{Placement, PositionOptions, Rect, Size, Viewport};
use crate::recipes::{
    merge_slot_and_class, try_use_recipe_theme, PopoverRecipe, PopoverRecipeProps, PopoverSlots,
};
use crate::theme::{use_theme, Layer};

/// Accessible anchored popover (`aria-expanded`, `aria-controls`, `Escape` dismiss) with
/// automatic runtime anchor resolution via `Overlay::anchor_id` (CSS Anchor Positioning / JS
/// fallback on Web; `LaidOutScene::compute_resolved_overlay` across Skia and all native hosts,
/// including inline [`crate::TextSpan`] anchors). Pass `anchor_id` to anchor to an external node
/// instead of the built-in trigger; `anchor_rect` and `viewport` are optional overrides.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn Popover(
    open: Prop<bool>,
    trigger_label: TextProp,
    #[prop(optional, strip_option, into)] on_open_change: Option<Callback<bool>>,
    #[prop(default = true)] close_on_escape: Prop<bool>,
    #[prop(default = false)] keep_mounted: bool,
    #[prop(default)] anchor_id: OptTextProp,
    #[prop(default)] placement: OptProp<Placement>,
    #[prop(default)] anchor_rect: OptProp<Rect>,
    #[prop(default)] overlay_size: OptProp<Size>,
    #[prop(default)] viewport: OptProp<Viewport>,
    #[prop(default)] position_options: OptProp<PositionOptions>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] slots: PopoverSlots,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: ChildrenFn,
) -> impl View {
    let open_copy = open.into_copy();
    let close_esc_copy = close_on_escape.into_copy();
    let anchor_id_copy = anchor_id.into_copy();
    let placement_copy = placement.into_copy();
    let anchor_rect = anchor_rect.into_copy();
    let overlay_size = overlay_size.into_copy();
    let viewport = viewport.into_copy();
    let position_options = position_options.into_copy();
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

    let latch = use_close_latch(open_copy);
    let tid_init = untrack(|| test_id.get()).map(Cow::into_owned);
    let base_id = use_instance_id("nv-popover", tid_init.as_deref());
    let trigger_id = format!("{base_id}-trigger");
    let content_id = format!("{base_id}-content");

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
        Prop::Derived(Box::new(move || keep_mounted || open_copy.get())),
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
                let computed = resolve_anchored_position(
                    anchor_rect.get(),
                    overlay_size.get(),
                    viewport.get(),
                    Some(opts.clone()),
                    Size::new(240.0 * est_scale, 140.0 * est_scale),
                );
                (opts, computed)
            };

            let popover_mod = crate::parts::html_popover_mod(move || {
                let is_open = open_copy.get();
                let (opts, computed) = compute_pos();
                let data = anchored_position_data(opts.placement, computed);
                let effective_anchor = anchor_id_copy
                    .get()
                    .filter(|s| !s.is_empty())
                    .map(Cow::into_owned)
                    .unwrap_or_else(|| tid_inner.clone());
                (
                    is_open,
                    OverlaySpec::anchored(
                        OverlayLayer::Popover,
                        effective_anchor,
                        is_open,
                        opts,
                    )
                    .with_close_on_escape(close_esc_copy.get()),
                    data,
                )
            });

            let sc = slot_content.clone();
            Node::new()
                .debug_id(cid_inner.clone())
                .test_id(cid_inner)
                .data_slot("popover-content")
                .with(popover_mod)
                .aria(AriaProps::new().role(AriaRole::Dialog))
                .with(InteractionProps::new().focusable(true).tab_index(-1i16))
                .class(move || resolve_popover().content.merge(sc.clone()))
                .style(move || {
                    let (_, computed) = compute_pos();
                    apply_anchored_viewport_bounds(
                        TypedStyle::new().z_index(Layer::Popover.z()),
                        computed,
                    )
                })
                .on_custom("close", move |_| {
                    let _ = latch.close_callback(on_open_change);
                })
                .child(children.call())
        },
    );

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
                .debug_id(trigger_id.clone())
                .test_id(trigger_id)
                .data_slot("popover-trigger")
                .with(trigger_invoker)
                .aria(
                    AriaProps::new()
                        .role(AriaRole::Button)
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
                .child(
                    Text(trigger_label)
                        .data_slot("popover-trigger-label")
                        .class(move || {
                            resolve_popover()
                                .trigger_label
                                .merge(slot_trigger_label.clone())
                        }),
                ),
        )
        .child(content_view)
}
