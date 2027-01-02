//! Unstyled compound Menu primitive (`menu::{Root, Trigger, Content, Item, Separator, Sub,
//! SubTrigger, SubContent}`) shared by dropdown menus and context menus, with safe-polygon
//! [`crate::hover_corridor::HoverCorridor`] support for cascading submenus.

mod cascade;
mod dispatch;
#[cfg(feature = "overlays")]
pub(crate) mod hover;
pub(crate) mod panel;
mod sub;
pub(crate) mod sub_kbd;

use std::borrow::Cow;
use std::rc::Rc;

use nativeview_abi::InteractionEvent;
use nativeview_reactive::{Callback, CopyProp, provide_context, try_use_context, untrack};
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::tables::{AriaHasPopup, AriaRole, AriaTriState, Interaction, OverlayLayer};
use nativeview_view::{
    AnyModifier, AnyView, AriaProps, ChildrenFn, ControlledSignal, ModifierList, Node, OptProp,
    OptTextProp, Prop, Show, TypedEventModifier, View, component, use_controlled_signal,
};

#[cfg(feature = "overlays")]
use crate::hover_corridor::PointerSample;
use crate::id::use_instance_id;
use crate::overlay::{CloseLatch, overlay_modifiers, use_close_latch, with_overlay_close};
use crate::pressable::{PressActivationKeys, Pressable};

pub use self::cascade::{Sub, SubContent, SubTrigger};
use self::sub::{MenuLevel, PendingSubHover};
pub use self::sub::{
    MenuLevelHandle, attach_leaf_corridor_modifiers, attach_panel_corridor_modifier,
    is_menu_level_item_active, open_menu_submenu, provide_existing_menu_level, provide_menu_level,
    sync_menu_level_order,
};

#[derive(Clone)]
struct MenuContext {
    open: ControlledSignal<bool>,
    latch: CloseLatch,
    content_id: String,
}

impl MenuContext {
    fn set_open(&self, next: bool) {
        self.latch.set_open(&self.open, next);
    }
}

/// Root provider managing controlled or uncontrolled open state for a compound Menu.
#[component]
pub fn Root(
    #[prop(default)] open: OptProp<bool>,
    #[prop(default = false)] default_open: bool,
    #[prop(optional, strip_option, into)] on_open_change: Option<Callback<bool>>,
    #[prop(default)] id: OptTextProp,
    children: AnyView,
) -> impl View {
    let open_sig = use_controlled_signal(open, default_open, on_open_change);
    let open_copy = CopyProp::from_derived(move || open_sig.get());
    let latch = use_close_latch(open_copy);
    let explicit_id = untrack(|| id.get()).map(Cow::into_owned);
    let base_id = use_instance_id("nv-menu", explicit_id.as_deref());

    provide_context(MenuContext {
        open: open_sig,
        latch,
        content_id: format!("{base_id}-content"),
    });

    children
}

/// Interactive trigger toggling the enclosing [`Root`] menu.
#[component]
pub fn Trigger(
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let ctx = try_use_context::<MenuContext>();
    let expanded = ctx.as_ref().map(|c| {
        let s = c.open;
        OptProp::Derived(Box::new(move || {
            Some(if s.get() {
                AriaTriState::True
            } else {
                AriaTriState::False
            })
        }))
    });
    let controls = ctx
        .as_ref()
        .map(|c| OptTextProp::Static(Some(Cow::Owned(c.content_id.clone()))))
        .unwrap_or_default();
    let on_press = ctx.map(|c| {
        Callback::new(move |()| {
            let cur = untrack(|| c.open.get());
            c.set_open(!cur);
        })
    });

    let mut b = Pressable::builder()
        .disabled(disabled)
        .test_id(test_id)
        .data_slot("menu-trigger")
        .accessibility_label(accessibility_label)
        .aria_haspopup(AriaHasPopup::Menu)
        .aria_controls(controls)
        .class(class)
        .nv_style(nv_style)
        .with(with)
        .children(children);
    if let Some(exp) = expanded {
        b = b.aria_expanded(exp);
    }
    if let Some(cb) = on_press {
        b = b.on_press(cb);
    }
    b.build()
}

/// Popup menu container mounted in the popover layer while [`Root`] is open (`role="menu"`).
#[component]
pub fn Content(
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    children: ChildrenFn,
) -> impl View {
    let ctx = try_use_context::<MenuContext>();
    let class_copy = class.into_copy();
    let nv_style_copy = nv_style.into_copy();
    let tid_copy = test_id.into_copy();
    let is_open = Prop::Derived(Box::new({
        let ctx = ctx.clone();
        move || ctx.as_ref().is_some_and(|c| c.open.get())
    }));
    Show::new(is_open, move || {
        let level = MenuLevel::new();
        provide_context(level.clone());
        let mut mods = ModifierList::new();
        let lvl_key = level.clone();
        mods.push(AnyModifier::new(TypedEventModifier::<Interaction> {
            event: InteractionEvent::KeyDown,
            listener: Rc::new(move |cx| {
                let ev = cx.event();
                if ev.is_composing() || ev.meta() || ev.ctrl() || ev.alt() {
                    return;
                }
                let is_rtl = untrack(panel::is_rtl_locale);
                if lvl_key
                    .kbd
                    .dispatch_root_content_key(ev.key(), ev.repeat(), ev.shift(), is_rtl)
                {
                    cx.prevent_default();
                    cx.stop_propagation();
                }
            }),
        }));
        mods.push(AnyModifier::new(nativeview_view::table_fn(|tx, n| {
            tx.edit::<Interaction>(n)
                .focusable(true)
                .tab_index(Some(-1i16))
                .roving_focus_group(true);
        })));
        #[cfg(feature = "overlays")]
        {
            let lvl_move = level.clone();
            mods.push(AnyModifier::new(TypedEventModifier::<Interaction> {
                event: InteractionEvent::PointerMove,
                listener: Rc::new(move |cx| {
                    lvl_move.on_panel_move(PointerSample::from_event(cx.event()));
                }),
            }));
        }
        let mut cid = None;
        let mut close_hook = None;
        if let Some(c) = ctx.as_ref() {
            let s = c.open;
            let open_copy = CopyProp::from_derived(move || s.get());
            let c_close = c.clone();
            let on_close = Callback::new(move |()| c_close.set_open(false));
            mods.extend_list(overlay_modifiers(
                OverlayLayer::Popover,
                open_copy,
                CopyProp::from_static(true),
                CopyProp::from_static(true),
            ));
            cid = Some(c.content_id.clone());
            close_hook = Some((open_copy, on_close));
        }

        let mut node = Node::new()
            .test_id(move || tid_copy.get())
            .data_slot("menu-content")
            .aria(AriaProps::new().role(AriaRole::Menu))
            .class(move || class_copy.get())
            .with(mods);
        if let Some(id) = cid {
            node = node.debug_id(id);
        }
        if let Some((open_copy, on_close)) = close_hook {
            node = with_overlay_close(node, open_copy, on_close);
        }
        if nv_style_copy.is_reactive() || untrack(|| nv_style_copy.get().is_some()) {
            node = node.style(move || nv_style_copy.get().unwrap_or_default());
        }
        let rendered = children.call();
        let _ = level.kbd.focus_first();
        node.child(rendered)
    })
}

/// Actionable item inside [`Content`] (`role="menuitem"`). Automatically closes the menu on
/// selection unless `close_on_select: false`.
#[component]
pub fn Item(
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(default = true)] close_on_select: bool,
    #[prop(optional, strip_option, into)] on_select: Option<Callback<()>>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let ctx = try_use_context::<MenuContext>();
    let level = try_use_context::<MenuLevel>();
    let item_tid = untrack(|| test_id.get()).map(Cow::into_owned);
    let reg_id = use_instance_id("nv-menu-item", item_tid.as_deref());
    let dis_copy = disabled.into_copy();
    let on_press = Callback::new(move |()| {
        if untrack(|| dis_copy.try_with(|v| *v).unwrap_or(true)) {
            return;
        }
        if let Some(cb) = on_select {
            let _ = cb.try_call(());
        }
        if close_on_select && let Some(c) = ctx.as_ref() {
            c.set_open(false);
        }
    });

    let mut mods = ModifierList::new();
    if let Some(lvl) = level.clone() {
        let reg_id_c = reg_id.clone();
        lvl.kbd
            .register_item(reg_id.clone(), untrack(|| dis_copy.get()), false, on_press);
        let lvl_dis = lvl.clone();
        let reg_id_dis = reg_id.clone();
        nativeview_reactive::create_effect(move || {
            lvl_dis.kbd.set_item_disabled(&reg_id_dis, dis_copy.get());
        });
        let lvl_clean = lvl.clone();
        nativeview_reactive::on_cleanup(move || lvl_clean.kbd.unregister_item(&reg_id_c));
        let lvl_foc = lvl.clone();
        let reg_id_foc = reg_id.clone();
        mods.push(AnyModifier::new(TypedEventModifier::<Interaction> {
            event: InteractionEvent::Focus,
            listener: Rc::new(move |_| lvl_foc.kbd.set_active_id(&reg_id_foc)),
        }));
        let lvl_tab = lvl.clone();
        let reg_id_tab = reg_id.clone();
        mods.push(AnyModifier::new(nativeview_view::table_effect(
            Prop::Derived(Box::new(move || lvl_tab.kbd.tab_index_for(&reg_id_tab))),
            |tx, node, &ti| {
                tx.edit::<Interaction>(node).tab_index(Some(ti));
            },
        )));
        let lvl_enter = lvl.clone();
        let reg_id_enter = reg_id.clone();
        mods.push(AnyModifier::new(TypedEventModifier::<Interaction> {
            event: InteractionEvent::PointerEnter,
            listener: Rc::new(move |cx| {
                if untrack(|| dis_copy.try_with(|v| *v).unwrap_or(true)) {
                    return;
                }
                let h = PendingSubHover {
                    item_id: Some(reg_id_enter.clone()),
                    submenu_id: None,
                    open_sub: None,
                    is_disabled: Some(dis_copy),
                };
                #[cfg(feature = "overlays")]
                lvl_enter.on_item_enter(PointerSample::from_event(cx.event()), h);
                #[cfg(not(feature = "overlays"))]
                {
                    let _ = cx;
                    lvl_enter.commit(h);
                }
            }),
        }));
        #[cfg(feature = "overlays")]
        {
            let lvl_move = lvl.clone();
            mods.push(AnyModifier::new(TypedEventModifier::<Interaction> {
                event: InteractionEvent::PointerMove,
                listener: Rc::new(move |cx| {
                    lvl_move.on_panel_move(PointerSample::from_event(cx.event()));
                }),
            }));
            let reg_id_down = reg_id.clone();
            mods.push(AnyModifier::new(TypedEventModifier::<Interaction> {
                event: InteractionEvent::PointerDown,
                listener: Rc::new(move |cx| {
                    if untrack(|| dis_copy.try_with(|v| *v).unwrap_or(true)) {
                        return;
                    }
                    lvl.on_item_down(
                        cx.event().pointer_id(),
                        PendingSubHover {
                            item_id: Some(reg_id_down.clone()),
                            submenu_id: None,
                            open_sub: None,
                            is_disabled: Some(dis_copy),
                        },
                    );
                }),
            }));
        }
    }
    mods.extend_list(with);

    let activation = if level.is_some() {
        PressActivationKeys::None
    } else {
        PressActivationKeys::EnterAndSpace
    };
    Pressable::builder()
        .id(reg_id)
        .disabled(Prop::Derived(Box::new(move || dis_copy.get())))
        .role(AriaRole::MenuItem)
        .activation_keys(activation)
        .on_press(on_press)
        .test_id(test_id)
        .data_slot("menu-item")
        .class(class)
        .nv_style(nv_style)
        .with(mods)
        .children(children)
        .build()
}

/// Visual separator between menu item groups (`role="separator"`).
#[component]
pub fn Separator(
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    let nv_copy = nv_style.into_copy();
    let mut node = Node::new()
        .data_slot("menu-separator")
        .aria(AriaProps::new().role(AriaRole::Separator))
        .class(class)
        .with(with);
    if nv_copy.is_reactive() || untrack(|| nv_copy.get().is_some()) {
        node = node.style(move || nv_copy.get().unwrap_or_default());
    }
    node
}

#[cfg(test)]
mod tests;
