//! Cascading submenu view components (`Sub`, `SubTrigger`, `SubContent`) for [`super`].

use std::borrow::Cow;
#[cfg(feature = "overlays")]
use std::cell::Cell;
use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::InteractionEvent;
#[cfg(feature = "overlays")]
use nativeview_engine::LayoutRect;
#[cfg(feature = "overlays")]
use nativeview_reactive::ReadSignal;
use nativeview_reactive::{
    Callback, CopyProp, LocalSignal, create_effect, on_cleanup, provide_context, try_use_context, untrack,
};
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::tables::{
    AriaHasPopup, AriaRole, AriaTriState, Interaction, Overlay, OverlayFlags, OverlayLayer,
    OverlayPlacement,
};
use nativeview_view::{
    AnyModifier, AnyView, AriaProps, ChildrenFn, ModifierList, Node, OptProp, OptTextProp, Prop,
    Show, TypedEventModifier, View, component,
};
#[cfg(feature = "overlays")]
use nativeview_view::{NodeRef, use_node_rect, use_node_ref};

use super::sub::{MenuLevel, PendingSubHover, is_rtl_locale};
use super::sub_kbd::ActiveChildSub;
use crate::focus::notify_focus_scope;
#[cfg(feature = "overlays")]
use crate::hover_corridor::PointerSample;
use crate::id::use_instance_id;
use crate::overlay::with_overlay_close;
use crate::pressable::{PressActivationKeys, Pressable};

#[derive(Clone)]
struct MenuSubContext {
    id: String,
    open: LocalSignal<bool>,
    level: MenuLevel,
    parent_level: Option<MenuLevel>,
    trigger_id: Rc<RefCell<Option<String>>>,
    #[cfg(feature = "overlays")]
    trigger_ref: NodeRef,
    #[cfg(feature = "overlays")]
    trigger_rect: ReadSignal<Option<LayoutRect>>,
    #[cfg(feature = "overlays")]
    content_ref: NodeRef,
    #[cfg(feature = "overlays")]
    content_rect: ReadSignal<Option<LayoutRect>>,
}

/// Nested cascading submenu container (`menu::{Sub, SubTrigger, SubContent}`).
#[component]
pub fn Sub(#[prop(default)] id: OptTextProp, children: AnyView) -> impl View {
    let parent_level = try_use_context::<MenuLevel>();
    let explicit_id = untrack(|| id.get()).map(Cow::into_owned);
    let sub_id = use_instance_id("nv-menu-sub", explicit_id.as_deref());
    let open = LocalSignal::new(false);
    let trigger_id = Rc::new(RefCell::new(None));
    let level = MenuLevel::with_parent(parent_level.as_ref());

    if let Some(parent) = parent_level.clone() {
        let watch_id = sub_id.clone();
        let child_lvl = level.clone();
        let trig_slot = Rc::clone(&trigger_id);
        let parent_clean = parent.clone();
        let clean_id = sub_id.clone();
        on_cleanup(move || {
            #[cfg(feature = "overlays")]
            parent_clean.clear_sub_geometry_if(&clean_id);
            parent_clean.kbd.clear_active_child_if(&clean_id);
            if parent_clean
                .open_sub
                .try_with(|v| v.as_deref() == Some(clean_id.as_str()))
                .unwrap_or(false)
            {
                let _ = parent_clean.open_sub.try_set(None);
            }
        });
        create_effect(move || {
            let active = parent.open_sub.get();
            let is_this = active.as_deref() == Some(watch_id.as_str());
            if !is_this && untrack(|| open.get()) {
                let _ = open.try_set(false);
                parent.kbd.clear_active_child_if(&watch_id);
            } else if is_this {
                if !untrack(|| open.get()) {
                    let _ = open.try_set(true);
                }
                parent.kbd.set_active_child(Some(ActiveChildSub {
                    id: watch_id.clone(),
                    open,
                    level: child_lvl.clone(),
                    parent_trigger_id: trig_slot.borrow().clone(),
                }));
            }
        });
    }

    #[cfg(feature = "overlays")]
    let (trigger_ref, content_ref) = (use_node_ref(), use_node_ref());
    #[cfg(feature = "overlays")]
    let (trigger_rect, content_rect) = (use_node_rect(trigger_ref), use_node_rect(content_ref));
    provide_context(MenuSubContext {
        id: sub_id,
        open,
        level,
        parent_level,
        trigger_id,
        #[cfg(feature = "overlays")]
        trigger_ref,
        #[cfg(feature = "overlays")]
        trigger_rect,
        #[cfg(feature = "overlays")]
        content_ref,
        #[cfg(feature = "overlays")]
        content_rect,
    });

    Node::new().data_slot("menu-sub").child(children)
}

/// Trigger opening/toggling the enclosing [`Sub`] submenu on hover, press, or `ArrowRight`.
#[component]
pub fn SubTrigger(
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let parent_level = try_use_context::<MenuLevel>();
    let sub = try_use_context::<MenuSubContext>();
    let dis_copy = disabled.into_copy();
    let tid_resolved = untrack(|| test_id.get()).map(Cow::into_owned);
    let trig_focus_id = tid_resolved.unwrap_or_else(|| {
        sub.as_ref().map_or_else(
            || "nv-menu-sub-trigger".to_owned(),
            |s| format!("{}-trigger", s.id),
        )
    });
    if let Some(s) = sub.as_ref() {
        *s.trigger_id.borrow_mut() = Some(trig_focus_id.clone());
    }

    let open_cb = sub.as_ref().map(|s| {
        let (s_open, p_lvl, sid) = (s.open, parent_level.clone(), s.id.clone());
        #[cfg(feature = "overlays")]
        let (tr, cr, cl) = (s.trigger_rect, s.content_rect, s.level.clone());
        Callback::new(move |()| {
            if untrack(|| dis_copy.get()) {
                return;
            }
            #[cfg(feature = "overlays")]
            if let Some(p) = p_lvl.as_ref() {
                p.set_active_sub_geometry(sid.clone(), tr, cr, cl.clone());
            }
            let _ = s_open.try_set(true);
            if let Some(p) = p_lvl.as_ref() {
                let _ = p.open_sub.try_set(Some(sid.clone()));
            }
        })
    });
    let mut mods = ModifierList::new();
    if let (Some(p), Some(cb)) = (parent_level.clone(), open_cb) {
        let reg_id = trig_focus_id.clone();
        p.kbd
            .register_item(reg_id.clone(), untrack(|| dis_copy.get()), true, cb);
        let (p_dis, p_foc, p_tab) = (p.clone(), p.clone(), p.clone());
        let (reg_dis, reg_foc, reg_tab) = (reg_id.clone(), reg_id.clone(), reg_id.clone());
        create_effect(move || p_dis.kbd.set_item_disabled(&reg_dis, dis_copy.get()));
        on_cleanup(move || p.kbd.unregister_item(&reg_id));
        mods.push(AnyModifier::new(TypedEventModifier::<Interaction> {
            event: InteractionEvent::Focus,
            listener: Rc::new(move |_| p_foc.kbd.set_active_id(&reg_foc)),
        }));
        mods.push(AnyModifier::new(nativeview_view::table_effect(
            Prop::Derived(Box::new(move || p_tab.kbd.tab_index_for(&reg_tab))),
            |tx, node, &ti| {
                tx.edit::<Interaction>(node).tab_index(Some(ti));
            },
        )));
    }
    #[cfg(feature = "overlays")]
    let opened_on_down = Rc::new(Cell::new(false));
    let toggle_cb = sub.as_ref().map(|s| {
        let (s_open, p_lvl, sid) = (s.open, parent_level.clone(), s.id.clone());
        #[cfg(feature = "overlays")]
        let (flag, tr, cr, cl) = (
            Rc::clone(&opened_on_down),
            s.trigger_rect,
            s.content_rect,
            s.level.clone(),
        );
        Callback::new(move |()| {
            #[cfg(feature = "overlays")]
            if flag.replace(false) {
                return;
            }
            if untrack(|| dis_copy.get()) {
                return;
            }
            let next = !untrack(|| s_open.get());
            #[cfg(feature = "overlays")]
            if next && let Some(p) = p_lvl.as_ref() {
                p.set_active_sub_geometry(sid.clone(), tr, cr, cl.clone());
            }
            let _ = s_open.try_set(next);
            if let Some(p) = p_lvl.as_ref() {
                let _ = p.open_sub.try_set(next.then(|| sid.clone()));
            }
        })
    });
    if let (Some(p), Some(s)) = (parent_level.clone(), sub.as_ref()) {
        let hover_enter = PendingSubHover {
            #[cfg(feature = "overlays")]
            submenu_id: Some(s.id.clone()),
            open_sub: open_cb,
        };
        let p_enter = p.clone();
        mods.push(AnyModifier::new(TypedEventModifier::<Interaction> {
            event: InteractionEvent::PointerEnter,
            listener: Rc::new(move |cx| {
                if untrack(|| dis_copy.get()) {
                    return;
                }
                #[cfg(feature = "overlays")]
                p_enter.on_item_enter(PointerSample::from_event(cx.event()), hover_enter.clone());
                #[cfg(not(feature = "overlays"))]
                {
                    let _ = cx;
                    p_enter.commit(hover_enter.clone());
                }
            }),
        }));
        #[cfg(feature = "overlays")]
        {
            let (p_leave, sid_leave, p_move) = (p.clone(), s.id.clone(), p.clone());
            mods.push(AnyModifier::new(TypedEventModifier::<Interaction> {
                event: InteractionEvent::PointerLeave,
                listener: Rc::new(move |cx| {
                    p_leave.arm_from_leave(PointerSample::from_event(cx.event()), &sid_leave)
                }),
            }));
            mods.push(AnyModifier::new(TypedEventModifier::<Interaction> {
                event: InteractionEvent::PointerMove,
                listener: Rc::new(move |cx| {
                    p_move.on_panel_move(PointerSample::from_event(cx.event()))
                }),
            }));
            let hover_down = PendingSubHover {
                submenu_id: Some(s.id.clone()),
                open_sub: open_cb,
            };
            let flag_down = Rc::clone(&opened_on_down);
            mods.push(AnyModifier::new(TypedEventModifier::<Interaction> {
                event: InteractionEvent::PointerDown,
                listener: Rc::new(move |cx| {
                    if !untrack(|| dis_copy.get())
                        && p.on_item_down(cx.event().pointer_id(), hover_down.clone())
                    {
                        flag_down.set(true);
                    }
                }),
            }));
        }
        let s_open_key = s.open;
        let sid_key = s.id.clone();
        let p_key = parent_level.clone();
        #[cfg(feature = "overlays")]
        let (tr_key, cr_key, cl_key) = (s.trigger_rect, s.content_rect, s.level.clone());
        mods.push(AnyModifier::new(TypedEventModifier::<Interaction> {
            event: InteractionEvent::KeyDown,
            listener: Rc::new(move |cx| {
                let ev = cx.event();
                if ev.is_composing() || ev.meta() || ev.ctrl() || ev.alt() {
                    return;
                }
                let open_key = if untrack(is_rtl_locale) {
                    "ArrowLeft"
                } else {
                    "ArrowRight"
                };
                if ev.key() == open_key && !untrack(|| dis_copy.get()) {
                    if let Some(pl) = p_key.as_ref() {
                        pl.kbd.preempt_hover_ancestry();
                    }
                    cx.stop_propagation();
                    #[cfg(feature = "overlays")]
                    if let Some(pl) = p_key.as_ref() {
                        pl.set_active_sub_geometry(sid_key.clone(), tr_key, cr_key, cl_key.clone());
                    }
                    let _ = s_open_key.try_set(true);
                    if let Some(pl) = p_key.as_ref() {
                        let _ = pl.open_sub.try_set(Some(sid_key.clone()));
                    }
                    notify_focus_scope(&format!("{sid_key}-content"));
                }
            }),
        }));
    }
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
    let mut b = Pressable::builder()
        .id(trig_focus_id)
        .disabled(Prop::Derived(Box::new(move || dis_copy.get())))
        .role(AriaRole::MenuItem)
        .activation_keys(PressActivationKeys::None)
        .aria_haspopup(AriaHasPopup::Menu)
        .test_id(test_id)
        .data_slot("menu-sub-trigger")
        .class(class)
        .nv_style(nv_style)
        .with(mods)
        .children(children);
    if let Some(exp) = expanded {
        b = b.aria_expanded(exp);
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

/// Floating content panel for an open [`Sub`] submenu (`role="menu"`).
#[component]
pub fn SubContent(
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    children: ChildrenFn,
) -> impl View {
    let sub = try_use_context::<MenuSubContext>();
    let tid_copy = test_id.into_copy();
    let class_copy = class.into_copy();
    let nv_copy = nv_style.into_copy();
    let is_open = Prop::Derived(Box::new({
        let sub = sub.clone();
        move || sub.as_ref().is_some_and(|s| s.open.get())
    }));

    Show::new(is_open, move || {
        let mut mods = ModifierList::new();
        if let Some(s) = sub.as_ref() {
            provide_context(s.level.clone());
            #[cfg(feature = "overlays")]
            {
                if let Some(parent) = s.parent_level.clone() {
                    mods.push(AnyModifier::new(TypedEventModifier::<Interaction> {
                        event: InteractionEvent::PointerEnter,
                        listener: Rc::new(move |_| parent.clear_corridor()),
                    }));
                }
                let lvl_move = s.level.clone();
                mods.push(AnyModifier::new(TypedEventModifier::<Interaction> {
                    event: InteractionEvent::PointerMove,
                    listener: Rc::new(move |cx| {
                        lvl_move.on_panel_move(PointerSample::from_event(cx.event()))
                    }),
                }));
            }
            let (s_open_key, s_lvl_key, p_key, sid_key) = (
                s.open,
                s.level.clone(),
                s.parent_level.clone(),
                s.id.clone(),
            );
            let trig_restore = s.trigger_id.borrow().clone();
            if let Some(p) = s.parent_level.as_ref() {
                p.kbd.set_active_child(Some(ActiveChildSub {
                    id: s.id.clone(),
                    open: s.open,
                    level: s.level.clone(),
                    parent_trigger_id: trig_restore.clone(),
                }));
                let (p_clean, sid_clean) = (p.clone(), s.id.clone());
                on_cleanup(move || p_clean.kbd.clear_active_child_if(&sid_clean));
            }
            mods.push(AnyModifier::new(TypedEventModifier::<Interaction> {
                event: InteractionEvent::KeyDown,
                listener: Rc::new(move |cx| {
                    let ev = cx.event();
                    if ev.is_composing() || ev.meta() || ev.ctrl() || ev.alt() {
                        return;
                    }
                    if s_lvl_key.kbd.dispatch_sub_content_key(
                        s_open_key,
                        p_key.as_ref(),
                        &sid_key,
                        trig_restore.as_deref(),
                        ev.key(),
                        ev.repeat(),
                        ev.shift(),
                        untrack(is_rtl_locale),
                    ) {
                        cx.stop_propagation();
                    }
                }),
            }));
        }
        let mut node = Node::new()
            .test_id(move || tid_copy.get())
            .data_slot("menu-sub-content")
            .aria(AriaProps::new().role(AriaRole::Menu))
            .with(nativeview_view::table_fn(|tx, n| {
                tx.edit::<Interaction>(n)
                    .focusable(true)
                    .tab_index(Some(-1i16))
                    .roving_focus_group(true);
            }))
            .class(move || class_copy.get())
            .style(move || nv_copy.get().unwrap_or_default())
            .with(mods);
        if let Some(s) = sub.as_ref() {
            // Keep the content in the menu's event/focus tree, but give each level its own
            // top-layer root. The live trigger rect already includes ancestor scroll and motion.
            let anchor = s.trigger_id.borrow().clone().unwrap_or_default();
            node = node.debug_id(format!("{}-content", s.id))
                .with(nativeview_view::table_effect(
                    Prop::Derived(Box::new(is_rtl_locale)),
                    move |tx, node, &rtl| {
                        tx.edit::<Overlay>(node)
                            .layer(OverlayLayer::Menu)
                            .anchor_id(&anchor)
                            .return_focus_id(&anchor)
                            .placement(if rtl { OverlayPlacement::LeftStart } else { OverlayPlacement::RightStart })
                            .options(OverlayFlags::OPEN | OverlayFlags::FLIP | OverlayFlags::SHIFT
                                | OverlayFlags::LIGHT_DISMISS | OverlayFlags::CLOSE_ON_ESCAPE);
                        #[cfg(feature = "web-html")]
                        {
                            use nativeview_web_html::{HtmlSemantics, PopoverMode};
                            tx.edit::<HtmlSemantics>(node).popover(Some(PopoverMode::Auto)).data_nv_open(true);
                        }
                    },
                ));
            let open = s.open;
            let parent = s.parent_level.clone();
            node = with_overlay_close(
                node,
                CopyProp::from_derived(move || open.get()),
                Callback::new(move |()| {
                    if let Some(level) = &parent {
                        level.kbd.close_active_child();
                    } else {
                        let _ = open.try_set(false);
                    }
                }),
            );
            #[cfg(feature = "overlays")]
            {
                node = node.node_ref(s.content_ref);
            }
        }
        // Build keyed children before choosing the first enabled item.
        let rendered = children.call();
        if let Some(s) = sub.as_ref()
            && s.level.kbd.focus_first().is_none()
        {
            notify_focus_scope(&format!("{}-content", s.id));
        }
        node.child(rendered)
    })
}
