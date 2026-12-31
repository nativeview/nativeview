//! Accessible [`DropdownMenu`] with `menu` / `menuitem` / `menuitemcheckbox` / `menuitemradio`
//! ARIA roles, [`RovingFocus`] vertical arrow/`Home`/`End` navigation skipping disabled items,
//! separators, and section headings, custom triggers & anchors, rich [`MenuItem`] entries,
//! origin-aware enter/exit motion, and `Escape` dismissal.

use std::borrow::Cow;
use std::rc::Rc;

use nativeview_abi::InteractionEvent;
use nativeview_reactive::{Callback, CopyProp, untrack};
use nativeview_style::{SlotRecipe, StyleSpec, TypedStyle};
use nativeview_tables::tables::{AriaHasPopup, AriaRole, AriaTriState, Interaction};
use nativeview_view::{
    AnyView, ModifierList, Node, OptProp, OptTextProp, Prop, Text, TypedEventModifier, View,
    component, use_node_rect_when, use_node_ref,
};

use crate::components::actions::{PressActivationKeys, Pressable};
use crate::components::interactive::use_instance_id;
use crate::parts::{
    MenuPanelConfig, OverlayGeometry, OverlayMotionConfig, OverlayMotionOptions, build_menu_panel,
    dispatch_menu_key, resolve_visit_surface, use_close_latch_with, use_overlay_motion_with,
};
use crate::positioning::{PositionOptions, Rect, Size, Viewport};
use crate::recipes::{
    DropdownMenuRecipe, DropdownMenuRecipeProps, DropdownMenuSlots, merge_slot_and_class,
    try_use_recipe_theme,
};

pub use crate::parts::{MenuItem, MenuItemKind};

/// Accessible dropdown menu supporting custom triggers & anchors, rich [`MenuItem`] entries
/// (icons, separators, headings, checkboxes, radios, shortcuts, submenus), keyboard roving focus,
/// origin-aware enter/exit motion, and collision-flipping positioning.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn DropdownMenu(
    open: Prop<bool>,
    #[prop(default)] trigger_label: OptTextProp,
    #[prop(optional, strip_option)] trigger: Option<AnyView>,
    items: Prop<Vec<MenuItem>>,
    #[prop(optional, strip_option, into)] on_open_change: Option<Callback<bool>>,
    #[prop(optional, strip_option, into)] on_select: Option<Callback<String>>,
    #[prop(default = false)] keep_mounted: bool,
    #[prop(default)] anchor_id: OptTextProp,
    #[prop(default)] anchor_rect: OptProp<Rect>,
    #[prop(default)] overlay_size: OptProp<Size>,
    #[prop(default)] viewport: OptProp<Viewport>,
    #[prop(default)] position_options: OptProp<PositionOptions>,
    #[prop(default)] motion_config: OptProp<OverlayMotionConfig>,
    #[prop(default)] visit_surface: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] slots: DropdownMenuSlots,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    let (open_copy, trigger_label_copy, items_copy) = (
        open.into_copy(),
        trigger_label.into_copy(),
        items.into_copy(),
    );
    let anchor_id_copy = anchor_id.into_copy();
    let (anchor_rect, overlay_size, viewport, position_options, motion_config) = (
        anchor_rect.into_copy(),
        overlay_size.into_copy(),
        viewport.into_copy(),
        position_options.into_copy(),
        motion_config.into_copy(),
    );
    let tid_init = untrack(|| test_id.get()).map(Cow::into_owned);
    let resolved_visit = resolve_visit_surface(
        untrack(|| visit_surface.get()),
        tid_init.clone().map(Cow::Owned),
    );
    let base_id = use_instance_id("nv-dropdown", tid_init.as_deref());
    let trigger_id = format!("{base_id}-trigger");
    let menu_id = format!("{base_id}-menu");

    let motion_cfg = CopyProp::from_derived(move || {
        motion_config.get().unwrap_or(OverlayMotionConfig::STANDARD)
    });
    let mut motion_opts = OverlayMotionOptions::reactive(motion_cfg)
        .size_hint(move || {
            overlay_size
                .get()
                .map(OverlayGeometry::from_positioning_size)
                .or_else(|| {
                    let count = items_copy.with(Vec::len);
                    (count > 0).then(|| OverlayGeometry::from_size(200.0, count as f32 * 36.0 + 16.0))
                })
        })
        .fallback_geometry(OverlayGeometry::from_size(200.0, 160.0));
    if let Some(surface) = resolved_visit {
        motion_opts = motion_opts.visit_surface(surface);
    }
    let motion = use_overlay_motion_with(open_copy, motion_opts);
    let trigger_ref = use_node_ref();
    let trigger_rect =
        use_node_rect_when(trigger_ref, move || open_copy.get() || motion.is_mounted());
    let (class_copy, nv_style) = (class.into_copy(), nv_style.into_copy());
    let recipe_theme = try_use_recipe_theme();
    let DropdownMenuSlots {
        root: slot_root,
        trigger: slot_trigger,
        trigger_label: slot_trigger_label,
        content: slot_content,
        item: slot_item,
        item_label: slot_item_label,
    } = slots;

    let resolve_dd = move || {
        let props = DropdownMenuRecipeProps {
            open: open_copy.get(),
            ..DropdownMenuRecipeProps::default()
        };
        match recipe_theme {
            Some(sig) => sig.with(|rt| rt.resolve_dropdown_menu(&props)),
            None => DropdownMenuRecipe.resolve_slots(&props),
        }
    };

    let menu_level = nativeview_primitives::menu::MenuLevelHandle::new();
    let menu_level_latch = menu_level.clone();
    let latch = use_close_latch_with(open_copy, move |is_open| {
        if is_open {
            let _ = menu_level_latch.focus_first();
        } else {
            menu_level_latch.close_submenus();
        }
    });

    let controlled = on_open_change.is_some();

    let menu_view = build_menu_panel(MenuPanelConfig {
        open: open_copy,
        items: items_copy,
        menu_level: menu_level.clone(),
        latch,
        motion,
        on_select,
        on_open_change,
        keep_mounted,
        opened: None,
        anchor_rect,
        trigger_rect,
        overlay_size,
        viewport,
        position_options,
        base_id: base_id.clone(),
        anchor_id: anchor_id_copy,
        trigger_id: trigger_id.clone(),
        menu_id: menu_id.clone(),
        content_slot: slot_content,
        item_slot: slot_item,
        item_label_slot: slot_item_label,
    });

    let mut trigger_key_mods = ModifierList::new();
    trigger_key_mods.push(trigger_ref);
    let level_for_trigger = menu_level;
    trigger_key_mods.push(TypedEventModifier::<Interaction> {
        event: InteractionEvent::KeyDown,
        listener: Rc::new(move |cx| {
            let ev = cx.event();
            if ev.is_composing() || ev.meta() || ev.ctrl() || ev.alt() {
                return;
            }
            if !latch.is_open() {
                if !ev.repeat()
                    && (matches!(ev.key(), "ArrowDown" | "Enter")
                        || (!ev.shift() && matches!(ev.key(), " " | "Space")))
                    && let Some(handler) = on_open_change
                {
                    cx.stop_propagation();
                    let _ = handler.try_call(true);
                }
            } else {
                dispatch_menu_key(cx, &level_for_trigger, latch);
            }
        }),
    });

    let has_custom_trigger = trigger.is_some();
    let trigger_body = match trigger {
        Some(custom) => custom,
        None => AnyView::new(
            Text(move || trigger_label_copy.get().unwrap_or(Cow::Borrowed("")))
                .data_slot("dropdown-menu-trigger-label")
                .class(move || resolve_dd().trigger_label.merge(slot_trigger_label.clone())),
        ),
    };

    let mut trigger_builder = Pressable::builder()
        .id(trigger_id.clone())
        .test_id(trigger_id)
        .data_slot("dropdown-menu-trigger")
        .aria_role(AriaRole::Button)
        .aria_has_popup(AriaHasPopup::Menu)
        .aria_expanded(OptProp::Derived(Box::new(move || {
            Some(if open_copy.get() {
                AriaTriState::True
            } else {
                AriaTriState::False
            })
        })))
        .aria_controls(menu_id.clone())
        .command(OptTextProp::Static(
            (!controlled).then_some(Cow::Borrowed("toggle-popover")),
        ))
        .commandfor(OptTextProp::Static(
            (!controlled).then(|| Cow::Owned(menu_id.clone())),
        ))
        .popovertarget(OptTextProp::Static(
            (!controlled).then_some(Cow::Owned(menu_id)),
        ))
        .popovertargetaction(OptTextProp::Static(
            (!controlled).then_some(Cow::Borrowed("toggle")),
        ))
        .activation_keys(PressActivationKeys::None)
        .class(Prop::Derived(Box::new(move || {
            resolve_dd().trigger.merge(slot_trigger.clone())
        })))
        .on_press(move |()| latch.toggle_callback(on_open_change))
        .with(trigger_key_mods)
        .children(trigger_body);

    if has_custom_trigger {
        trigger_builder =
            trigger_builder.accessibility_label(OptTextProp::Derived(Box::new(move || {
                trigger_label_copy.get()
            })));
    }

    Node::new()
        .test_id(base_id)
        .data_slot("dropdown-menu")
        .with(with)
        .class(move || merge_slot_and_class(resolve_dd().root, slot_root.clone(), class_copy.get()))
        .style(move || TypedStyle::new().merge_opt(nv_style.get().as_ref()))
        .child(trigger_builder.build())
        .child(menu_view)
}

#[cfg(test)]
mod tests;
