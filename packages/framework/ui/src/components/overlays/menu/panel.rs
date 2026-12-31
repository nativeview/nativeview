//! The panel of a menu with its items, for everything that opens one.

use std::borrow::Cow;
use std::rc::Rc;

use nativeview_abi::InteractionEvent;
use nativeview_interop::traits::{ContainerSize, use_trait};
use nativeview_reactive::{Callback, CopyProp, ReadSignal, create_effect, on_cleanup, untrack};
use nativeview_style::{SlotRecipe, StyleSpec, TypedStyle, tw};
use nativeview_tables::StylePatchExt;
use nativeview_tables::tables::{AriaRole, Interaction, OverlayLayer, OverscrollBehavior, ScrollAxes};
use nativeview_view::{
    AnyView, AriaProps, ChildrenFn, EventCx, For, ModifierList, Node, OptProp, Prop, ScrollProps, Show,
    TypedEventModifier, View, WhenModifier, use_node_rect_when, use_node_ref,
};

use super::sub::render_dropdown_sub_items;
use crate::components::actions::{PressActivationKeys, Pressable};
use crate::components::interactive::InteractionProps;
use crate::components::overlays::{
    anchored_position_data, apply_anchored_viewport_bounds, lookup_popover_anchor_rect,
    resolve_anchored_position,
};
use crate::parts::{
    CloseLatch, LayoutRect, MenuItem, MenuItemKind, OverlayGeometry, OverlayMotionHandle,
    OverlaySpec, ValidatedEvent, menu_item_aria_checked, menu_item_aria_role, menu_item_kind_mod,
    render_menu_heading, render_menu_item_body_reactive, render_menu_separator, use_is_rtl,
};
use crate::positioning::{Placement, PositionOptions, Rect, Size, Viewport};
use crate::recipes::{DropdownMenuRecipe, DropdownMenuRecipeProps, try_use_recipe_theme};
use crate::theme::{Layer, use_theme};

/// Length of the fade at an edge of the panel behind which there are more items, in logical pixels.
const PANEL_FADE_PX: f32 = 20.0;

/// Does what a key means in an open menu.
pub fn dispatch_menu_key(
    cx: &mut EventCx<'_, ValidatedEvent<'_>>,
    menu_level: &nativeview_primitives::menu::MenuLevelHandle,
    latch: CloseLatch,
) {
    let ev = cx.event();
    if ev.is_composing() || ev.meta() || ev.ctrl() || ev.alt() || !latch.is_open() {
        return;
    }
    let is_rtl = untrack(|| use_is_rtl(None));
    if menu_level.handle_key(ev.key(), ev.repeat(), ev.shift(), is_rtl) {
        // Space and the arrows would scroll the page.
        cx.prevent_default();
        cx.stop_propagation();
    }
}

/// What [`build_menu_panel`] needs to know. The menu itself and what opens it are apart.
pub struct MenuPanelConfig {
    /// Whether the menu is open.
    pub open: CopyProp<bool>,
    /// What it shows.
    pub items: CopyProp<Vec<MenuItem>>,
    /// Which item has the focus, and the keys.
    pub menu_level: nativeview_primitives::menu::MenuLevelHandle,
    /// Closes it once, however many events ask for it.
    pub latch: CloseLatch,
    /// How it comes and goes.
    pub motion: OverlayMotionHandle,
    /// Called with the id of the item that was picked.
    pub on_select: Option<Callback<String>>,
    /// Called when it wants to open or close.
    pub on_open_change: Option<Callback<bool>>,
    /// Whether it stays in the tree while it is closed.
    pub keep_mounted: bool,
    /// Counts how often it was opened, for a menu without a trigger that has the focus: nobody else would hand it the
    /// keys. It takes the focus and begins with its first item each time, also if it is open and goes somewhere else.
    pub opened: Option<CopyProp<u32>>,
    /// Where it opens, if that is no node.
    pub anchor_rect: CopyProp<Option<Rect>>,
    /// Where its trigger is.
    pub trigger_rect: ReadSignal<Option<LayoutRect>>,
    /// Its size, if that is known before it is laid out.
    pub overlay_size: CopyProp<Option<Size>>,
    /// The room there is, if that is not the window.
    pub viewport: CopyProp<Option<Viewport>>,
    /// On which side it opens.
    pub position_options: CopyProp<Option<PositionOptions>>,
    /// What the ids of its parts begin with.
    pub base_id: String,
    /// The node it opens at, if that is not the trigger.
    pub anchor_id: CopyProp<Option<Cow<'static, str>>>,
    /// The node that opened it.
    pub trigger_id: String,
    /// The id of the menu.
    pub menu_id: String,
    /// More style for the panel.
    pub content_slot: StyleSpec,
    /// More style for the items.
    pub item_slot: StyleSpec,
    /// More style for the texts of the items.
    pub item_label_slot: StyleSpec,
}

/// The panel of a menu, without a trigger: [`crate::DropdownMenu`] and menus that open at a place.
pub fn build_menu_panel(cfg: MenuPanelConfig) -> impl View {
    let MenuPanelConfig {
        open: open_copy,
        items: items_copy,
        menu_level,
        latch,
        motion,
        on_select,
        on_open_change,
        keep_mounted,
        opened,
        anchor_rect,
        trigger_rect,
        overlay_size,
        viewport,
        position_options,
        base_id: base_id_menu,
        anchor_id: anchor_id_copy,
        trigger_id: trigger_id_menu,
        menu_id: menu_id_panel,
        content_slot,
        item_slot,
        item_label_slot,
    } = cfg;
    let recipe_theme = try_use_recipe_theme();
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
        motion.record_geometry(OverlayGeometry::from_measured_or_size(
            anchor,
            content_rect.get(),
            None,
        ));
    });
    if let Some(opened) = opened {
        let level = menu_level.clone();
        create_effect(move || {
            if opened.get() > 0 {
                let _is_there = untrack(|| level.focus_first());
            }
        });
    }
    let resolve_panel_slots = move |active: bool, destructive: bool, disabled: bool| {
        let props = DropdownMenuRecipeProps {
            open: open_copy.get(),
            active,
            destructive,
            disabled,
            ..DropdownMenuRecipeProps::default()
        };
        let s = match recipe_theme {
            Some(sig) => sig.with(|rt| rt.resolve_dropdown_menu(&props)),
            None => DropdownMenuRecipe.resolve_slots(&props),
        };
        (s.content, s.item, s.item_label)
    };

    Show::new(
        Prop::Derived(Box::new(move || keep_mounted || motion.is_mounted())),
        move || {
            let b_id = base_id_menu.clone();
            let tid_inner = trigger_id_menu.clone();
            let mid_inner = menu_id_panel.clone();
            let sc_panel = content_slot.clone();
            let si_panel = item_slot.clone();
            let sil_panel = item_label_slot.clone();
            let level_for_items = menu_level.clone();
            let level_for_panel = menu_level.clone();
            let level_for_order = menu_level.clone();
            let b_order = b_id.clone();
            let (b_active, level_for_active) = (b_id.clone(), menu_level.clone());
            nativeview_primitives::menu::provide_existing_menu_level(menu_level.clone());
            create_effect(move || {
                let ordered_ids: Vec<String> = items_copy.with(|list| {
                    list.iter()
                        .filter(|it| {
                            !matches!(it.kind, MenuItemKind::Separator | MenuItemKind::Heading)
                        })
                        .map(|it| format!("{b_order}-item-{}", it.id))
                        .collect()
                });
                level_for_order.sync_order(&ordered_ids);
            });

            let compute_pos = move || {
                let theme = use_theme();
                let opts = position_options.get().unwrap_or_else(|| {
                    PositionOptions::new(Placement::BottomStart).with_offset(4.0)
                });
                let len = items_copy.with(|v| v.len());
                let est_height =
                    (len.max(1) as f32 * theme.scaled_control_px(36.0)) + theme.spacing.xs * 2.0;
                let est_width = 200.0 * theme.text_scale.clamp(1.0, 2.0);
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
                    Size::new(est_width, est_height),
                );
                (opts, computed)
            };

            let menu_mod = crate::parts::html_popover_mod(move || {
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
                    OverlaySpec::anchored(OverlayLayer::Menu, effective_anchor, is_mounted, opts)
                        .with_close_on_escape(!is_exiting)
                        .with_light_dismiss(!is_exiting)
                        .with_manual(is_exiting),
                    data,
                )
            });

            let has_check_col =
                move || items_copy.with(|list| list.iter().any(|it| it.is_checked().is_some()));
            let sc_for_items = sc_panel.clone();
            let items_list = For::new(
                Prop::Derived(Box::new(move || {
                    items_copy.with(|v| v.iter().cloned().enumerate().collect::<Vec<_>>())
                })),
                |(idx, item)| match item.kind {
                    MenuItemKind::Separator => format!("sep-{}-{idx}", item.id),
                    MenuItemKind::Heading => format!("hd-{}-{idx}", item.id),
                    _ if item.is_submenu() => format!("sub-{}", item.id),
                    _ => format!("leaf-{}", item.id),
                },
                move |row: ReadSignal<(usize, MenuItem)>| {
                    let snapshot = row.peek().1;
                    let item_id = snapshot.id.clone();
                    let item_test_id = format!("{b_id}-item-{item_id}");

                    match snapshot.kind {
                        MenuItemKind::Separator => {
                            let sep_tid = format!("{b_id}-sep-{}", row.peek().0);
                            return AnyView::new(render_menu_separator(sep_tid));
                        }
                        MenuItemKind::Heading => {
                            let h_tid = format!("{b_id}-heading-{item_id}");
                            return AnyView::new(render_menu_heading(h_tid, row));
                        }
                        _ => {}
                    }

                    let is_disabled = move || row.with(|(_, it)| !it.is_interactive());
                    let is_destructive = move || row.with(|(_, it)| it.destructive);
                    let si_row = si_panel.clone();
                    let sil_row = sil_panel.clone();
                    let lvl_cls = level_for_items.clone();
                    let tid_cls = item_test_id.clone();
                    let item_class = move || {
                        let item_disabled = is_disabled();
                        let is_active = !item_disabled && lvl_cls.is_active_id(&tid_cls);
                        let (_, item_spec, _) =
                            resolve_panel_slots(is_active, is_destructive(), item_disabled);
                        item_spec.merge(si_row.clone())
                    };

                    let mut key_mods = ModifierList::new();
                    nativeview_primitives::menu::attach_leaf_corridor_modifiers(&mut key_mods);
                    key_mods.extend_list(menu_item_kind_mod(move || row.with(|(_, it)| it.kind)));
                    let lvl_key = level_for_items.clone();
                    key_mods.push(WhenModifier::new(
                        move || !is_disabled(),
                        move || {
                            let lvl_k = lvl_key.clone();
                            TypedEventModifier::<Interaction> {
                                event: InteractionEvent::KeyDown,
                                listener: Rc::new(move |cx| {
                                    dispatch_menu_key(cx, &lvl_k, latch);
                                }),
                            }
                        },
                    ));

                    let lvl_lbl = level_for_items.clone();
                    let tid_lbl = item_test_id.clone();
                    let label_class = move || {
                        let item_disabled = is_disabled();
                        let is_active = !item_disabled && lvl_lbl.is_active_id(&tid_lbl);
                        let (_, _, label_spec) =
                            resolve_panel_slots(is_active, is_destructive(), item_disabled);
                        label_spec.merge(sil_row.clone())
                    };

                    let row_body = render_menu_item_body_reactive(
                        row,
                        "dropdown-menu-item-label",
                        label_class,
                        has_check_col,
                    );

                    if snapshot.is_submenu() {
                        let sub_id = format!("{b_id}-sub-{item_id}");
                        let sub_content_tid = format!("{b_id}-sub-content-{item_id}");
                        let sc_sub = sc_for_items.clone();
                        let sc_sub_cls = sc_sub.clone();
                        let si_sub = si_panel.clone();
                        let sil_sub = sil_panel.clone();
                        let b_sub = b_id.clone();
                        return AnyView::new(
                            nativeview_primitives::menu::Sub::builder()
                                .id(sub_id)
                                .children(AnyView::new((
                                    nativeview_primitives::menu::SubTrigger::builder()
                                        .test_id(item_test_id)
                                        .disabled(Prop::Derived(Box::new(is_disabled)))
                                        .class(Prop::Derived(Box::new(item_class)))
                                        .children(AnyView::new(row_body))
                                        .build(),
                                    nativeview_primitives::menu::SubContent::builder()
                                        .test_id(sub_content_tid)
                                        .class(Prop::Derived(Box::new(move || {
                                            let (content_spec, _, _) =
                                                resolve_panel_slots(false, false, false);
                                            content_spec.merge(sc_sub_cls.clone())
                                        })))
                                        .nv_style(TypedStyle::new().z_index(Layer::Popover.z()))
                                        .children(ChildrenFn::new(move || {
                                            render_dropdown_sub_items(
                                                Prop::Derived(Box::new(move || {
                                                    row.with(|(_, it)| it.children.clone())
                                                })),
                                                b_sub.clone(),
                                                sc_sub.clone(),
                                                si_sub.clone(),
                                                sil_sub.clone(),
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

                    let item_role = menu_item_aria_role(snapshot.kind);
                    let lvl_act = level_for_items.clone();
                    let tid_act = item_test_id.clone();
                    let on_activate = Callback::new(move |()| {
                        let (interactive, keeps_open) = untrack(|| {
                            row.with(|(_, it)| (it.is_interactive(), it.keeps_menu_open))
                        });
                        if interactive && latch.is_open() {
                            lvl_act.set_active_id(&tid_act);
                            if let Some(handler) = on_select {
                                let _ = handler.try_call(item_id.clone());
                            }
                            if !keeps_open {
                                let _ = latch.close_callback(on_open_change);
                            }
                        }
                    });
                    level_for_items.register_item(
                        item_test_id.clone(),
                        untrack(is_disabled),
                        false,
                        on_activate,
                    );
                    let lvl_dis = level_for_items.clone();
                    let tid_dis = item_test_id.clone();
                    create_effect(move || lvl_dis.set_item_disabled(&tid_dis, is_disabled()));
                    let lvl_clean = level_for_items.clone();
                    let tid_clean = item_test_id.clone();
                    on_cleanup(move || lvl_clean.unregister_item(&tid_clean));
                    let lvl_foc = level_for_items.clone();
                    let tid_foc = item_test_id.clone();
                    key_mods.push(TypedEventModifier::<Interaction> {
                        event: InteractionEvent::Focus,
                        listener: Rc::new(move |_| lvl_foc.set_active_id(&tid_foc)),
                    });
                    let lvl_tab = level_for_items.clone();
                    let tid_tab = item_test_id.clone();
                    let pb = Pressable::builder()
                        .id(item_test_id.clone())
                        .test_id(item_test_id)
                        .data_slot("dropdown-menu-item")
                        .aria_role(item_role)
                        .aria_checked(OptProp::Derived(Box::new(move || {
                            row.with(|(_, it)| menu_item_aria_checked(it.kind))
                        })))
                        .disabled(Prop::Derived(Box::new(is_disabled)))
                        .tab_index(OptProp::Derived(Box::new(move || {
                            Some(lvl_tab.tab_index_for(&tid_tab))
                        })))
                        .activation_keys(PressActivationKeys::None)
                        .class(Prop::Derived(Box::new(item_class)))
                        .on_press(on_activate)
                        .with(key_mods)
                        .children(row_body);
                    AnyView::new(pb.build())
                },
            );

            // The items scroll in a node of their own: the fade at its edges would take the border and
            // the background of the panel with it.
            let panel_spec = move || {
                let (content_spec, _, _) = resolve_panel_slots(false, false, false);
                content_spec.merge(sc_panel.clone()).split_scroll_chrome_and_viewport()
            };
            let list_spec = panel_spec.clone();
            let list = Node::new()
                .data_slot("dropdown-menu-list")
                .class(move || tw!("flex flex-col shrink min-h-0 overflow-y-auto").merge(list_spec().1))
                .with(
                    ScrollProps::new()
                        .axes(ScrollAxes::Vertical)
                        .overscroll_behavior_y(OverscrollBehavior::Contain)
                        .fading_edge_length(PANEL_FADE_PX)
                        .scroll_padding_top(PANEL_FADE_PX)
                        .scroll_padding_bottom(PANEL_FADE_PX),
                )
                .child(items_list);

            let mut panel_corridor_mods = ModifierList::new();
            nativeview_primitives::menu::attach_panel_corridor_modifier(&mut panel_corridor_mods);

            Node::new()
                .node_ref(content_ref)
                .debug_id(mid_inner.clone())
                .test_id(mid_inner)
                .data_slot("dropdown-menu-content")
                .with(menu_mod)
                .with(panel_corridor_mods)
                .with(motion.modifier(
                    move || {
                        let (opts, computed) = compute_pos();
                        computed.map_or(opts.placement, |p| p.placement)
                    },
                    || use_is_rtl(None),
                ))
                .aria(AriaProps::new().role(AriaRole::Menu).active_descendant(move || {
                    let id = |item: &MenuItem| format!("{b_active}-item-{}", item.id);
                    let mut ids = items_copy.with(|items| items.iter().map(id).collect::<Vec<_>>()).into_iter();
                    ids.find(|id| opened.is_some() && level_for_active.is_active_id(id))
                }))
                .with(
                    InteractionProps::new()
                        .focusable(true)
                        .tab_index(-1i16)
                        .focus_times(move || opened.map_or(0, |opened| opened.get()))
                        .roving_focus_group(true),
                )
                .class(move || panel_spec().0.merge(tw!("overflow-x-hidden overflow-y-hidden")))
                .style(move || {
                    let (_, computed) = compute_pos();
                    // The item that the keys are at shows where the focus is.
                    let style = TypedStyle::new()
                        .z_index(Layer::Popover.z())
                        .on_focus_visible_with(|style| style.outline(0.0, use_theme().border.focus));
                    apply_anchored_viewport_bounds(style, computed)
                })
                .on_custom("close", move |_| {
                    let _ = latch.close_callback(on_open_change);
                })
                .on_key(InteractionEvent::KeyDown, move |cx| {
                    dispatch_menu_key(cx, &level_for_panel, latch);
                })
                .child(list)
        },
    )
}
