//! Styled platform-native-first [`ContextMenu`] composing directly over
//! [`nativeview_primitives::context_menu`] and `nv.context_menu` (`nativeview-context-menu`).
//!
//! Presentation mode is driven by [`PresentationPolicy`] (or an enclosing
//! [`nativeview_primitives::PresentationPolicyProvider`]):
//! - `Native` / `NativePopup`: binds `nv.context_menu` (`ContextMenuSpec` + `ContextMenuEvent`)
//!   directly onto the trigger node with stable non-recycled action IDs so reordering or filtering
//!   `items` while open never dispatches the wrong `on_select` item.
//! - `Custom`: renders a styled `OverlayLayer::Menu` (`popover="auto"` on Web) anchored at the
//!   pointer `(x, y)` coordinates with roving keyboard focus, in-place reactive item attributes,
//!   disabled skipping, destructive styling, and canonical close-request dismissal.

use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use nativeview_context_menu::{
    ContextMenuItem, ContextMenuSpec, MenuAction, MenuActionAttributes, MenuSubmenu,
    MenuSubmenuOptions,
};
use nativeview_primitives::context_menu as cm;
use nativeview_primitives::PresentationPolicy;
use nativeview_reactive::{untrack, Callback, LocalSignal, ReadSignal};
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

/// Stable monotonic `u32` action-ID table mapping `MenuItem::id` <-> native `u32` action IDs.
///
/// IDs are never recycled to a different `MenuItem::id`, so reordering or filtering `items` while
/// a native OS menu is open can never dispatch an action to the wrong item.
#[derive(Default)]
struct StableActionIds {
    next_id: u32,
    str_to_num: HashMap<String, u32>,
    num_to_entry: HashMap<u32, (String, bool)>,
}

impl StableActionIds {
    fn sync_and_build_spec(&mut self, list: &[MenuItem]) -> ContextMenuSpec {
        ContextMenuSpec::new(self.build_items(list))
    }

    fn build_items(&mut self, list: &[MenuItem]) -> Vec<ContextMenuItem> {
        let mut out = Vec::with_capacity(list.len());
        for it in list {
            let num = match self.str_to_num.get(&it.id).copied() {
                Some(existing) => existing,
                None => {
                    self.next_id = self.next_id.wrapping_add(1).max(1);
                    let fresh = self.next_id;
                    self.str_to_num.insert(it.id.clone(), fresh);
                    fresh
                }
            };
            if it.is_submenu() {
                let kids = self.build_items(&it.children);
                let mut sub = MenuSubmenu::new(num, it.label.clone(), kids);
                if it.destructive {
                    sub.options = MenuSubmenuOptions::DESTRUCTIVE;
                }
                out.push(ContextMenuItem::Submenu(sub));
            } else {
                self.num_to_entry.insert(num, (it.id.clone(), it.disabled));
                let mut action = MenuAction::new(num, it.label.clone());
                if it.disabled {
                    action = action.disabled();
                }
                if it.destructive {
                    action = action.destructive();
                }
                out.push(ContextMenuItem::Action(action));
            }
        }
        out
    }

    fn resolve_enabled(&self, native_item_id: u32) -> Option<String> {
        self.num_to_entry
            .get(&native_item_id)
            .filter(|(_, disabled)| !*disabled)
            .map(|(id, _)| id.clone())
    }
}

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
            ..ContextMenuRecipeProps::default()
        };
        match recipe_theme {
            Some(sig) => sig.with(|rt| rt.resolve_context_menu(&props)),
            None => ContextMenuRecipe.resolve_slots(&props),
        }
    };

    let tid_init = untrack(|| test_id.get()).map(Cow::into_owned);
    let base_id = use_instance_id("nv-context-menu", tid_init.as_deref());
    let trigger_id = format!("{base_id}-trigger");
    let menu_id = format!("{base_id}-menu");

    let action_ids = Rc::new(RefCell::new(StableActionIds::default()));
    let action_ids_spec = Rc::clone(&action_ids);
    let spec_prop = OptProp::Derived(Box::new(move || {
        Some(items_copy.with(|list| action_ids_spec.borrow_mut().sync_and_build_spec(list)))
    }));

    let action_ids_cb = Rc::clone(&action_ids);
    let on_action = Callback::new(move |native_item_id: u32| {
        let selected = action_ids_cb.borrow().resolve_enabled(native_item_id);
        if let Some(id) = selected
            && let Some(cb) = on_select
        {
            let _ = cb.try_call(id);
        }
    });

    // Guard against opening an empty popup in Custom mode while forwarding all other transitions.
    let open_sig = LocalSignal::new(false);
    let handle_open_change = Callback::new(move |next: bool| {
        if next && untrack(|| items_copy.with(Vec::is_empty)) {
            return;
        }
        let _ = open_sig.try_set(next);
        if let Some(cb) = on_open_change {
            let _ = cb.try_call(next);
        }
    });

    let pos_opts = OptProp::Derived(Box::new(move || {
        position_options
            .get()
            .or_else(|| Some(PositionOptions::new(Placement::BottomStart).with_offset(0.0)))
    }));

    let base_for_items = base_id.clone();
    let sc_for_content = slot_content.clone();
    let sc_for_subs = slot_content;
    let trigger_view = cm::Trigger::builder()
        .id(trigger_id.clone())
        .test_id(trigger_id)
        .disabled(Prop::Derived(Box::new(move || disabled_copy.get())))
        .class(Prop::Derived(Box::new(move || {
            resolve_cm(false, false, disabled_copy.get())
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
                .merge(sc_for_content.clone())
        })))
        .nv_style(TypedStyle::new().z_index(Layer::Popover.z()))
        .children(ChildrenFn::new(move || {
            let b_id = base_for_items.clone();
            let sc_parent = sc_for_subs.clone();
            let si = slot_item.clone();
            let sil = slot_item_label.clone();
            AnyView::new(For::new(
                Prop::Derived(Box::new(move || items_copy.get())),
                |it: &MenuItem| it.id.clone(),
                move |row: ReadSignal<MenuItem>| {
                    let item_id = row.peek().id;
                    let item_test_id = format!("{b_id}-item-{item_id}");
                    let attrs_prop = Prop::Derived(Box::new(move || {
                        row.with(|it| {
                            let mut attrs = MenuActionAttributes::NONE;
                            if it.disabled {
                                attrs |= MenuActionAttributes::DISABLED;
                            }
                            if it.destructive {
                                attrs |= MenuActionAttributes::DESTRUCTIVE;
                            }
                            attrs
                        })
                    }));

                    let active_id_item = item_test_id.clone();
                    let active_id_label = item_test_id.clone();
                    let si_row = si.clone();
                    let sil_row = sil.clone();
                    let sil_sub = sil_row.clone();
                    let sel_id = item_id.clone();
                    let sc_sub = sc_parent.clone();

                    let label_view = Text(move || row.with(|it| it.label.clone()))
                        .data_slot("context-menu-item-label")
                        .class(move || {
                            let (is_dis, is_dest) = row.with(|it| (it.disabled, it.destructive));
                            let is_active =
                                !is_dis && cm::use_context_menu_item_active(&active_id_label);
                            resolve_cm(is_active, is_dest, is_dis)
                                .item_label
                                .merge(sil_row.clone())
                        });

                    if row.peek().is_submenu() {
                        let sub_kids = row.peek().children;
                        let sub_id = format!("{b_id}-sub-{item_id}");
                        let sub_tid = format!("{b_id}-sub-content-{item_id}");
                        let si_sub = si_row.clone();
                        let b_sub = b_id.clone();
                        let trig_body = Node::new()
                            .style(
                                TypedStyle::new()
                                    .flex_row()
                                    .justify_content(
                                        nativeview_tables::tables::JustifyContent::SpaceBetween
                                            .into(),
                                    )
                                    .align_items(
                                        nativeview_tables::tables::AlignItems::Center.into(),
                                    )
                                    .width(nativeview_abi::Dimension::Percent(100.0)),
                            )
                            .child(label_view)
                            .child(Text("\u{25B8}"));
                        return AnyView::new(
                            cm::Sub::builder()
                                .id(sub_id)
                                .children(AnyView::new((
                                    cm::SubTrigger::builder()
                                        .id(item_test_id.clone())
                                        .test_id(item_test_id)
                                        .disabled(Prop::Derived(Box::new(move || {
                                            row.with(|it| it.disabled)
                                        })))
                                        .class(Prop::Derived(Box::new(move || {
                                            let (is_dis, is_dest) =
                                                row.with(|it| (it.disabled, it.destructive));
                                            let is_active = !is_dis
                                                && cm::use_context_menu_item_active(
                                                    &active_id_item,
                                                );
                                            resolve_cm(is_active, is_dest, is_dis)
                                                .item
                                                .merge(si_row.clone())
                                        })))
                                        .children(AnyView::new(trig_body))
                                        .build(),
                                    cm::SubContent::builder()
                                        .test_id(sub_tid)
                                        .class(Prop::Derived(Box::new(move || {
                                            resolve_cm(false, false, false)
                                                .content
                                                .merge(sc_sub.clone())
                                        })))
                                        .nv_style(TypedStyle::new().z_index(Layer::Popover.z()))
                                        .children(ChildrenFn::new(move || {
                                            let mut out: Vec<AnyView> =
                                                Vec::with_capacity(sub_kids.len());
                                            for kid in &sub_kids {
                                                let kid_id = kid.id.clone();
                                                let kid_tid = format!("{b_sub}-item-{kid_id}");
                                                let mut attrs = MenuActionAttributes::NONE;
                                                if kid.disabled {
                                                    attrs |= MenuActionAttributes::DISABLED;
                                                }
                                                if kid.destructive {
                                                    attrs |= MenuActionAttributes::DESTRUCTIVE;
                                                }
                                                let slots_k = resolve_cm(
                                                    false,
                                                    kid.destructive,
                                                    kid.disabled,
                                                );
                                                let lbl = Text(kid.label.clone())
                                                    .data_slot("context-menu-item-label")
                                                    .class(
                                                        slots_k.item_label.merge(sil_sub.clone()),
                                                    );
                                                let mut b = cm::Item::builder()
                                                    .id(kid_tid.clone())
                                                    .test_id(kid_tid)
                                                    .attributes(attrs)
                                                    .class(slots_k.item.merge(si_sub.clone()))
                                                    .children(AnyView::new(lbl));
                                                if let Some(cb) = on_select {
                                                    b = b.on_select(move |()| {
                                                        let _ = cb.try_call(kid_id.clone());
                                                    });
                                                }
                                                out.push(AnyView::new(b.build()));
                                            }
                                            AnyView::new(out)
                                        }))
                                        .build(),
                                )))
                                .build(),
                        );
                    }

                    let mut item_builder = cm::Item::builder()
                        .id(item_test_id.clone())
                        .test_id(item_test_id)
                        .attributes(attrs_prop)
                        .class(Prop::Derived(Box::new(move || {
                            let (is_dis, is_dest) = row.with(|it| (it.disabled, it.destructive));
                            let is_active =
                                !is_dis && cm::use_context_menu_item_active(&active_id_item);
                            resolve_cm(is_active, is_dest, is_dis)
                                .item
                                .merge(si_row.clone())
                        })))
                        .children(AnyView::new(label_view));
                    if let Some(cb) = on_select {
                        item_builder = item_builder.on_select(move |()| {
                            let _ = cb.try_call(sel_id.clone());
                        });
                    }
                    AnyView::new(item_builder.build())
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
                resolve_cm(false, false, disabled_copy.get()).root,
                slot_root.clone(),
                class_copy.get(),
            )
        })
        .style(move || TypedStyle::new().merge_opt(nv_style.get().as_ref()))
        .child(trigger_view)
        .child(content_view);

    cm::Root::builder()
        .id(base_id)
        .open(open_sig)
        .disabled(Prop::Derived(Box::new(move || disabled_copy.get())))
        .presentation(presentation)
        .spec(spec_prop)
        .on_action(on_action)
        .on_open_change(handle_open_change)
        .children(AnyView::new(outer))
        .build()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stable_action_ids_survive_reordering_and_filtering() {
        let mut ids = StableActionIds::default();
        let initial = vec![
            MenuItem::new("copy", "Copy"),
            MenuItem::new("paste", "Paste").disabled(true),
            MenuItem::new("delete", "Delete").destructive(true),
        ];
        let spec1 = ids.sync_and_build_spec(&initial);
        assert_eq!(spec1.items.len(), 3);
        assert_eq!(ids.resolve_enabled(1).as_deref(), Some("copy"));
        assert_eq!(ids.resolve_enabled(2), None);
        assert_eq!(ids.resolve_enabled(3).as_deref(), Some("delete"));

        // Reorder and drop "copy" while open: "delete" keeps ID 3 and ID 1 is never recycled.
        let reordered = vec![
            MenuItem::new("delete", "Delete").destructive(true),
            MenuItem::new("share", "Share"),
        ];
        let spec2 = ids.sync_and_build_spec(&reordered);
        assert_eq!(spec2.items.len(), 2);
        match &spec2.items[0] {
            ContextMenuItem::Action(a) => {
                assert_eq!(a.id, 3, "delete must retain its stable native ID");
            }
            other => panic!("expected action, got {other:?}"),
        }
        match &spec2.items[1] {
            ContextMenuItem::Action(a) => {
                assert_eq!(a.id, 4, "new item must get a fresh non-recycled ID");
            }
            other => panic!("expected action, got {other:?}"),
        }
        assert_eq!(ids.resolve_enabled(3).as_deref(), Some("delete"));
        assert_eq!(ids.resolve_enabled(4).as_deref(), Some("share"));

        // Nested submenu children map recursively to ContextMenuItem::Submenu.
        let nested = vec![MenuItem::new("export", "Export").children(vec![
            MenuItem::new("export_png", "PNG"),
            MenuItem::new("export_pdf", "PDF"),
        ])];
        let spec3 = ids.sync_and_build_spec(&nested);
        match &spec3.items[0] {
            ContextMenuItem::Submenu(sub) => {
                assert_eq!(sub.title, "Export");
                assert_eq!(sub.items.len(), 2);
            }
            other => panic!("expected submenu, got {other:?}"),
        }
    }
}
