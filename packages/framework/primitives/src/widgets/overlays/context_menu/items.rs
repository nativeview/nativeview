//! Menu items, checkable items, groups, labels, separators, and nested submenus for
//! [`super`] (`context_menu`).

use std::borrow::Cow;
#[cfg(feature = "overlays")]
use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::{Dimension, InteractionEvent};
use nativeview_context_menu::{MenuActionAttributes, MenuItemState};
use nativeview_reactive::{
    create_effect, on_cleanup, provide_context, try_use_context, untrack, Callback, CopyProp,
    LocalSignal,
};
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::tables::{AriaHasPopup, AriaRole, AriaTriState, Interaction};
use nativeview_view::{
    component, table_fn, AnyModifier, AnyView, AriaProps, ChildrenFn, ModifierList, Node, OptProp,
    OptTextProp, Prop, Show, TypedEventModifier, View, WhenModifier,
};
#[cfg(feature = "overlays")]
use nativeview_view::{use_node_rect, use_node_ref};

#[cfg(feature = "overlays")]
use crate::hover_corridor::PointerSample;
use crate::id::use_instance_id;
use crate::pressable::{PressActivationKeys, Pressable};

use super::corridor::PendingHover;
use super::state::{
    handle_menu_keydown, ContextMenuContext, MenuEntry, MenuLevelContext, SubmenuContext,
};
use super::view::data_attrs_modifier;

fn register_level_entry(
    level: &MenuLevelContext,
    item_id: String,
    disabled: bool,
    hidden: bool,
    on_activate: Callback<()>,
    submenu_id: Option<String>,
    open_submenu: Option<Callback<()>>,
) {
    level.register_item(MenuEntry {
        id: item_id.clone(),
        disabled,
        hidden,
        on_activate,
        submenu_id,
        open_submenu,
    });
    let lvl_clean = level.clone();
    on_cleanup(move || {
        lvl_clean.unregister_item(&item_id);
    });
}

fn attach_item_interactions(
    mods: &mut ModifierList,
    level: Option<MenuLevelContext>,
    item_id: String,
    submenu_id: Option<String>,
    open_sub_on_hover: Option<Callback<()>>,
    #[cfg(feature = "overlays")] opened_on_down: Option<Rc<Cell<bool>>>,
) {
    if let Some(lvl) = level.clone() {
        let id_key = item_id.clone();
        mods.push(AnyModifier::new(TypedEventModifier::<Interaction> {
            event: InteractionEvent::KeyDown,
            listener: Rc::new(move |cx| {
                #[cfg(feature = "overlays")]
                lvl.handle_key_preempt();
                handle_menu_keydown(cx, &lvl, Some(&id_key));
            }),
        }));
    }
    if let Some(lvl) = level {
        let hover_enter = PendingHover {
            item_id: item_id.clone(),
            submenu_id: submenu_id.clone(),
            open_sub_on_hover,
        };
        let lvl_enter = lvl.clone();
        mods.push(AnyModifier::new(TypedEventModifier::<Interaction> {
            event: InteractionEvent::PointerEnter,
            listener: Rc::new(move |cx| {
                #[cfg(feature = "overlays")]
                {
                    let sample = PointerSample::from_event(cx.event());
                    lvl_enter.handle_item_pointer_enter(sample, hover_enter.clone());
                }
                #[cfg(not(feature = "overlays"))]
                {
                    let _ = cx;
                    lvl_enter.commit_hover(hover_enter.clone());
                }
            }),
        }));
        #[cfg(feature = "overlays")]
        {
            let lvl_move = lvl.clone();
            mods.push(AnyModifier::new(TypedEventModifier::<Interaction> {
                event: InteractionEvent::PointerMove,
                listener: Rc::new(move |cx| {
                    lvl_move.handle_panel_pointer_move(PointerSample::from_event(cx.event()));
                }),
            }));
            let hover_down = PendingHover {
                item_id,
                submenu_id,
                open_sub_on_hover,
            };
            mods.push(AnyModifier::new(TypedEventModifier::<Interaction> {
                event: InteractionEvent::PointerDown,
                listener: Rc::new(move |cx| {
                    if lvl.handle_item_pointer_down(cx.event().pointer_id(), hover_down.clone())
                        && let Some(flag) = opened_on_down.as_ref()
                    {
                        flag.set(true);
                    }
                }),
            }));
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn build_action_item(
    slot: &'static str,
    prefix: &'static str,
    attrs_copy: CopyProp<MenuActionAttributes>,
    aria_checked: Option<OptProp<AriaTriState>>,
    on_select: Option<Callback<()>>,
    id: OptTextProp,
    test_id: OptTextProp,
    class: Prop<StyleSpec>,
    nv_style: OptProp<TypedStyle>,
    with: ModifierList,
    children: AnyView,
) -> AnyView {
    let initial_attrs = untrack(|| attrs_copy.get());
    if !attrs_copy.is_reactive() && initial_attrs.is_hidden() {
        return AnyView::new(());
    }

    let ctx = try_use_context::<ContextMenuContext>();
    let level = try_use_context::<MenuLevelContext>();
    let explicit_id = untrack(|| id.get())
        .or_else(|| untrack(|| test_id.get()))
        .map(Cow::into_owned);
    let item_id = use_instance_id(prefix, explicit_id.as_deref());

    let ctx_press = ctx.clone();
    let on_press = Callback::new(move |()| {
        let cur = untrack(|| attrs_copy.get());
        if cur.is_disabled() || cur.is_hidden() {
            return;
        }
        if let Some(cb) = on_select {
            let _ = cb.try_call(());
        }
        if !cur.keeps_menu_presented()
            && let Some(c) = ctx_press.as_ref()
        {
            c.set_open(false);
        }
    });

    if let Some(lvl) = level.as_ref() {
        register_level_entry(
            lvl,
            item_id.clone(),
            initial_attrs.is_disabled(),
            initial_attrs.is_hidden(),
            on_press,
            None,
            None,
        );
        if attrs_copy.is_reactive() {
            let lvl_eff = lvl.clone();
            let id_eff = item_id.clone();
            create_effect(move || {
                let cur = attrs_copy.get();
                lvl_eff.update_item_flags(&id_eff, cur.is_disabled(), cur.is_hidden());
            });
        }
    }

    let mut mods = ModifierList::new();
    mods.extend_list(data_attrs_modifier(move || {
        if attrs_copy.get().is_destructive() {
            vec![("destructive".to_owned(), "true".to_owned())]
        } else {
            Vec::new()
        }
    }));

    let enabled_prop = Prop::Derived(Box::new(move || !attrs_copy.get().is_disabled()));
    let lvl_mod = level.clone();
    let id_mod = item_id.clone();
    mods.push(WhenModifier::new(enabled_prop, move || {
        let mut inner = ModifierList::new();
        attach_item_interactions(
            &mut inner, lvl_mod.clone(), id_mod.clone(), None, None,
            #[cfg(feature = "overlays")] None,
        );
        inner
    }));
    mods.extend_list(with);

    let tab_index = level.map(|lvl| {
        let id_tab = item_id.clone();
        OptProp::Derived(Box::new(move || {
            Some(lvl.roving.with(|r| r.tab_index_for_id(&id_tab) as i16))
        }))
    });

    let nv_copy = nv_style.into_copy();
    let effective_style = OptProp::Derived(Box::new(move || {
        let mut st = nv_copy.get().unwrap_or_default();
        if attrs_copy.get().is_hidden() {
            st = st.display(nativeview_tables::tables::Display::None);
        }
        Some(st)
    }));

    let mut b = Pressable::builder()
        .disabled(Prop::Derived(Box::new(move || attrs_copy.get().is_disabled())))
        .role(AriaRole::MenuItem)
        .activation_keys(PressActivationKeys::None)
        .id(item_id)
        .test_id(test_id)
        .data_slot(slot)
        .class(class)
        .nv_style(effective_style)
        .with(mods)
        .children(children);
    if let Some(ac) = aria_checked {
        b = b.aria_checked(ac);
    }
    if attrs_copy.is_reactive() || !initial_attrs.is_disabled() {
        b = b.on_press(on_press);
    }
    if let Some(ti) = tab_index {
        b = b.tab_index(ti);
    }
    AnyView::new(b.build())
}

/// Actionable item inside [`super::Content`] or [`SubContent`] supporting reactive canonical
/// [`MenuActionAttributes`] (`DESTRUCTIVE`, `DISABLED`, `HIDDEN`, `KEEPS_MENU_PRESENTED`).
#[component]
#[allow(clippy::too_many_arguments)]
pub fn Item(
    #[prop(default)] attributes: Prop<MenuActionAttributes>,
    #[prop(optional, strip_option, into)] on_select: Option<Callback<()>>,
    #[prop(default)] id: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    build_action_item(
        "context-menu-item",
        "nv-cm-item",
        attributes.into_copy(),
        None,
        on_select,
        id,
        test_id,
        class,
        nv_style,
        with,
        children,
    )
}

/// Checkable context menu item (`role="menuitem"`, `aria-checked`, reactive canonical
/// [`MenuItemState`] and [`MenuActionAttributes`]).
#[component]
#[allow(clippy::too_many_arguments)]
pub fn CheckboxItem(
    #[prop(default)] state: Prop<MenuItemState>,
    #[prop(default)] attributes: Prop<MenuActionAttributes>,
    #[prop(optional, strip_option, into)] on_select: Option<Callback<()>>,
    #[prop(default)] id: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let state_copy = state.into_copy();
    let aria_checked = OptProp::Derived(Box::new(move || {
        Some(match state_copy.get() {
            MenuItemState::Off => AriaTriState::False,
            MenuItemState::On => AriaTriState::True,
            MenuItemState::Mixed => AriaTriState::Mixed,
        })
    }));
    build_action_item(
        "context-menu-checkbox-item",
        "nv-cm-checkbox",
        attributes.into_copy(),
        Some(aria_checked),
        on_select,
        id,
        test_id,
        class,
        nv_style,
        with,
        children,
    )
}

/// Inline section grouping related context menu items (`UIMenuOptionsDisplayInline`).
#[component]
pub fn Group(
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let nv_copy = nv_style.into_copy();
    let mut node = Node::new()
        .data_slot("context-menu-group")
        .aria(AriaProps::new().role(AriaRole::Group))
        .class(class)
        .with(with);
    if nv_copy.is_reactive() || untrack(|| nv_copy.get().is_some()) {
        node = node.style(move || nv_copy.get().unwrap_or_default());
    }
    node.child(children)
}

/// Section header label inside a [`Group`] or [`super::Content`].
#[component]
pub fn Label(#[prop(default)] class: Prop<StyleSpec>, children: AnyView) -> impl View {
    Node::new()
        .data_slot("context-menu-label")
        .class(class)
        .child(children)
}

/// Visual separator between context menu groups (`role="separator"`).
#[component]
pub fn Separator(#[prop(default)] class: Prop<StyleSpec>) -> impl View {
    Node::new()
        .data_slot("context-menu-separator")
        .aria(AriaProps::new().role(AriaRole::Separator))
        .class(class)
}

/// Nested submenu container (`Sub` + `SubTrigger` + `SubContent`) positioned relatively so
/// [`SubContent`] floats beside [`SubTrigger`] without expanding the parent menu vertically.
#[component]
pub fn Sub(#[prop(default)] id: OptTextProp, children: AnyView) -> impl View {
    let parent_level = try_use_context::<MenuLevelContext>();
    let explicit_id = untrack(|| id.get()).map(Cow::into_owned);
    let sub_id = use_instance_id("nv-cm-sub", explicit_id.as_deref());
    let open = LocalSignal::new(false);

    if let Some(parent) = parent_level.clone() {
        let sub_id_watch = sub_id.clone();
        create_effect(move || {
            let active_sub = parent.open_sub.get();
            if active_sub.as_deref() != Some(sub_id_watch.as_str()) && untrack(|| open.get()) {
                let _ = open.try_set(false);
            }
        });
    }

    let sub_id_close = sub_id.clone();
    #[cfg(feature = "overlays")]
    let parent_for_ctx = parent_level.clone();
    let close_cb = Callback::new(move |()| {
        let _ = open.try_set(false);
        if let Some(parent) = parent_level.as_ref()
            && untrack(|| parent.open_sub.get()).as_deref() == Some(sub_id_close.as_str())
        {
            let _ = parent.open_sub.try_set(None);
        }
    });
    let level = MenuLevelContext::new(Some(close_cb));
    #[cfg(feature = "overlays")]
    let (trigger_ref, content_ref) = (use_node_ref(), use_node_ref());
    #[cfg(feature = "overlays")]
    let (trigger_rect, content_rect) = (use_node_rect(trigger_ref), use_node_rect(content_ref));

    provide_context(SubmenuContext {
        id: sub_id,
        open,
        level,
        #[cfg(feature = "overlays")]
        parent_level: parent_for_ctx,
        #[cfg(feature = "overlays")]
        trigger_ref,
        #[cfg(feature = "overlays")]
        trigger_rect,
        #[cfg(feature = "overlays")]
        content_ref,
        #[cfg(feature = "overlays")]
        content_rect,
    });
    Node::new()
        .data_slot("context-menu-sub")
        .style(TypedStyle::new().position_relative())
        .child(children)
}

/// Trigger opening/toggling the enclosing [`Sub`] submenu on hover, press, or `ArrowRight`.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn SubTrigger(
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(default)] id: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let parent_level = try_use_context::<MenuLevelContext>();
    let sub = try_use_context::<SubmenuContext>();
    let dis_copy = disabled.into_copy();
    let initial_disabled = untrack(|| dis_copy.get());

    let explicit_id = untrack(|| id.get())
        .or_else(|| untrack(|| test_id.get()))
        .map(Cow::into_owned);
    let item_id = match explicit_id {
        Some(explicit) => explicit,
        None => sub
            .as_ref()
            .map(|s| format!("{}-trigger", s.id))
            .unwrap_or_else(|| use_instance_id("nv-cm-sub-trigger", None)),
    };
    let submenu_id = sub.as_ref().map(|s| s.id.clone());

    let open_sub_cb = sub.as_ref().map(|s| {
        let (s_open, s_lvl) = (s.open, s.level.clone());
        #[cfg(feature = "overlays")]
        let (parent_geo, trig_rect, cont_rect) = (parent_level.clone(), s.trigger_rect, s.content_rect);
        Callback::new(move |()| {
            #[cfg(feature = "overlays")]
            if let Some(p) = parent_geo.as_ref() {
                p.set_active_sub_geometry(trig_rect, cont_rect, s_lvl.clone());
            }
            let _ = s_open.try_set(true);
            s_lvl.focus_first();
        })
    });

    #[cfg(feature = "overlays")]
    let opened_on_down = Rc::new(Cell::new(false));
    let toggle_cb = sub.as_ref().map(|s| {
        let (s_open, s_lvl, parent, sub_key) =
            (s.open, s.level.clone(), parent_level.clone(), s.id.clone());
        #[cfg(feature = "overlays")]
        let (flag, trig_rect, cont_rect) = (Rc::clone(&opened_on_down), s.trigger_rect, s.content_rect);
        Callback::new(move |()| {
            #[cfg(feature = "overlays")]
            if flag.replace(false) {
                return;
            }
            let next = !untrack(|| s_open.get());
            #[cfg(feature = "overlays")]
            if next && let Some(p) = parent.as_ref() {
                p.set_active_sub_geometry(trig_rect, cont_rect, s_lvl.clone());
            }
            let _ = s_open.try_set(next);
            if let Some(p) = parent.as_ref() {
                let _ = p.open_sub.try_set(next.then(|| sub_key.clone()));
            }
            if next {
                s_lvl.focus_first();
            }
        })
    });

    if let Some(lvl) = parent_level.as_ref() {
        let activate_cb = toggle_cb.unwrap_or_else(|| Callback::new(|()| {}));
        register_level_entry(
            lvl,
            item_id.clone(),
            initial_disabled,
            false,
            activate_cb,
            submenu_id.clone(),
            open_sub_cb,
        );
        let lvl_eff = lvl.clone();
        let id_eff = item_id.clone();
        create_effect(move || {
            lvl_eff.update_item_flags(&id_eff, dis_copy.get(), false);
        });
    }

    let mut mods = ModifierList::new();
    let enabled_prop = Prop::Derived(Box::new(move || !dis_copy.get()));
    let lvl_mod = parent_level.clone();
    let id_mod = item_id.clone();
    let sub_mod = submenu_id.clone();
    #[cfg(feature = "overlays")]
    let opened_flag_mod = Rc::clone(&opened_on_down);
    mods.push(WhenModifier::new(enabled_prop, move || {
        let mut inner = ModifierList::new();
        attach_item_interactions(
            &mut inner, lvl_mod.clone(), id_mod.clone(), sub_mod.clone(), open_sub_cb,
            #[cfg(feature = "overlays")] Some(Rc::clone(&opened_flag_mod)),
        );
        #[cfg(feature = "overlays")]
        if let (Some(p), Some(sid)) = (lvl_mod.clone(), sub_mod.clone()) {
            inner.push(AnyModifier::new(TypedEventModifier::<Interaction> {
                event: InteractionEvent::PointerLeave,
                listener: Rc::new(move |cx| {
                    p.arm_corridor_from_leave(PointerSample::from_event(cx.event()), &sid);
                }),
            }));
        }
        inner
    }));
    mods.extend_list(with);

    let expanded = sub.as_ref().map(|s| {
        let s_open = s.open;
        OptProp::Derived(Box::new(move || {
            Some(if s_open.get() {
                AriaTriState::True
            } else {
                AriaTriState::False
            })
        }))
    });

    let tab_index = parent_level.map(|lvl| {
        let id_tab = item_id.clone();
        OptProp::Derived(Box::new(move || {
            Some(lvl.roving.with(|r| r.tab_index_for_id(&id_tab) as i16))
        }))
    });

    let mut b = Pressable::builder()
        .disabled(Prop::Derived(Box::new(move || dis_copy.get())))
        .role(AriaRole::MenuItem)
        .aria_haspopup(AriaHasPopup::Menu)
        .activation_keys(PressActivationKeys::None)
        .id(item_id)
        .test_id(test_id)
        .data_slot("context-menu-sub-trigger")
        .class(class)
        .nv_style(nv_style)
        .with(mods)
        .children(children);
    if let Some(exp) = expanded {
        b = b.aria_expanded(exp);
    }
    if let Some(ti) = tab_index {
        b = b.tab_index(ti);
    }
    if let Some(cb) = toggle_cb {
        b = b.on_press(cb);
    }
    #[cfg(feature = "overlays")]
    if let Some(s) = sub.as_ref() {
        b = b.node_ref(s.trigger_ref);
    }
    b.build()
}

/// Floating content surface for an open [`Sub`] submenu (`role="menu"`), positioned absolutely
/// beside its [`SubTrigger`] with vertical roving focus (`ArrowUp`/`ArrowDown`/`Home`/`End`) and
/// `ArrowLeft` close-to-parent.
#[component]
pub fn SubContent(
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    children: ChildrenFn,
) -> impl View {
    let sub = try_use_context::<SubmenuContext>();
    let tid_copy = test_id.into_copy();
    let class_copy = class.into_copy();
    let nv_copy = nv_style.into_copy();
    let is_open = Prop::Derived(Box::new({
        let sub = sub.clone();
        move || sub.as_ref().is_some_and(|s| s.open.get())
    }));

    Show::new(is_open, move || {
        let mut mods = ModifierList::new();
        mods.push(table_fn(|tx, node| {
            tx.edit::<Interaction>(node)
                .focusable(true)
                .tab_index(Some(-1))
                .roving_focus_group(true);
        }));
        if let Some(s) = sub.as_ref() {
            provide_context(s.level.clone());
            let lvl_key = s.level.clone();
            mods.push(AnyModifier::new(TypedEventModifier::<Interaction> {
                event: InteractionEvent::KeyDown,
                listener: Rc::new(move |cx| {
                    #[cfg(feature = "overlays")]
                    lvl_key.handle_key_preempt();
                    handle_menu_keydown(cx, &lvl_key, None);
                }),
            }));
            #[cfg(feature = "overlays")]
            {
                if let Some(parent) = s.parent_level.clone() {
                    mods.push(AnyModifier::new(TypedEventModifier::<Interaction> {
                        event: InteractionEvent::PointerEnter,
                        listener: Rc::new(move |_| {
                            parent.clear_corridor();
                        }),
                    }));
                }
                let lvl_move = s.level.clone();
                mods.push(AnyModifier::new(TypedEventModifier::<Interaction> {
                    event: InteractionEvent::PointerMove,
                    listener: Rc::new(move |cx| {
                        lvl_move.handle_panel_pointer_move(PointerSample::from_event(cx.event()));
                    }),
                }));
            }
        }
        let mut node = Node::new()
            .test_id(move || tid_copy.get())
            .data_slot("context-menu-sub-content")
            .aria(AriaProps::new().role(AriaRole::Menu))
            .class(move || class_copy.get())
            .style(move || {
                TypedStyle::new()
                    .position_absolute()
                    .inset_left(Dimension::Percent(100.0))
                    .inset_top_px(0.0)
                    .merge_opt(nv_copy.get().as_ref())
            })
            .with(mods);
        #[cfg(feature = "overlays")]
        if let Some(s) = sub.as_ref() {
            node = node.node_ref(s.content_ref);
        }
        node = node.child(children.call());
        node
    })
}
