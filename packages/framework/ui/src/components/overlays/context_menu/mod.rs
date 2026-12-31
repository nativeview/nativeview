//! Styled platform-native-first [`ContextMenu`] composing directly over
//! [`nativeview_primitives::context_menu`], `nv.context_menu` (`nativeview-context-menu`),
//! the unified rich [`MenuItem`] model (icons, separators, headings, checkboxes, radios,
//! subtitles, shortcut hints, recursive submenus), and origin-aware enter/exit motion.

use std::borrow::Cow;
use std::cell::RefCell;
use std::rc::Rc;

use nativeview_context_menu::{MenuActionAttributes, MenuItemState};
use nativeview_primitives::PresentationPolicy;
use nativeview_primitives::context_menu as cm;
use nativeview_reactive::{Callback, LocalSignal, ReadSignal, untrack};
use nativeview_style::{SlotRecipe, StyleSpec, TypedStyle};
use nativeview_view::{
    AnyView, ChildrenFn, For, ModifierList, Node, OptProp, OptTextProp, Prop, View, component,
};

#[doc(hidden)]
pub mod spec;

use self::spec::StableActionIds;
use crate::components::interactive::use_instance_id;
use crate::parts::{
    MenuItem, MenuItemKind, OverlayMotionConfig, menu_item_kind_mod, render_menu_heading,
    render_menu_item_body_reactive, render_menu_separator, resolve_visit_surface,
};
use crate::positioning::{Placement, PositionOptions, Size, Viewport};
use crate::recipes::{
    ContextMenuRecipe, ContextMenuRecipeProps, ContextMenuSlots, merge_slot_and_class,
    try_use_recipe_theme,
};
use crate::theme::Layer;

fn context_menu_item_key((idx, it): &(usize, MenuItem)) -> String {
    match it.kind {
        MenuItemKind::Separator => format!("sep-{}-{idx}", it.id),
        MenuItemKind::Heading => format!("hd-{}-{idx}", it.id),
        _ if it.is_submenu() => format!("sub-{}", it.id),
        MenuItemKind::Checkbox { .. } | MenuItemKind::Radio { .. } => format!("chk-{}", it.id),
        MenuItemKind::Action => format!("act-{}", it.id),
    }
}

fn render_context_sub_items<F>(
    items: Prop<Vec<MenuItem>>,
    base_id: String,
    content_slot: StyleSpec,
    item_slot: StyleSpec,
    item_label_slot: StyleSpec,
    resolve_cm: F,
    on_select: Option<Callback<String>>,
) -> AnyView
where
    F: Fn(bool, bool, bool) -> ContextMenuSlots + Copy + 'static,
{
    let items_copy = items.into_copy();
    let has_check_col =
        move || items_copy.with(|list| list.iter().any(|it| it.is_checked().is_some()));
    AnyView::new(For::new(
        Prop::Derived(Box::new(move || {
            items_copy.with(|v| v.iter().cloned().enumerate().collect::<Vec<_>>())
        })),
        context_menu_item_key,
        move |row: ReadSignal<(usize, MenuItem)>| {
            let snapshot = row.peek().1;
            let kid_id = snapshot.id.clone();
            match snapshot.kind {
                MenuItemKind::Separator => {
                    return AnyView::new(render_menu_separator(format!(
                        "{base_id}-sep-{}",
                        row.peek().0
                    )));
                }
                MenuItemKind::Heading => {
                    return AnyView::new(render_menu_heading(
                        format!("{base_id}-heading-{kid_id}"),
                        row,
                    ));
                }
                _ => {}
            }
            let kid_tid = format!("{base_id}-item-{kid_id}");
            let si = item_slot.clone();
            let sil = item_label_slot.clone();
            let item_cls = Prop::Derived(Box::new(move || {
                let (dis, dest) = row.with(|(_, it)| (!it.is_interactive(), it.destructive));
                resolve_cm(false, dest, dis).item.merge(si.clone())
            }));
            let label_cls = move || {
                let (dis, dest) = row.with(|(_, it)| (!it.is_interactive(), it.destructive));
                resolve_cm(false, dest, dis).item_label.merge(sil.clone())
            };
            let body = render_menu_item_body_reactive(
                row,
                "context-menu-item-label",
                label_cls,
                has_check_col,
            );
            if snapshot.is_submenu() {
                let (sub_id, sub_tid) = (
                    format!("{base_id}-sub-{kid_id}"),
                    format!("{base_id}-sub-content-{kid_id}"),
                );
                let (sc, sc_cls, si_sub, sil_sub, b_sub) = (
                    content_slot.clone(),
                    content_slot.clone(),
                    item_slot.clone(),
                    item_label_slot.clone(),
                    base_id.clone(),
                );
                return AnyView::new(
                    cm::Sub::builder()
                        .id(sub_id)
                        .children(AnyView::new((
                            cm::SubTrigger::builder()
                                .id(kid_tid.clone())
                                .test_id(kid_tid)
                                .disabled(Prop::Derived(Box::new(move || {
                                    row.with(|(_, it)| it.disabled)
                                })))
                                .class(item_cls)
                                .children(AnyView::new(body))
                                .build(),
                            cm::SubContent::builder()
                                .test_id(sub_tid)
                                .class(Prop::Derived(Box::new(move || {
                                    resolve_cm(false, false, false)
                                        .content
                                        .merge(sc_cls.clone())
                                })))
                                .nv_style(TypedStyle::new().z_index(Layer::Popover.z()))
                                .children(ChildrenFn::new(move || {
                                    render_context_sub_items(
                                        Prop::Derived(Box::new(move || {
                                            row.with(|(_, it)| it.children.clone())
                                        })),
                                        b_sub.clone(),
                                        sc.clone(),
                                        si_sub.clone(),
                                        sil_sub.clone(),
                                        resolve_cm,
                                        on_select,
                                    )
                                }))
                                .build(),
                        )))
                        .build(),
                );
            }
            let attrs = Prop::Derived(Box::new(move || {
                row.with(|(_, it)| {
                    let mut a = MenuActionAttributes::NONE;
                    if it.disabled {
                        a |= MenuActionAttributes::DISABLED;
                    }
                    if it.destructive {
                        a |= MenuActionAttributes::DESTRUCTIVE;
                    }
                    if it.keeps_menu_open {
                        a |= MenuActionAttributes::KEEPS_MENU_PRESENTED;
                    }
                    a
                })
            }));
            let kind_mods = menu_item_kind_mod(move || row.with(|(_, it)| it.kind));
            if snapshot.is_checked().is_some() {
                let state = Prop::Derived(Box::new(move || {
                    if row.with(|(_, it)| it.is_checked().unwrap_or(false)) {
                        MenuItemState::On
                    } else {
                        MenuItemState::Off
                    }
                }));
                let mut b = cm::CheckboxItem::builder()
                    .id(kid_tid.clone())
                    .test_id(kid_tid)
                    .state(state)
                    .attributes(attrs)
                    .class(item_cls)
                    .with(kind_mods)
                    .children(AnyView::new(body));
                if let Some(cb) = on_select {
                    b = b.on_select(move |()| {
                        let _ = cb.try_call(kid_id.clone());
                    });
                }
                AnyView::new(b.build())
            } else {
                let mut b = cm::Item::builder()
                    .id(kid_tid.clone())
                    .test_id(kid_tid)
                    .attributes(attrs)
                    .class(item_cls)
                    .with(kind_mods)
                    .children(AnyView::new(body));
                if let Some(cb) = on_select {
                    b = b.on_select(move |()| {
                        let _ = cb.try_call(kid_id.clone());
                    });
                }
                AnyView::new(b.build())
            }
        },
    ))
}

/// Accessible styled context-menu trigger wrapper backed by [`nativeview_primitives::context_menu`],
/// `nv.context_menu`, unified rich [`MenuItem`] entries, and origin-aware enter/exit motion.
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
    #[prop(default)] motion_config: OptProp<OverlayMotionConfig>,
    #[prop(default)] visit_surface: OptTextProp,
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
    let resolved_visit = resolve_visit_surface(
        untrack(|| visit_surface.get()),
        tid_init.clone().map(Cow::Owned),
    );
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
        .motion_config(motion_config)
        .visit_surface(resolved_visit.unwrap_or(Cow::Borrowed("")))
        .class(Prop::Derived(Box::new(move || {
            resolve_cm(false, false, false)
                .content
                .merge(sc_for_content.clone())
        })))
        .nv_style(OptProp::Static(Some(
            TypedStyle::new().z_index(Layer::Popover.z()),
        )))
        .children(ChildrenFn::new(move || {
            let b_id = base_for_items.clone();
            let sc_parent = sc_for_subs.clone();
            let si = slot_item.clone();
            let sil = slot_item_label.clone();
            let has_check_col =
                move || items_copy.with(|list| list.iter().any(|it| it.is_checked().is_some()));
            AnyView::new(For::new(
                Prop::Derived(Box::new(move || {
                    items_copy.with(|v| v.iter().cloned().enumerate().collect::<Vec<_>>())
                })),
                context_menu_item_key,
                move |row: ReadSignal<(usize, MenuItem)>| {
                    let snapshot = row.peek().1;
                    let item_id = snapshot.id.clone();
                    match snapshot.kind {
                        MenuItemKind::Separator => {
                            return AnyView::new(render_menu_separator(format!(
                                "{b_id}-sep-{}",
                                row.peek().0
                            )));
                        }
                        MenuItemKind::Heading => {
                            return AnyView::new(render_menu_heading(
                                format!("{b_id}-heading-{item_id}"),
                                row,
                            ));
                        }
                        _ => {}
                    }
                    let item_test_id = format!("{b_id}-item-{item_id}");
                    let attrs_prop = Prop::Derived(Box::new(move || {
                        row.with(|(_, it)| {
                            let mut attrs = MenuActionAttributes::NONE;
                            if it.disabled {
                                attrs |= MenuActionAttributes::DISABLED;
                            }
                            if it.destructive {
                                attrs |= MenuActionAttributes::DESTRUCTIVE;
                            }
                            if it.keeps_menu_open {
                                attrs |= MenuActionAttributes::KEEPS_MENU_PRESENTED;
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

                    let label_class = move || {
                        let (is_dis, is_dest) = row.with(|(_, it)| (it.disabled, it.destructive));
                        let is_active =
                            !is_dis && cm::use_context_menu_item_active(&active_id_label);
                        resolve_cm(is_active, is_dest, is_dis)
                            .item_label
                            .merge(sil_row.clone())
                    };
                    let body = render_menu_item_body_reactive(
                        row,
                        "context-menu-item-label",
                        label_class,
                        has_check_col,
                    );

                    if snapshot.is_submenu() {
                        let sub_id = format!("{b_id}-sub-{item_id}");
                        let sub_tid = format!("{b_id}-sub-content-{item_id}");
                        let si_sub = si_row.clone();
                        let sc_sub_cls = sc_sub.clone();
                        let b_sub = b_id.clone();
                        return AnyView::new(
                            cm::Sub::builder()
                                .id(sub_id)
                                .children(AnyView::new((
                                    cm::SubTrigger::builder()
                                        .id(item_test_id.clone())
                                        .test_id(item_test_id)
                                        .disabled(Prop::Derived(Box::new(move || {
                                            row.with(|(_, it)| it.disabled)
                                        })))
                                        .class(Prop::Derived(Box::new(move || {
                                            let (is_dis, is_dest) =
                                                row.with(|(_, it)| (it.disabled, it.destructive));
                                            let is_active = !is_dis
                                                && cm::use_context_menu_item_active(
                                                    &active_id_item,
                                                );
                                            resolve_cm(is_active, is_dest, is_dis)
                                                .item
                                                .merge(si_row.clone())
                                        })))
                                        .children(AnyView::new(body))
                                        .build(),
                                    cm::SubContent::builder()
                                        .test_id(sub_tid)
                                        .class(Prop::Derived(Box::new(move || {
                                            resolve_cm(false, false, false)
                                                .content
                                                .merge(sc_sub_cls.clone())
                                        })))
                                        .nv_style(TypedStyle::new().z_index(Layer::Popover.z()))
                                        .children(ChildrenFn::new(move || {
                                            render_context_sub_items(
                                                Prop::Derived(Box::new(move || {
                                                    row.with(|(_, it)| it.children.clone())
                                                })),
                                                b_sub.clone(),
                                                sc_sub.clone(),
                                                si_sub.clone(),
                                                sil_sub.clone(),
                                                resolve_cm,
                                                on_select,
                                            )
                                        }))
                                        .build(),
                                )))
                                .build(),
                        );
                    }

                    let kind_mods = menu_item_kind_mod(move || row.with(|(_, it)| it.kind));
                    let item_cls = Prop::Derived(Box::new(move || {
                        let (is_dis, is_dest) = row.with(|(_, it)| (it.disabled, it.destructive));
                        let is_active =
                            !is_dis && cm::use_context_menu_item_active(&active_id_item);
                        resolve_cm(is_active, is_dest, is_dis)
                            .item
                            .merge(si_row.clone())
                    }));
                    if snapshot.is_checked().is_some() {
                        let state_prop = Prop::Derived(Box::new(move || {
                            if row.with(|(_, it)| it.is_checked().unwrap_or(false)) {
                                MenuItemState::On
                            } else {
                                MenuItemState::Off
                            }
                        }));
                        let mut cb_builder = cm::CheckboxItem::builder()
                            .id(item_test_id.clone())
                            .test_id(item_test_id)
                            .state(state_prop)
                            .attributes(attrs_prop)
                            .class(item_cls)
                            .with(kind_mods)
                            .children(AnyView::new(body));
                        if let Some(cb) = on_select {
                            cb_builder = cb_builder.on_select(move |()| {
                                let _ = cb.try_call(sel_id.clone());
                            });
                        }
                        return AnyView::new(cb_builder.build());
                    }

                    let mut item_builder = cm::Item::builder()
                        .id(item_test_id.clone())
                        .test_id(item_test_id)
                        .attributes(attrs_prop)
                        .class(item_cls)
                        .with(kind_mods)
                        .children(AnyView::new(body));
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
mod tests;
