//! Cascading submenu primitives (`Sub`, `SubTrigger`, `SubContent`) and level-scoped
//! [`crate::hover_corridor::HoverCorridorController`] coordination for [`super`].

use std::borrow::Cow;
use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::{Dimension, InteractionEvent};
#[cfg(feature = "overlays")]
use nativeview_engine::LayoutRect;
#[cfg(feature = "overlays")]
use nativeview_reactive::ReadSignal;
use nativeview_reactive::{
    create_effect, provide_context, try_use_context, untrack, Callback, LocalSignal,
};
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::tables::{AriaHasPopup, AriaRole, AriaTriState, Interaction};
#[cfg(feature = "overlays")]
use nativeview_view::{use_node_rect, use_node_ref, NodeRef};
use nativeview_view::{
    component, AnyModifier, AnyView, AriaProps, ChildrenFn, ModifierList, Node, OptProp,
    OptTextProp, Prop, Show, TypedEventModifier, View,
};

#[cfg(feature = "overlays")]
use crate::hover_corridor::{
    layout_to_rect, CorridorConfig, CorridorDecision, HoverCorridorController, PointerSample,
};
use crate::id::use_instance_id;
#[cfg(feature = "overlays")]
use crate::positioning::Rect;
use crate::pressable::Pressable;

#[derive(Clone)]
pub(super) struct PendingSubHover {
    pub submenu_id: Option<String>,
    pub open_sub: Option<Callback<()>>,
}

#[derive(Clone)]
pub(super) struct MenuLevel {
    pub open_sub: LocalSignal<Option<String>>,
    #[cfg(feature = "overlays")]
    pub corridor: HoverCorridorController,
    #[cfg(feature = "overlays")]
    pub pending: Rc<RefCell<Option<PendingSubHover>>>,
    #[cfg(feature = "overlays")]
    pub active_sub_trigger_rect: Rc<RefCell<Option<ReadSignal<Option<LayoutRect>>>>>,
    #[cfg(feature = "overlays")]
    pub active_sub_content_rect: Rc<RefCell<Option<ReadSignal<Option<LayoutRect>>>>>,
    #[cfg(feature = "overlays")]
    pub active_sub_level: Rc<RefCell<Option<MenuLevel>>>,
}

impl MenuLevel {
    pub fn new() -> Self {
        Self {
            open_sub: LocalSignal::new(None),
            #[cfg(feature = "overlays")]
            corridor: HoverCorridorController::new(CorridorConfig::default()),
            #[cfg(feature = "overlays")]
            pending: Rc::new(RefCell::new(None)),
            #[cfg(feature = "overlays")]
            active_sub_trigger_rect: Rc::new(RefCell::new(None)),
            #[cfg(feature = "overlays")]
            active_sub_content_rect: Rc::new(RefCell::new(None)),
            #[cfg(feature = "overlays")]
            active_sub_level: Rc::new(RefCell::new(None)),
        }
    }

    pub fn commit(&self, hover: PendingSubHover) {
        if let Some(cb) = hover.open_sub {
            let _ = self.open_sub.try_set(hover.submenu_id);
            let _ = cb.try_call(());
        } else if untrack(|| self.open_sub.get()).is_some() {
            let _ = self.open_sub.try_set(None);
        }
    }

    #[cfg(feature = "overlays")]
    pub fn set_active_sub_geometry(
        &self,
        trig: ReadSignal<Option<LayoutRect>>,
        cont: ReadSignal<Option<LayoutRect>>,
        child: MenuLevel,
    ) {
        *self.active_sub_trigger_rect.borrow_mut() = Some(trig);
        *self.active_sub_content_rect.borrow_mut() = Some(cont);
        *self.active_sub_level.borrow_mut() = Some(child);
    }

    #[cfg(feature = "overlays")]
    fn rects(&self) -> (Option<Rect>, Option<Rect>, Vec<Rect>) {
        let trig = self
            .active_sub_trigger_rect
            .borrow()
            .and_then(|s| untrack(|| s.get()))
            .map(layout_to_rect);
        let cont = self
            .active_sub_content_rect
            .borrow()
            .and_then(|s| untrack(|| s.get()))
            .map(layout_to_rect);
        let mut desc = Vec::new();
        if let Some(child) = self.active_sub_level.borrow().clone() {
            child.collect_descendants(&mut desc, 0);
        }
        (trig, cont, desc)
    }

    #[cfg(feature = "overlays")]
    fn collect_descendants(&self, out: &mut Vec<Rect>, depth: usize) {
        if depth >= 8 || untrack(|| self.open_sub.get()).is_none() {
            return;
        }
        if let Some(r) = self
            .active_sub_content_rect
            .borrow()
            .and_then(|s| untrack(|| s.get()))
        {
            out.push(layout_to_rect(r));
        }
        if let Some(child) = self.active_sub_level.borrow().clone() {
            child.collect_descendants(out, depth + 1);
        }
    }

    #[cfg(feature = "overlays")]
    fn commit_pending_cb(&self) -> Callback<()> {
        let lvl = self.clone();
        Callback::new(move |()| {
            let h = lvl.pending.borrow_mut().take();
            if let Some(h) = h {
                lvl.commit(h);
            }
        })
    }

    #[cfg(feature = "overlays")]
    pub fn clear_corridor(&self) {
        self.corridor.cancel();
        self.pending.borrow_mut().take();
    }

    #[cfg(feature = "overlays")]
    pub fn arm_from_leave(&self, sample: PointerSample, sub_id: &str) {
        if untrack(|| self.open_sub.get()).as_deref() != Some(sub_id) {
            return;
        }
        let (trig, cont, _) = self.rects();
        let _ = self.corridor.arm(sample, trig, cont, self.commit_pending_cb());
    }

    #[cfg(feature = "overlays")]
    pub fn on_item_enter(&self, sample: PointerSample, hover: PendingSubHover) {
        if let Some(open_id) = untrack(|| self.open_sub.get())
            && hover.submenu_id.as_deref() == Some(open_id.as_str())
        {
            self.clear_corridor();
            return;
        }
        if self.corridor.is_active() {
            *self.pending.borrow_mut() = Some(hover);
            let (trig, cont, desc) = self.rects();
            match self
                .corridor
                .on_pointer_move(sample, trig, cont, &desc, self.commit_pending_cb())
            {
                CorridorDecision::Hold { .. } => {}
                CorridorDecision::InsideTarget => self.clear_corridor(),
                CorridorDecision::CommitNow | CorridorDecision::Inactive => {
                    if let Some(h) = self.pending.borrow_mut().take() {
                        self.commit(h);
                    }
                }
            }
            return;
        }
        self.commit(hover);
    }

    #[cfg(feature = "overlays")]
    pub fn on_panel_move(&self, sample: PointerSample) {
        if !self.corridor.is_active() {
            return;
        }
        let (trig, cont, desc) = self.rects();
        match self
            .corridor
            .on_pointer_move(sample, trig, cont, &desc, self.commit_pending_cb())
        {
            CorridorDecision::Hold { .. } | CorridorDecision::Inactive => {}
            CorridorDecision::InsideTarget => self.clear_corridor(),
            CorridorDecision::CommitNow => {
                if let Some(h) = self.pending.borrow_mut().take() {
                    self.commit(h);
                }
            }
        }
    }

    #[cfg(feature = "overlays")]
    pub fn on_item_down(&self, pointer_id: u32, hover: PendingSubHover) {
        if self.corridor.is_active() {
            let _ = self.corridor.on_pointer_down(pointer_id);
            self.pending.borrow_mut().take();
            self.commit(hover);
        }
    }
}

/// Provides a fresh submenu coordination level in the current reactive scope so custom styled
/// menus (e.g. `nativeview_ui::DropdownMenu`) can host [`Sub`] / [`SubTrigger`] / [`SubContent`]
/// with full [`crate::hover_corridor::HoverCorridor`] support.
pub fn provide_menu_level() {
    provide_context(MenuLevel::new());
}

#[derive(Clone)]
struct MenuSubContext {
    id: String,
    open: LocalSignal<bool>,
    level: MenuLevel,
    parent_level: Option<MenuLevel>,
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

    if let Some(parent) = parent_level.clone() {
        let watch_id = sub_id.clone();
        create_effect(move || {
            let active = parent.open_sub.get();
            if active.as_deref() != Some(watch_id.as_str()) && untrack(|| open.get()) {
                let _ = open.try_set(false);
            }
        });
    }

    let level = MenuLevel::new();
    #[cfg(feature = "overlays")]
    let trigger_ref = use_node_ref();
    #[cfg(feature = "overlays")]
    let trigger_rect = use_node_rect(trigger_ref);
    #[cfg(feature = "overlays")]
    let content_ref = use_node_ref();
    #[cfg(feature = "overlays")]
    let content_rect = use_node_rect(content_ref);

    provide_context(MenuSubContext {
        id: sub_id,
        open,
        level,
        parent_level,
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
        .data_slot("menu-sub")
        .style(TypedStyle::new().position_relative())
        .child(children)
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

    let open_cb = sub.as_ref().map(|s| {
        let s_open = s.open;
        #[cfg(feature = "overlays")]
        let p_geo = parent_level.clone();
        #[cfg(feature = "overlays")]
        let tr = s.trigger_rect;
        #[cfg(feature = "overlays")]
        let cr = s.content_rect;
        #[cfg(feature = "overlays")]
        let cl = s.level.clone();
        Callback::new(move |()| {
            #[cfg(feature = "overlays")]
            if let Some(p) = p_geo.as_ref() {
                p.set_active_sub_geometry(tr, cr, cl.clone());
            }
            let _ = s_open.try_set(true);
        })
    });

    let toggle_cb = sub.as_ref().map(|s| {
        let s_open = s.open;
        let p_lvl = parent_level.clone();
        let sid = s.id.clone();
        Callback::new(move |()| {
            if untrack(|| dis_copy.get()) {
                return;
            }
            let next = !untrack(|| s_open.get());
            let _ = s_open.try_set(next);
            if let Some(p) = p_lvl.as_ref() {
                let _ = p.open_sub.try_set(next.then(|| sid.clone()));
            }
        })
    });

    let mut mods = ModifierList::new();
    if let (Some(p), Some(s)) = (parent_level.clone(), sub.as_ref()) {
        let hover_enter = PendingSubHover {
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
            let p_leave = p.clone();
            let sid_leave = s.id.clone();
            mods.push(AnyModifier::new(TypedEventModifier::<Interaction> {
                event: InteractionEvent::PointerLeave,
                listener: Rc::new(move |cx| {
                    p_leave.arm_from_leave(PointerSample::from_event(cx.event()), &sid_leave);
                }),
            }));
            let p_move = p.clone();
            mods.push(AnyModifier::new(TypedEventModifier::<Interaction> {
                event: InteractionEvent::PointerMove,
                listener: Rc::new(move |cx| {
                    p_move.on_panel_move(PointerSample::from_event(cx.event()));
                }),
            }));
            let hover_down = PendingSubHover {
                submenu_id: Some(s.id.clone()),
                open_sub: open_cb,
            };
            mods.push(AnyModifier::new(TypedEventModifier::<Interaction> {
                event: InteractionEvent::PointerDown,
                listener: Rc::new(move |cx| {
                    if !untrack(|| dis_copy.get()) {
                        p.on_item_down(cx.event().pointer_id(), hover_down.clone());
                    }
                }),
            }));
        }
        let s_open_key = s.open;
        let sid_key = s.id.clone();
        let p_key = parent_level.clone();
        mods.push(AnyModifier::new(TypedEventModifier::<Interaction> {
            event: InteractionEvent::KeyDown,
            listener: Rc::new(move |cx| {
                if cx.event().key() == "ArrowRight" && !untrack(|| dis_copy.get()) {
                    cx.stop_propagation();
                    let _ = s_open_key.try_set(true);
                    if let Some(pl) = p_key.as_ref() {
                        let _ = pl.open_sub.try_set(Some(sid_key.clone()));
                    }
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
        .disabled(Prop::Derived(Box::new(move || dis_copy.get())))
        .role(AriaRole::MenuItem)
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
                        lvl_move.on_panel_move(PointerSample::from_event(cx.event()));
                    }),
                }));
            }
            let s_open_key = s.open;
            let p_key = s.parent_level.clone();
            let sid_key = s.id.clone();
            mods.push(AnyModifier::new(TypedEventModifier::<Interaction> {
                event: InteractionEvent::KeyDown,
                listener: Rc::new(move |cx| {
                    if cx.event().key() == "ArrowLeft" {
                        cx.stop_propagation();
                        let _ = s_open_key.try_set(false);
                        if let Some(pl) = p_key.as_ref()
                            && untrack(|| pl.open_sub.get()).as_deref() == Some(sid_key.as_str())
                        {
                            let _ = pl.open_sub.try_set(None);
                        }
                    }
                }),
            }));
        }
        let mut node = Node::new()
            .test_id(move || tid_copy.get())
            .data_slot("menu-sub-content")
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
        node.child(children.call())
    })
}
