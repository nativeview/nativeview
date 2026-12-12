//! Styled platform-native-first [`ContextMenu`] composing directly over
//! [`nativeview_primitives::context_menu`] and `nv.context_menu` (`nativeview-context-menu`).
//!
//! Presentation mode is driven by [`PresentationPolicy`] (or an enclosing
//! [`nativeview_primitives::PresentationPolicyProvider`]):
//! - `Native` / `NativePopup`: binds `nv.context_menu` (`ContextMenuSpec` + `ContextMenuEvent`)
//!   directly onto the trigger node so the host OS menu (AppKit `NSMenu`, iOS
//!   `UIContextMenuInteraction`, GTK4 `GMenu`, Qt6 `QMenu`, Win32 `HMENU`, Web/Skia/Compose/
//!   Flutter leaves) presents natively and reports actions & lifecycle directly.
//! - `Custom`: renders a styled `OverlayLayer::Menu` anchored at the pointer `(x, y)` coordinates
//!   with roving keyboard focus, disabled skipping, destructive styling, and `Escape`/light-dismiss.

use std::borrow::Cow;

use nativeview_context_menu::{ContextMenuItem, ContextMenuSpec, MenuAction, MenuActionAttributes};
use nativeview_primitives::context_menu as cm;
use nativeview_primitives::PresentationPolicy;
use nativeview_reactive::{untrack, Callback, ReadSignal};
use nativeview_style::{SlotRecipe, StyleSpec, TypedStyle};
use nativeview_view::{
    component, AnyView, ChildrenFn, For, ModifierList, Node, OptProp, OptTextProp, Prop, Text, View,
};

use crate::components::interactive::use_instance_id;
use crate::components::overlays::dropdown::MenuItem;
use crate::positioning::{Placement, PositionOptions, Size, Viewport};
use crate::recipes::{
    merge_slot_and_class, try_use_recipe_theme, ContextMenuRecipe, ContextMenuRecipeProps,
    ContextMenuSlots,
};
use crate::theme::Layer;

/// Accessible styled context-menu trigger wrapper backed by [`nativeview_primitives::context_menu`]
/// and `nv.context_menu`.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn ContextMenu(
    items: Prop<Vec<MenuItem>>,
    #[prop(optional, strip_option, into)] on_select: Option<Callback<String>>,
    #[prop(optional, strip_option, into)] on_open_change: Option<Callback<bool>>,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(default)] presentation: OptProp<PresentationPolicy>,
    #[prop(default)] overlay_size: OptProp<Size>,
    #[prop(default)] viewport: OptProp<Viewport>,
    #[prop(default)] position_options: OptProp<PositionOptions>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] slots: ContextMenuSlots,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let items_copy = items.into_copy();
    let disabled_copy = disabled.into_copy();
    let overlay_size = overlay_size.into_copy();
    let viewport = viewport.into_copy();
    let position_options = position_options.into_copy();
    let class_copy = class.into_copy();
    let nv_style = nv_style.into_copy();
    let recipe_theme = try_use_recipe_theme();
    let ContextMenuSlots {
        root: slot_root,
        trigger: slot_trigger,
        content: slot_content,
        item: slot_item,
        item_label: slot_item_label,
    } = slots;

    let resolve_cm = move |active: bool, destructive: bool, disabled: bool| {
        let props = ContextMenuRecipeProps {
            active,
            destructive,
            disabled,
        };
        match recipe_theme {
            Some(sig) => sig.with(|rt| (rt.context_menu)(&props)),
            None => ContextMenuRecipe.resolve_slots(&props),
        }
    };

    let tid_init = untrack(|| test_id.get()).map(Cow::into_owned);
    let base_id = use_instance_id("nv-context-menu", tid_init.as_deref());
    let trigger_id = format!("{base_id}-trigger");
    let menu_id = format!("{base_id}-menu");

    let spec_prop = OptProp::Derived(Box::new(move || {
        Some(items_copy.with(|list| {
            let entries = list
                .iter()
                .enumerate()
                .map(|(idx, it)| {
                    let mut action = MenuAction::new((idx + 1) as u32, it.label.clone());
                    if it.disabled {
                        action = action.disabled();
                    }
                    if it.destructive {
                        action = action.destructive();
                    }
                    ContextMenuItem::Action(action)
                })
                .collect();
            ContextMenuSpec::new(entries)
        }))
    }));

    let on_action = Callback::new(move |native_item_id: u32| {
        let Some(idx) = native_item_id.checked_sub(1).map(|i| i as usize) else {
            return;
        };
        let selected = untrack(|| {
            items_copy.with(|list| {
                list.get(idx)
                    .filter(|it| !it.disabled)
                    .map(|it| it.id.clone())
            })
        });
        if let Some(id) = selected
            && let Some(cb) = on_select
        {
            let _ = cb.try_call(id);
        }
    });

    let pos_opts = OptProp::Derived(Box::new(move || {
        position_options
            .get()
            .or_else(|| Some(PositionOptions::new(Placement::BottomStart).with_offset(0.0)))
    }));

    let base_for_items = base_id.clone();
    let trigger_view = cm::Trigger::builder()
        .id(trigger_id.clone())
        .test_id(trigger_id)
        .disabled(Prop::Derived(Box::new(move || disabled_copy.get())))
        .class(Prop::Derived(Box::new(move || {
            resolve_cm(false, false, false)
                .trigger
                .merge(slot_trigger.clone())
        })))
        .children(children)
        .build();

    let content_view = cm::Content::builder()
        .id(menu_id.clone())
        .test_id(menu_id)
        .overlay_size(OptProp::Derived(Box::new(move || overlay_size.get())))
        .viewport(OptProp::Derived(Box::new(move || viewport.get())))
        .position_options(pos_opts)
        .class(Prop::Derived(Box::new(move || {
            resolve_cm(false, false, false)
                .content
                .merge(slot_content.clone())
        })))
        .nv_style(TypedStyle::new().z_index(Layer::Popover.z()))
        .children(ChildrenFn::new(move || {
            let b_id = base_for_items.clone();
            let si = slot_item.clone();
            let sil = slot_item_label.clone();
            AnyView::new(For::new(
                Prop::Derived(Box::new(move || items_copy.get())),
                |it: &MenuItem| (it.id.clone(), it.disabled, it.destructive),
                move |row: ReadSignal<MenuItem>| {
                    let snap = row.peek();
                    let item_id = snap.id;
                    let item_test_id = format!("{b_id}-item-{item_id}");
                    let mut attrs = MenuActionAttributes::NONE;
                    if snap.disabled {
                        attrs |= MenuActionAttributes::DISABLED;
                    }
                    if snap.destructive {
                        attrs |= MenuActionAttributes::DESTRUCTIVE;
                    }
                    let is_disabled = snap.disabled;
                    let is_destructive = snap.destructive;

                    let active_id_item = item_test_id.clone();
                    let active_id_label = item_test_id.clone();
                    let si_row = si.clone();
                    let sil_row = sil.clone();
                    let sel_id = item_id.clone();

                    let label_view = Text(move || row.with(|it| it.label.clone()))
                        .data_slot("context-menu-item-label")
                        .class(move || {
                            let is_active =
                                !is_disabled && cm::use_context_menu_item_active(&active_id_label);
                            resolve_cm(is_active, is_destructive, is_disabled)
                                .item_label
                                .merge(sil_row.clone())
                        });

                    let mut item_builder = cm::Item::builder()
                        .id(item_test_id.clone())
                        .test_id(item_test_id)
                        .attributes(attrs)
                        .class(Prop::Derived(Box::new(move || {
                            let is_active =
                                !is_disabled && cm::use_context_menu_item_active(&active_id_item);
                            resolve_cm(is_active, is_destructive, is_disabled)
                                .item
                                .merge(si_row.clone())
                        })))
                        .children(AnyView::new(label_view));
                    if let Some(cb) = on_select {
                        item_builder = item_builder.on_select(move |()| {
                            let _ = cb.try_call(sel_id.clone());
                        });
                    }
                    item_builder.build()
                },
            ))
        }))
        .build();

    let outer = Node::new()
        .test_id(base_id.clone())
        .data_slot("context-menu")
        .with(with)
        .class(move || {
            merge_slot_and_class(
                resolve_cm(false, false, false).root,
                slot_root.clone(),
                class_copy.get(),
            )
        })
        .style(move || TypedStyle::new().merge_opt(nv_style.get().as_ref()))
        .child(trigger_view)
        .child(content_view);

    let mut root_builder = cm::Root::builder()
        .id(base_id)
        .disabled(Prop::Derived(Box::new(move || disabled_copy.get())))
        .presentation(presentation)
        .spec(spec_prop)
        .on_action(on_action)
        .children(AnyView::new(outer));
    if let Some(cb) = on_open_change {
        root_builder = root_builder.on_open_change(cb);
    }
    root_builder.build()
}
