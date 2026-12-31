//! Cascading submenu view components (`Sub`, `SubTrigger`, `SubContent`) for [`super`].

use std::borrow::Cow;
use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::InteractionEvent;
#[cfg(feature = "overlays")]
use nativeview_engine::LayoutRect;
#[cfg(feature = "overlays")]
use nativeview_reactive::ReadSignal;
use nativeview_reactive::{
    Callback, LocalSignal, create_effect, on_cleanup, provide_context, try_use_context, untrack,
};
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::tables::{
    AriaHasPopup, AriaRole, AriaTriState, Interaction,
};
use nativeview_view::{
    AnyModifier, AnyView, ChildrenFn, ModifierList, Node, OptProp, OptTextProp, Prop,
    Show, TypedEventModifier, View, component,
};
#[cfg(feature = "overlays")]
use nativeview_view::{NodeRef, use_node_rect, use_node_ref};

use super::sub::{MenuLevel, PendingSubHover};
use super::sub_kbd::ActiveChildSub;
use crate::focus::notify_focus_scope;
#[cfg(feature = "overlays")]
use crate::hover_corridor::PointerSample;
use crate::id::use_instance_id;
use super::panel;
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
                .try_with_untracked(|v| v.as_deref() == Some(clean_id.as_str()))
                .unwrap_or(false)
            {
                let _ = parent_clean.open_sub.try_set(None);
            }
        });
        create_effect(move || {
            let Ok(active) = parent.open_sub.try_with(Clone::clone) else {
                return;
            };
            let is_this = active.as_deref() == Some(watch_id.as_str());
            if !is_this && open.try_with_untracked(|v| *v).unwrap_or(false) {
                let was_mounted = child_lvl.kbd.is_mounted();
                parent.kbd.clear_active_child_if(&watch_id);
                if active.is_some() && was_mounted {
                    parent.kbd.expect_focus_return(open);
                }
                let _ = open.try_set(false);
            } else if is_this {
                if open.try_with_untracked(|v| !*v).unwrap_or(false) {
                    let _ = open.try_set(true);
                }
                let parent_trigger_id = trig_slot.borrow().clone();
                parent.kbd.set_active_child(Some(ActiveChildSub {
                    id: watch_id.clone(),
                    open,
                    level: child_lvl.clone(),
                    parent_trigger_id,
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

/// Synchronously opens or enters a submenu, preempting parent hover corridors, closing any
/// different sibling submenu on the parent level, closing stale grandchildren, and focusing the
/// first enabled child row when already open or explicitly entered via keyboard.
fn open_submenu_now(
    s_open: LocalSignal<bool>,
    s_lvl: &MenuLevel,
    p_lvl: Option<&MenuLevel>,
    sid: &str,
    trig_id: &str,
    #[cfg(feature = "overlays")] rects: (ReadSignal<Option<LayoutRect>>, ReadSignal<Option<LayoutRect>>),
    force_focus: bool,
) {
    let already_open = s_open.try_with_untracked(|v| *v).unwrap_or(false);
    s_lvl.kbd.close_active_child();
    if let Some(p) = p_lvl {
        #[cfg(feature = "overlays")]
        p.clear_corridor();
        p.kbd.preempt_hover_ancestry();
        p.kbd.activate_child(ActiveChildSub {
            id: sid.to_owned(),
            open: s_open,
            level: s_lvl.clone(),
            parent_trigger_id: Some(trig_id.to_owned()),
        });
    }
    #[cfg(feature = "overlays")]
    if let Some(p) = p_lvl {
        p.set_active_sub_geometry(sid.to_owned(), rects.0, rects.1, s_lvl.clone());
    }
    let _ = s_open.try_set(true);
    if let Some(p) = p_lvl {
        let _ = p.open_sub.try_set(Some(sid.to_owned()));
    }
    if (already_open || force_focus) && s_lvl.kbd.focus_first().is_none() {
        notify_focus_scope(&format!("{sid}-content"));
    }
}

/// Opens the submenu on hover, a held drag, a press, or the arrow toward the submenu.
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
        let (s_open, s_lvl, p_lvl, sid, trig_id) = (
            s.open,
            s.level.clone(),
            parent_level.clone(),
            s.id.clone(),
            trig_focus_id.clone(),
        );
        #[cfg(feature = "overlays")]
        let (tr, cr) = (s.trigger_rect, s.content_rect);
        Callback::new(move |()| {
            if untrack(|| dis_copy.try_with(|v| *v).unwrap_or(true)) {
                return;
            }
            open_submenu_now(
                s_open,
                &s_lvl,
                p_lvl.as_ref(),
                &sid,
                &trig_id,
                #[cfg(feature = "overlays")]
                (tr, cr),
                false,
            );
        })
    });
    let mut mods = ModifierList::new();
    if let (Some(p), Some(cb), Some(s)) = (parent_level.clone(), open_cb, sub.as_ref()) {
        let open = s.open;
        let reg_id = trig_focus_id.clone();
        p.kbd
            .register_item(reg_id.clone(), untrack(|| dis_copy.get()), true, cb);
        let (p_dis, p_foc, p_tab) = (p.clone(), p.clone(), p.clone());
        let (reg_dis, reg_foc, reg_tab) = (reg_id.clone(), reg_id.clone(), reg_id.clone());
        create_effect(move || p_dis.kbd.set_item_disabled(&reg_dis, dis_copy.get()));
        on_cleanup(move || p.kbd.unregister_item(&reg_id));
        mods.push(AnyModifier::new(TypedEventModifier::<Interaction> {
            event: InteractionEvent::Focus,
            listener: Rc::new(move |_| p_foc.kbd.focus_trigger(open, &reg_foc)),
        }));
        mods.push(AnyModifier::new(nativeview_view::table_effect(
            Prop::Derived(Box::new(move || p_tab.kbd.tab_index_for(&reg_tab))),
            |tx, node, &ti| {
                tx.edit::<Interaction>(node).tab_index(Some(ti));
            },
        )));
    }
    if let (Some(p), Some(s)) = (parent_level.clone(), sub.as_ref()) {
        let hover_enter = PendingSubHover {
            item_id: Some(trig_focus_id.clone()),
            submenu_id: Some(s.id.clone()),
            open_sub: open_cb,
            is_disabled: Some(dis_copy),
        };
        let p_enter = p.clone();
        mods.push(AnyModifier::new(TypedEventModifier::<Interaction> {
            event: InteractionEvent::PointerEnter,
            listener: Rc::new(move |cx| {
                if !panel::opens_on_enter(cx.event())
                    || untrack(|| dis_copy.try_with(|v| *v).unwrap_or(true))
                {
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
                item_id: Some(trig_focus_id.clone()),
                submenu_id: Some(s.id.clone()),
                open_sub: open_cb,
                is_disabled: Some(dis_copy),
            };
            mods.push(AnyModifier::new(TypedEventModifier::<Interaction> {
                event: InteractionEvent::PointerDown,
                listener: Rc::new(move |cx| {
                    if panel::is_hover_pointer(cx.event().pointer_type())
                        && !untrack(|| dis_copy.try_with(|v| *v).unwrap_or(true))
                    {
                        p.on_item_down(cx.event().pointer_id(), hover_down.clone());
                    }
                }),
            }));
        }
        let (s_open_key, cl_key, sid_key, p_key, trig_key) = (
            s.open,
            s.level.clone(),
            s.id.clone(),
            parent_level.clone(),
            trig_focus_id.clone(),
        );
        #[cfg(feature = "overlays")]
        let (tr_key, cr_key) = (s.trigger_rect, s.content_rect);
        mods.push(AnyModifier::new(TypedEventModifier::<Interaction> {
            event: InteractionEvent::KeyDown,
            listener: Rc::new(move |cx| {
                let ev = cx.event();
                if ev.is_composing() || ev.meta() || ev.ctrl() || ev.alt() {
                    return;
                }
                let key = ev.key();
                let (open_key, _) = panel::submenu_arrow_keys(untrack(panel::is_rtl_locale));
                let is_open_key = key == open_key;
                if is_open_key || matches!(key, "Enter" | " " | "Space") {
                    let repeat = ev.repeat();
                    let shift = ev.shift();
                    let allowed = is_open_key || key == "Enter" || !shift;
                    cx.prevent_default();
                    cx.stop_propagation();
                    if allowed
                        && !repeat
                        && !untrack(|| dis_copy.try_with(|v| *v).unwrap_or(true))
                    {
                        open_submenu_now(
                            s_open_key,
                            &cl_key,
                            p_key.as_ref(),
                            &sid_key,
                            &trig_key,
                            #[cfg(feature = "overlays")]
                            (tr_key, cr_key),
                            true,
                        );
                    }
                }
            }),
        }));
    }
    #[cfg(feature = "web-html")]
    if let Some(s) = &sub {
        panel::invoker(&mut mods, &s.id);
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
    if let Some(cb) = open_cb {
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
            s.level.kbd.set_mounted(true);
            if let Some(p) = s.parent_level.as_ref() {
                p.kbd.set_active_child(Some(ActiveChildSub {
                    id: s.id.clone(),
                    open: s.open,
                    level: s.level.clone(),
                    parent_trigger_id: trig_restore.clone(),
                }));
                let (p_clean, sid_clean, s_open_clean, s_lvl_clean) =
                    (p.clone(), s.id.clone(), s.open, s.level.clone());
                on_cleanup(move || {
                    on_sub_content_cleanup(&p_clean, &sid_clean, s_open_clean, &s_lvl_clean);
                });
            } else {
                let s_lvl_clean = s.level.clone();
                on_cleanup(move || s_lvl_clean.kbd.set_mounted(false));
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
                        untrack(panel::is_rtl_locale),
                    ) {
                        cx.prevent_default();
                        cx.stop_propagation();
                    }
                }),
            }));
        }
        let mut node = Node::new()
            .test_id(move || tid_copy.get())
            .data_slot("menu-sub-content")
            .class(move || class_copy.get())
            .style(move || nv_copy.get().unwrap_or_default())
            .with(mods);
        if let Some(s) = sub.as_ref() {
            let open = s.open;
            let parent = s.parent_level.clone();
            node = panel::submenu(
                node,
                &s.id,
                s.trigger_id.borrow().clone().unwrap_or_default(),
                open,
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

fn on_sub_content_cleanup(
    parent: &MenuLevel,
    sub_id: &str,
    sub_open: LocalSignal<bool>,
    sub_level: &MenuLevel,
) {
    sub_level.kbd.set_mounted(false);
    parent.kbd.clear_active_child_if(sub_id);
    let another_open = parent.kbd.has_other_active_child_id(sub_id)
        || parent
            .open_sub
            .try_with_untracked(|v| v.as_deref().is_some_and(|id| id != sub_id))
            .unwrap_or(false);
    if another_open {
        parent.kbd.expect_focus_return(sub_open);
    }
}

#[cfg(test)]
#[path = "cascade_tests.rs"]
mod tests;
