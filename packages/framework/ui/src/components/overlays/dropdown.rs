//! Accessible [`DropdownMenu`] with `menu` / `menuitem` ARIA roles, [`RovingFocus`]
//! vertical arrow/`Home`/`End` navigation skipping disabled items, `Enter` activation,
//! and `Escape` dismissal (a runtime close request reaching the menu's `onclose`).

use std::borrow::Cow;
use std::rc::Rc;

use nativeview_abi::InteractionEvent;
use nativeview_reactive::{create_effect, untrack, Callback, CopyProp, LocalSignal, ReadSignal};
use nativeview_store::ValidatedEvent;
use nativeview_style::{SlotRecipe, StyleSpec, TypedStyle};
use nativeview_tables::tables::{AriaHasPopup, AriaRole, AriaTriState, Interaction, OverlayLayer};
use nativeview_view::{
    component, AnyView, AriaProps, ChildrenFn, EventCx, For, ModifierList, Node, OptProp,
    OptTextProp, Prop, Show, Text, TextProp, TypedEventModifier, View, WhenModifier,
};

use crate::components::actions::{PressActivationKeys, Pressable};
use crate::components::html_tables::OverlaySpec;
use crate::components::interactive::{use_instance_id, InteractionProps};
use crate::components::overlays::close::{use_close_latch_with, CloseLatch};
use crate::components::overlays::dropdown_sub::render_dropdown_sub_items;
use crate::components::overlays::{
    anchored_position_data, apply_anchored_viewport_bounds, resolve_anchored_position,
};
use crate::focus::{FocusableEntry, Orientation, RovingFocus};
use crate::positioning::{Placement, PositionOptions, Rect, Size, Viewport};
use crate::recipes::{
    merge_slot_and_class, try_use_recipe_theme, DropdownMenuRecipe, DropdownMenuRecipeProps,
    DropdownMenuSlots,
};
use crate::theme::{use_theme, Layer};

/// Item entry rendered inside [`DropdownMenu`] (and [`crate::ContextMenu`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MenuItem {
    /// Stable identifier passed to `on_select` when activated.
    pub id: String,
    /// Visible menu item text label.
    pub label: String,
    /// When `true`, keyboard and pointer activation skip this item.
    pub disabled: bool,
    /// When `true`, renders the label using the danger/error text color.
    pub destructive: bool,
    /// Optional nested submenu items (empty for leaf actions).
    pub children: Vec<MenuItem>,
}

impl MenuItem {
    /// Creates an enabled, non-destructive leaf menu item.
    pub fn new(id: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            disabled: false,
            destructive: false,
            children: Vec::new(),
        }
    }

    /// Sets whether this menu item is disabled.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Sets whether this menu item represents a destructive action.
    pub fn destructive(mut self, destructive: bool) -> Self {
        self.destructive = destructive;
        self
    }

    /// Attaches nested submenu items, turning this entry into a cascading submenu trigger.
    pub fn children(mut self, children: impl Into<Vec<MenuItem>>) -> Self {
        self.children = children.into();
        self
    }

    /// Returns `true` when this entry hosts a nested submenu.
    #[inline]
    pub fn is_submenu(&self) -> bool {
        !self.children.is_empty()
    }
}

fn dispatch_menu_key(
    cx: &mut EventCx<'_, ValidatedEvent<'_>>,
    roving: LocalSignal<RovingFocus>,
    latch: CloseLatch,
    on_select: Option<Callback<String>>,
    on_open_change: Option<Callback<bool>>,
) {
    let ev = cx.event();
    if ev.is_composing() || ev.meta() || ev.ctrl() || ev.alt() {
        return;
    }
    match ev.key() {
        k @ ("Enter" | " " | "Space")
            if !ev.repeat() && latch.is_open() && (k == "Enter" || !ev.shift()) =>
        {
            cx.stop_propagation();
            let selected = roving.with_untracked(|r| r.active_id().map(str::to_owned));
            if let Some(id) = selected {
                if let Some(handler) = on_select {
                    let _ = handler.try_call(id);
                }
                let _ = latch.close(on_open_change);
            }
        }
        key @ ("ArrowUp" | "ArrowDown" | "Home" | "End") if latch.is_open() => {
            let key = key.to_owned();
            cx.stop_propagation();
            roving.with_mut(|r| {
                let _ = r.handle_key(&key);
            });
        }
        _ => {}
    }
}

/// Shared menu-panel wiring for [`DropdownMenu`].
pub(crate) struct MenuPanelConfig {
    pub open: CopyProp<bool>,
    pub items: CopyProp<Vec<MenuItem>>,
    pub roving: LocalSignal<RovingFocus>,
    pub latch: CloseLatch,
    pub on_select: Option<Callback<String>>,
    pub on_open_change: Option<Callback<bool>>,
    pub keep_mounted: bool,
    pub anchor_rect: CopyProp<Option<Rect>>,
    pub overlay_size: CopyProp<Option<Size>>,
    pub viewport: CopyProp<Option<Viewport>>,
    pub position_options: CopyProp<Option<PositionOptions>>,
    pub base_id: String,
    pub anchor_id: String,
    pub menu_id: String,
    pub content_slot: StyleSpec,
    pub item_slot: StyleSpec,
    pub item_label_slot: StyleSpec,
}

pub(crate) fn build_menu_panel(cfg: MenuPanelConfig) -> impl View {
    let MenuPanelConfig {
        open: open_copy,
        items: items_copy,
        roving,
        latch,
        on_select,
        on_open_change,
        keep_mounted,
        anchor_rect,
        overlay_size,
        viewport,
        position_options,
        base_id: base_id_menu,
        anchor_id: trigger_id_menu,
        menu_id: menu_id_panel,
        content_slot,
        item_slot,
        item_label_slot,
    } = cfg;
    let recipe_theme = try_use_recipe_theme();
    let resolve_panel_slots = move |active: bool, destructive: bool, disabled: bool| {
        let props = DropdownMenuRecipeProps {
            open: open_copy.get(),
            active,
            destructive,
            disabled,
        };
        let s = match recipe_theme {
            Some(sig) => sig.with(|rt| rt.resolve_dropdown_menu(&props)),
            None => DropdownMenuRecipe.resolve_slots(&props),
        };
        (s.content, s.item, s.item_label)
    };

    Show::new(
        Prop::Derived(Box::new(move || keep_mounted || open_copy.get())),
        move || {
            let b_id = base_id_menu.clone();
            let tid_inner = trigger_id_menu.clone();
            let mid_inner = menu_id_panel.clone();
            let sc_panel = content_slot.clone();
            let si_panel = item_slot.clone();
            let sil_panel = item_label_slot.clone();
            nativeview_primitives::menu::provide_menu_level();

            let compute_pos = move || {
                let theme = use_theme();
                let opts = position_options.get().unwrap_or_else(|| {
                    PositionOptions::new(Placement::BottomStart).with_offset(4.0)
                });
                let len = items_copy.with(|v| v.len());
                let est_height =
                    (len.max(1) as f32 * theme.scaled_control_px(36.0)) + theme.spacing.xs * 2.0;
                let est_width = 200.0 * theme.text_scale.clamp(1.0, 2.0);
                let computed = resolve_anchored_position(
                    anchor_rect.get(),
                    overlay_size.get(),
                    viewport.get(),
                    Some(opts.clone()),
                    Size::new(est_width, est_height),
                );
                (opts, computed)
            };

            let menu_mod = crate::components::html_tables::html_popover_mod(move || {
                let is_open = open_copy.get();
                let (opts, computed) = compute_pos();
                let data = anchored_position_data(opts.placement, computed);
                (
                    is_open,
                    OverlaySpec::anchored(OverlayLayer::Menu, tid_inner.clone(), is_open, opts),
                    data,
                )
            });

            let sc_for_items = sc_panel.clone();
            let items_list = For::new(
                Prop::Derived(Box::new(move || {
                    items_copy.with(|v| v.iter().cloned().enumerate().collect::<Vec<_>>())
                })),
                |(_, item)| item.id.clone(),
                move |row: ReadSignal<(usize, MenuItem)>| {
                    let item_id = row.peek().1.id;
                    let idx_get = move || row.with(|(i, _)| *i);
                    let is_disabled = move || row.with(|(_, it)| it.disabled);
                    let is_destructive = move || row.with(|(_, it)| it.destructive);
                    let item_test_id = format!("{b_id}-item-{item_id}");

                    let si_row = si_panel.clone();
                    let sil_row = sil_panel.clone();
                    let item_class = move || {
                        let item_disabled = is_disabled();
                        let is_active =
                            !item_disabled && roving.with(|r| r.active_index() == Some(idx_get()));
                        let (_, item_spec, _) =
                            resolve_panel_slots(is_active, is_destructive(), item_disabled);
                        item_spec.merge(si_row.clone())
                    };

                    let mut key_mods = ModifierList::new();
                    nativeview_primitives::menu::attach_leaf_corridor_modifiers(&mut key_mods);
                    key_mods.push(WhenModifier::new(
                        move || !is_disabled(),
                        move || TypedEventModifier::<Interaction> {
                            event: InteractionEvent::KeyDown,
                            listener: Rc::new(move |cx| {
                                dispatch_menu_key(cx, roving, latch, on_select, on_open_change);
                            }),
                        },
                    ));

                    let label_text = Text(move || row.with(|(_, it)| it.label.clone()))
                        .data_slot("dropdown-menu-item-label")
                        .class(move || {
                            let item_disabled = is_disabled();
                            let is_active = !item_disabled
                                && roving.with(|r| r.active_index() == Some(idx_get()));
                            let (_, _, label_spec) =
                                resolve_panel_slots(is_active, is_destructive(), item_disabled);
                            label_spec.merge(sil_row.clone())
                        });

                    let is_submenu = row.peek().1.is_submenu();
                    if is_submenu {
                        let sub_children = row.peek().1.children;
                        let sub_id = format!("{b_id}-sub-{item_id}");
                        let sub_content_tid = format!("{b_id}-sub-content-{item_id}");
                        let sc_sub = sc_for_items.clone();
                        let sc_sub_cls = sc_sub.clone();
                        let si_sub = si_panel.clone();
                        let sil_sub = sil_panel.clone();
                        let b_sub = b_id.clone();
                        let trigger_body = Node::new()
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
                            .child(label_text)
                            .child(Text("\u{25B8}"));
                        return AnyView::new(
                            nativeview_primitives::menu::Sub::builder()
                                .id(sub_id)
                                .children(AnyView::new((
                                    nativeview_primitives::menu::SubTrigger::builder()
                                        .test_id(item_test_id)
                                        .disabled(Prop::Derived(Box::new(is_disabled)))
                                        .class(Prop::Derived(Box::new(item_class)))
                                        .children(AnyView::new(trigger_body))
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
                                                &sub_children,
                                                &b_sub,
                                                &sc_sub,
                                                &si_sub,
                                                &sil_sub,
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

                    AnyView::new(
                        Pressable::builder()
                            .id(item_test_id.clone())
                            .test_id(item_test_id)
                            .data_slot("dropdown-menu-item")
                            .aria_role(AriaRole::MenuItem)
                            .disabled(Prop::Derived(Box::new(is_disabled)))
                            .tab_index(OptProp::Derived(Box::new(move || {
                                Some(roving.with(|r| r.tab_index_for(idx_get())) as i16)
                            })))
                            .activation_keys(PressActivationKeys::None)
                            .class(Prop::Derived(Box::new(item_class)))
                            .on_press(move |()| {
                                let (cur_idx, item_disabled) =
                                    untrack(|| row.with(|(i, it)| (*i, it.disabled)));
                                if !item_disabled && latch.is_open() {
                                    roving.with_mut(|r| {
                                        let _ = r.set_active_index(cur_idx);
                                    });
                                    if let Some(handler) = on_select {
                                        let _ = handler.try_call(item_id.clone());
                                    }
                                    let _ = latch.close(on_open_change);
                                }
                            })
                            .with(key_mods)
                            .children(label_text)
                            .build(),
                    )
                },
            );

            let mut panel_corridor_mods = ModifierList::new();
            nativeview_primitives::menu::attach_panel_corridor_modifier(&mut panel_corridor_mods);

            Node::new()
                .debug_id(mid_inner.clone())
                .test_id(mid_inner)
                .data_slot("dropdown-menu-content")
                .with(menu_mod)
                .with(panel_corridor_mods)
                .aria(AriaProps::new().role(AriaRole::Menu))
                .with(
                    InteractionProps::new()
                        .focusable(true)
                        .tab_index(-1i16)
                        .roving_focus_group(true),
                )
                .class(move || {
                    let (content_spec, _, _) = resolve_panel_slots(false, false, false);
                    content_spec.merge(sc_panel.clone())
                })
                .style(move || {
                    let (_, computed) = compute_pos();
                    apply_anchored_viewport_bounds(
                        TypedStyle::new().z_index(Layer::Popover.z()),
                        computed,
                    )
                })
                .on_custom("close", move |_| {
                    let _ = latch.close(on_open_change);
                })
                .on_key(InteractionEvent::KeyDown, move |cx| {
                    dispatch_menu_key(cx, roving, latch, on_select, on_open_change);
                })
                .child(items_list)
        },
    )
}

/// Accessible dropdown menu supporting keyboard roving focus (`ArrowUp`/`ArrowDown`/
/// `Home`/`End`), `Enter`/`Space` item selection, `Escape` dismissal, and optional
/// collision-flipping positioning via [`crate::positioning::compute_overlay_position`].
#[component]
#[allow(clippy::too_many_arguments)]
pub fn DropdownMenu(
    open: Prop<bool>,
    trigger_label: TextProp,
    items: Prop<Vec<MenuItem>>,
    #[prop(optional, strip_option, into)] on_open_change: Option<Callback<bool>>,
    #[prop(optional, strip_option, into)] on_select: Option<Callback<String>>,
    #[prop(default = false)] keep_mounted: bool,
    #[prop(default)] anchor_rect: OptProp<Rect>,
    #[prop(default)] overlay_size: OptProp<Size>,
    #[prop(default)] viewport: OptProp<Viewport>,
    #[prop(default)] position_options: OptProp<PositionOptions>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] slots: DropdownMenuSlots,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    let open_copy = open.into_copy();
    let items_copy = items.into_copy();
    let anchor_rect = anchor_rect.into_copy();
    let overlay_size = overlay_size.into_copy();
    let viewport = viewport.into_copy();
    let position_options = position_options.into_copy();
    let class_copy = class.into_copy();
    let nv_style = nv_style.into_copy();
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

    let roving = LocalSignal::new(untrack(|| {
        items_copy.with(|list| {
            let entries: Vec<FocusableEntry> = list
                .iter()
                .map(|it| FocusableEntry::disabled(it.id.clone(), it.disabled))
                .collect();
            RovingFocus::with_items(Orientation::Vertical, entries)
        })
    }));

    create_effect(move || {
        items_copy.with(|list| {
            let entries: Vec<FocusableEntry> = list
                .iter()
                .map(|it| FocusableEntry::disabled(it.id.clone(), it.disabled))
                .collect();
            let differs = roving.with_untracked(|rv| rv.items() != entries.as_slice());
            if differs {
                roving.with_mut(|rv| rv.set_items(entries));
            }
        });
    });

    let latch = use_close_latch_with(open_copy, move |is_open| {
        if is_open {
            roving.with_mut(|rv| {
                if let Some(idx) = rv.first_enabled() {
                    let _ = rv.set_active_index(idx);
                }
            });
        }
    });

    let tid_init = untrack(|| test_id.get()).map(Cow::into_owned);
    let base_id = use_instance_id("nv-dropdown", tid_init.as_deref());
    let trigger_id = format!("{base_id}-trigger");
    let menu_id = format!("{base_id}-menu");

    let controlled = on_open_change.is_some();

    let menu_view = build_menu_panel(MenuPanelConfig {
        open: open_copy,
        items: items_copy,
        roving,
        latch,
        on_select,
        on_open_change,
        keep_mounted,
        anchor_rect,
        overlay_size,
        viewport,
        position_options,
        base_id: base_id.clone(),
        anchor_id: trigger_id.clone(),
        menu_id: menu_id.clone(),
        content_slot: slot_content,
        item_slot: slot_item,
        item_label_slot: slot_item_label,
    });

    let mut trigger_key_mods = ModifierList::new();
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
                dispatch_menu_key(cx, roving, latch, on_select, on_open_change);
            }
        }),
    });

    let trigger_label_view = Text(trigger_label)
        .data_slot("dropdown-menu-trigger-label")
        .class(move || {
            resolve_dd()
                .trigger_label
                .merge(slot_trigger_label.clone())
        });

    let trigger_view = Pressable::builder()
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
        .on_press(move |()| latch.toggle(on_open_change))
        .with(trigger_key_mods)
        .children(trigger_label_view)
        .build();

    Node::new()
        .test_id(base_id)
        .data_slot("dropdown-menu")
        .with(with)
        .class(move || {
            merge_slot_and_class(resolve_dd().root, slot_root.clone(), class_copy.get())
        })
        .style(move || TypedStyle::new().merge_opt(nv_style.get().as_ref()))
        .child(trigger_view)
        .child(menu_view)
}
