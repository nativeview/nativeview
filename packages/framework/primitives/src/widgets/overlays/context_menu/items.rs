//! Menu items, checkable items, groups, labels, separators, and nested submenus for
//! [`super`] (`context_menu`).

use std::borrow::Cow;
use std::rc::Rc;

use nativeview_abi::InteractionEvent;
use nativeview_context_menu::{MenuActionAttributes, MenuItemState};
use nativeview_reactive::{
    create_effect, on_cleanup, provide_context, try_use_context, untrack, Callback, LocalSignal,
};
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::tables::{AriaHasPopup, AriaRole, AriaTriState, Interaction};
use nativeview_view::{
    component, table_fn, AnyModifier, AnyView, AriaProps, ChildrenFn, ModifierList, Node, OptProp,
    OptTextProp, Prop, Show, TypedEventModifier, View, WhenModifier,
};

use crate::id::use_instance_id;
use crate::pressable::{PressActivationKeys, Pressable};

use super::state::{
    handle_menu_keydown, ContextMenuContext, MenuEntry, MenuLevelContext, SubmenuContext,
};
use super::view::data_attrs_modifier;

fn register_level_entry(
    level: &MenuLevelContext,
    item_id: String,
    disabled: bool,
    on_activate: Callback<()>,
    open_submenu: Option<Callback<()>>,
) {
    level.register_item(MenuEntry {
        id: item_id.clone(),
        disabled,
        on_activate,
        open_submenu,
    });
    let lvl_clean = level.clone();
    on_cleanup(move || {
        lvl_clean.unregister_item(&item_id);
    });
}

fn attach_item_interactions(
    mods: &mut ModifierList,
    root: Option<ContextMenuContext>,
    level: Option<MenuLevelContext>,
    item_id: String,
    disabled: bool,
    open_sub_on_hover: Option<Callback<()>>,
) {
    if disabled {
        return;
    }
    if let (Some(r), Some(lvl)) = (root, level.clone()) {
        let id_key = item_id.clone();
        mods.push(AnyModifier::new(TypedEventModifier::<Interaction> {
            event: InteractionEvent::KeyDown,
            listener: Rc::new(move |cx| {
                handle_menu_keydown(cx, &r, &lvl, Some(&id_key));
            }),
        }));
    }
    if let Some(lvl) = level {
        let id_hover = item_id;
        mods.push(AnyModifier::new(TypedEventModifier::<Interaction> {
            event: InteractionEvent::PointerEnter,
            listener: Rc::new(move |_| {
                lvl.set_active(&id_hover);
                if let Some(open_sub) = open_sub_on_hover {
                    let _ = lvl.open_sub.try_set(Some(id_hover.clone()));
                    let _ = open_sub.try_call(());
                } else if untrack(|| lvl.open_sub.get()).is_some() {
                    let _ = lvl.open_sub.try_set(None);
                }
            }),
        }));
    }
}

/// Actionable item inside [`super::Content`] or [`SubContent`] supporting canonical
/// [`MenuActionAttributes`] (`DESTRUCTIVE`, `DISABLED`, `HIDDEN`, `KEEPS_MENU_PRESENTED`).
#[component]
#[allow(clippy::too_many_arguments)]
pub fn Item(
    #[prop(default)] attributes: MenuActionAttributes,
    #[prop(optional, strip_option, into)] on_select: Option<Callback<()>>,
    #[prop(default)] id: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    if attributes.is_hidden() {
        return AnyView::new(());
    }

    let ctx = try_use_context::<ContextMenuContext>();
    let level = try_use_context::<MenuLevelContext>();
    let disabled = attributes.is_disabled();
    let destructive = attributes.is_destructive();
    let keeps_open = attributes.keeps_menu_presented();

    let explicit_id = untrack(|| id.get())
        .or_else(|| untrack(|| test_id.get()))
        .map(Cow::into_owned);
    let item_id = use_instance_id("nv-cm-item", explicit_id.as_deref());

    let ctx_press = ctx.clone();
    let on_press = Callback::new(move |()| {
        if let Some(cb) = on_select {
            let _ = cb.try_call(());
        }
        if !keeps_open
            && let Some(c) = ctx_press.as_ref()
        {
            c.set_open(false);
        }
    });

    if let Some(lvl) = level.as_ref() {
        register_level_entry(lvl, item_id.clone(), disabled, on_press, None);
    }

    let mut mods = ModifierList::new();
    if destructive {
        mods.extend_list(data_attrs_modifier(|| {
            vec![("destructive".to_owned(), "true".to_owned())]
        }));
    }
    attach_item_interactions(&mut mods, ctx, level.clone(), item_id.clone(), disabled, None);
    mods.extend_list(with);

    let tab_index = level.map(|lvl| {
        let id_tab = item_id.clone();
        OptProp::Derived(Box::new(move || {
            Some(lvl.roving.with(|r| r.tab_index_for_id(&id_tab) as i16))
        }))
    });

    let mut b = Pressable::builder()
        .disabled(disabled)
        .role(AriaRole::MenuItem)
        .activation_keys(PressActivationKeys::None)
        .id(item_id)
        .test_id(test_id)
        .data_slot("context-menu-item")
        .class(class)
        .nv_style(nv_style)
        .with(mods)
        .children(children);
    if !disabled {
        b = b.on_press(on_press);
    }
    if let Some(ti) = tab_index {
        b = b.tab_index(ti);
    }
    AnyView::new(b.build())
}

/// Checkable context menu item (`role="menuitem"`, `aria-checked`, canonical [`MenuItemState`]
/// and [`MenuActionAttributes`]).
#[component]
#[allow(clippy::too_many_arguments)]
pub fn CheckboxItem(
    #[prop(default)] state: Prop<MenuItemState>,
    #[prop(default)] attributes: MenuActionAttributes,
    #[prop(optional, strip_option, into)] on_select: Option<Callback<()>>,
    #[prop(default)] id: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    if attributes.is_hidden() {
        return AnyView::new(());
    }

    let ctx = try_use_context::<ContextMenuContext>();
    let level = try_use_context::<MenuLevelContext>();
    let state_copy = state.into_copy();
    let disabled = attributes.is_disabled();
    let destructive = attributes.is_destructive();
    let keeps_open = attributes.keeps_menu_presented();

    let explicit_id = untrack(|| id.get())
        .or_else(|| untrack(|| test_id.get()))
        .map(Cow::into_owned);
    let item_id = use_instance_id("nv-cm-checkbox", explicit_id.as_deref());

    let aria_checked = OptProp::Derived(Box::new(move || {
        Some(match state_copy.get() {
            MenuItemState::Off => AriaTriState::False,
            MenuItemState::On => AriaTriState::True,
            MenuItemState::Mixed => AriaTriState::Mixed,
        })
    }));

    let ctx_press = ctx.clone();
    let on_press = Callback::new(move |()| {
        if let Some(cb) = on_select {
            let _ = cb.try_call(());
        }
        if !keeps_open
            && let Some(c) = ctx_press.as_ref()
        {
            c.set_open(false);
        }
    });

    if let Some(lvl) = level.as_ref() {
        register_level_entry(lvl, item_id.clone(), disabled, on_press, None);
    }

    let mut mods = ModifierList::new();
    if destructive {
        mods.extend_list(data_attrs_modifier(|| {
            vec![("destructive".to_owned(), "true".to_owned())]
        }));
    }
    attach_item_interactions(&mut mods, ctx, level.clone(), item_id.clone(), disabled, None);
    mods.extend_list(with);

    let tab_index = level.map(|lvl| {
        let id_tab = item_id.clone();
        OptProp::Derived(Box::new(move || {
            Some(lvl.roving.with(|r| r.tab_index_for_id(&id_tab) as i16))
        }))
    });

    let mut b = Pressable::builder()
        .disabled(disabled)
        .role(AriaRole::MenuItem)
        .aria_checked(aria_checked)
        .activation_keys(PressActivationKeys::None)
        .id(item_id)
        .test_id(test_id)
        .data_slot("context-menu-checkbox-item")
        .class(class)
        .nv_style(nv_style)
        .with(mods)
        .children(children);
    if !disabled {
        b = b.on_press(on_press);
    }
    if let Some(ti) = tab_index {
        b = b.tab_index(ti);
    }
    AnyView::new(b.build())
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

/// Nested submenu container (`Sub` + `SubTrigger` + `SubContent`).
#[component]
pub fn Sub(#[prop(default)] id: OptTextProp, children: AnyView) -> impl View {
    let parent_level = try_use_context::<MenuLevelContext>();
    let explicit_id = untrack(|| id.get()).map(Cow::into_owned);
    let sub_id = use_instance_id("nv-cm-sub", explicit_id.as_deref());
    let open = LocalSignal::new(false);

    // Close this submenu automatically when the enclosing level opens a different sibling submenu
    // or hovers a non-submenu sibling item.
    if let Some(parent) = parent_level {
        let sub_id_watch = sub_id.clone();
        create_effect(move || {
            let active_sub = parent.open_sub.get();
            if active_sub.as_deref() != Some(sub_id_watch.as_str()) && untrack(|| open.get()) {
                let _ = open.try_set(false);
            }
        });
    }

    let close_cb = Callback::new(move |()| {
        let _ = open.try_set(false);
    });
    let level = MenuLevelContext::new(Some(close_cb));

    provide_context(SubmenuContext {
        id: sub_id,
        open,
        level,
    });
    children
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
    let ctx = try_use_context::<ContextMenuContext>();
    let parent_level = try_use_context::<MenuLevelContext>();
    let sub = try_use_context::<SubmenuContext>();
    let dis_copy = disabled.into_copy();
    let initial_disabled = untrack(|| dis_copy.get());

    let explicit_id = untrack(|| id.get())
        .or_else(|| untrack(|| test_id.get()))
        .map(Cow::into_owned);
    let item_id = sub
        .as_ref()
        .map(|s| s.id.clone())
        .unwrap_or_else(|| use_instance_id("nv-cm-sub-trigger", explicit_id.as_deref()));

    let open_sub_cb = sub.as_ref().map(|s| {
        let s_open = s.open;
        let s_lvl = s.level.clone();
        Callback::new(move |()| {
            let _ = s_open.try_set(true);
            s_lvl.focus_first();
        })
    });

    let toggle_cb = sub.as_ref().map(|s| {
        let s_open = s.open;
        let s_lvl = s.level.clone();
        let parent = parent_level.clone();
        let id_toggle = item_id.clone();
        Callback::new(move |()| {
            let next = !untrack(|| s_open.get());
            let _ = s_open.try_set(next);
            if let Some(p) = parent.as_ref() {
                let _ = p.open_sub.try_set(next.then(|| id_toggle.clone()));
            }
            if next {
                s_lvl.focus_first();
            }
        })
    });

    if let Some(lvl) = parent_level.as_ref() {
        let activate_cb = toggle_cb.unwrap_or_else(|| Callback::new(|()| {}));
        register_level_entry(lvl, item_id.clone(), initial_disabled, activate_cb, open_sub_cb);
        let lvl_eff = lvl.clone();
        let id_eff = item_id.clone();
        create_effect(move || {
            lvl_eff.set_item_disabled(&id_eff, dis_copy.get());
        });
    }

    let mut mods = ModifierList::new();
    let enabled_prop = Prop::Derived(Box::new(move || !dis_copy.get()));
    let ctx_mod = ctx.clone();
    let lvl_mod = parent_level.clone();
    let id_mod = item_id.clone();
    mods.push(WhenModifier::new(enabled_prop, move || {
        let mut inner = ModifierList::new();
        attach_item_interactions(
            &mut inner,
            ctx_mod.clone(),
            lvl_mod.clone(),
            id_mod.clone(),
            false,
            open_sub_cb,
        );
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
    b.build()
}

/// Content surface for an open [`Sub`] submenu (`role="menu"`), supporting its own vertical
/// roving focus (`ArrowUp`/`ArrowDown`/`Home`/`End`), `ArrowLeft` close-to-parent, and `Escape`
/// full menu dismissal.
#[component]
pub fn SubContent(
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    children: ChildrenFn,
) -> impl View {
    let root = try_use_context::<ContextMenuContext>();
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
            if let Some(r) = root.as_ref() {
                let r_key = r.clone();
                let lvl_key = s.level.clone();
                mods.push(AnyModifier::new(TypedEventModifier::<Interaction> {
                    event: InteractionEvent::KeyDown,
                    listener: Rc::new(move |cx| {
                        handle_menu_keydown(cx, &r_key, &lvl_key, None);
                    }),
                }));
            }
        }
        let mut node = Node::new()
            .test_id(move || tid_copy.get())
            .data_slot("context-menu-sub-content")
            .aria(AriaProps::new().role(AriaRole::Menu))
            .class(move || class_copy.get())
            .with(mods);
        if nv_copy.is_reactive() || untrack(|| nv_copy.get().is_some()) {
            node = node.style(move || nv_copy.get().unwrap_or_default());
        }
        node.child(children.call())
    })
}
