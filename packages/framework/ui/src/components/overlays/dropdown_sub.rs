//! Reactive recursive cascading submenu renderer for [`super::dropdown::DropdownMenu`], composing
//! over [`nativeview_primitives::menu`] (`Sub`, `SubTrigger`, `SubContent`, `Item`) and our shared
//! reactive [`crate::parts::render_menu_item_body_reactive`] so nested submenus update checkbox,
//! radio, label, icon, and shortcut changes live in-place.

use nativeview_reactive::{Callback, ReadSignal, untrack};
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::tables::Accessibility;
use nativeview_view::{AnyView, ChildrenFn, For, ModifierList, Prop, table_effect};

use crate::parts::{
    CloseLatch, MenuItem, MenuItemKind, menu_item_aria_checked, menu_item_kind_mod,
    render_menu_heading, render_menu_item_body_reactive, render_menu_separator,
};
use crate::theme::Layer;

/// Renders nested cascading submenu items reactively for [`crate::DropdownMenu`].
#[allow(clippy::too_many_arguments)]
pub fn render_dropdown_sub_items<F>(
    items: Prop<Vec<MenuItem>>,
    base_id: String,
    content_slot: StyleSpec,
    item_slot: StyleSpec,
    item_label_slot: StyleSpec,
    resolve_panel_slots: F,
    latch: CloseLatch,
    on_select: Option<Callback<String>>,
    on_open_change: Option<Callback<bool>>,
) -> AnyView
where
    F: Fn(bool, bool, bool) -> (StyleSpec, StyleSpec, StyleSpec) + Copy + 'static,
{
    let items_copy = items.into_copy();
    let order_base = base_id.clone();
    nativeview_reactive::create_effect(move || {
        let ordered_ids: Vec<String> = items_copy.with(|list| {
            list.iter()
                .filter(|it| !matches!(it.kind, MenuItemKind::Separator | MenuItemKind::Heading))
                .map(|it| format!("{order_base}-item-{}", it.id))
                .collect()
        });
        nativeview_primitives::menu::sync_menu_level_order(&ordered_ids);
    });
    let has_check_col =
        move || items_copy.with(|list| list.iter().any(|it| it.is_checked().is_some()));
    AnyView::new(For::new(
        Prop::Derived(Box::new(move || {
            items_copy.with(|v| v.iter().cloned().enumerate().collect::<Vec<_>>())
        })),
        |(idx, item): &(usize, MenuItem)| match item.kind {
            MenuItemKind::Separator => format!("sep-{}-{idx}", item.id),
            MenuItemKind::Heading => format!("hd-{}-{idx}", item.id),
            _ if item.is_submenu() => format!("sub-{}", item.id),
            _ => format!("leaf-{}", item.id),
        },
        move |row: ReadSignal<(usize, MenuItem)>| {
            let snapshot = row.peek().1;
            let item_id = snapshot.id.clone();
            match snapshot.kind {
                MenuItemKind::Separator => {
                    return AnyView::new(render_menu_separator(format!(
                        "{base_id}-sep-{}",
                        row.peek().0
                    )));
                }
                MenuItemKind::Heading => {
                    return AnyView::new(render_menu_heading(
                        format!("{base_id}-heading-{item_id}"),
                        snapshot.label,
                    ));
                }
                _ => {}
            }
            let is_disabled = move || row.with(|(_, it)| !it.is_interactive());
            let is_destructive = move || row.with(|(_, it)| it.destructive);
            let si_row = item_slot.clone();
            let sil_row = item_label_slot.clone();
            let item_tid = format!("{base_id}-item-{item_id}");
            let tid_cls = item_tid.clone();
            let tid_lbl = item_tid.clone();
            let item_cls = move || {
                let dis = is_disabled();
                let is_active =
                    !dis && nativeview_primitives::menu::is_menu_level_item_active(&tid_cls);
                let (_, item_spec, _) = resolve_panel_slots(is_active, is_destructive(), dis);
                item_spec.merge(si_row.clone())
            };
            let label_cls = move || {
                let dis = is_disabled();
                let is_active =
                    !dis && nativeview_primitives::menu::is_menu_level_item_active(&tid_lbl);
                let (_, _, label_spec) = resolve_panel_slots(is_active, is_destructive(), dis);
                label_spec.merge(sil_row.clone())
            };
            let body = render_menu_item_body_reactive(
                row,
                "dropdown-menu-item-label",
                label_cls,
                has_check_col,
            );
            if snapshot.is_submenu() {
                let sub_id = format!("{base_id}-sub-{item_id}");
                let sub_content_tid = format!("{base_id}-sub-content-{item_id}");
                let sc = content_slot.clone();
                let sc_cls = sc.clone();
                let si = item_slot.clone();
                let sil = item_label_slot.clone();
                let b_sub = base_id.clone();
                return AnyView::new(
                    nativeview_primitives::menu::Sub::builder()
                        .id(sub_id)
                        .children(AnyView::new((
                            nativeview_primitives::menu::SubTrigger::builder()
                                .test_id(format!("{base_id}-item-{item_id}"))
                                .disabled(Prop::Derived(Box::new(is_disabled)))
                                .class(Prop::Derived(Box::new(item_cls)))
                                .children(AnyView::new(body))
                                .build(),
                            nativeview_primitives::menu::SubContent::builder()
                                .test_id(sub_content_tid)
                                .class(Prop::Derived(Box::new(move || {
                                    let (cs, _, _) = resolve_panel_slots(false, false, false);
                                    cs.merge(sc_cls.clone())
                                })))
                                .nv_style(TypedStyle::new().z_index(Layer::Popover.z()))
                                .children(ChildrenFn::new(move || {
                                    render_dropdown_sub_items(
                                        Prop::Derived(Box::new(move || {
                                            row.with(|(_, it)| it.children.clone())
                                        })),
                                        b_sub.clone(),
                                        sc.clone(),
                                        si.clone(),
                                        sil.clone(),
                                        resolve_panel_slots,
                                        latch,
                                        on_select,
                                        on_open_change,
                                    )
                                }))
                                .build(),
                        )))
                        .build(),
                );
            }
            let mut item_mods = ModifierList::new();
            item_mods.extend_list(menu_item_kind_mod(move || row.with(|(_, it)| it.kind)));
            item_mods.push(table_effect(
                Prop::Derived(Box::new(move || {
                    row.with(|(_, it)| menu_item_aria_checked(it.kind))
                })),
                |tx, node, checked| {
                    tx.edit::<Accessibility>(node).checked(*checked);
                },
            ));
            AnyView::new(
                nativeview_primitives::menu::Item::builder()
                    .test_id(format!("{base_id}-item-{item_id}"))
                    .disabled(Prop::Derived(Box::new(is_disabled)))
                    .close_on_select(false)
                    .class(Prop::Derived(Box::new(item_cls)))
                    .with(item_mods)
                    .on_select(move |()| {
                        let (interactive, keeps_open) = untrack(|| {
                            row.with(|(_, it)| (it.is_interactive(), it.keeps_menu_open))
                        });
                        if interactive && latch.is_open() {
                            if let Some(handler) = on_select {
                                let _ = handler.try_call(item_id.clone());
                            }
                            if !keeps_open {
                                let _ = latch.close_callback(on_open_change);
                            }
                        }
                    })
                    .children(AnyView::new(body))
                    .build(),
            )
        },
    ))
}
