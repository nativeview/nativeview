//! Cascading submenu primitives (`Sub`, `SubTrigger`, `SubContent`) and level-scoped
//! [`crate::hover_corridor::HoverCorridorController`] coordination for [`super`].

#[cfg(feature = "overlays")]
use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::{InteractionEvent, NodeId};
use nativeview_engine::is_subtree_disabled;
#[cfg(feature = "overlays")]
use nativeview_engine::LayoutRect;
#[cfg(feature = "overlays")]
use nativeview_reactive::ReadSignal;
use nativeview_reactive::{Callback, CopyProp, LocalSignal, provide_context, try_use_context, untrack};
use nativeview_store::NodeStore;
use nativeview_tables::tables::{DebugId, Interaction};
use nativeview_view::{AnyModifier, ModifierList, TypedEventModifier};

use super::sub_kbd::MenuLevelKbd;
#[cfg(feature = "overlays")]
use crate::hover_corridor::{
    CorridorConfig, HoverCorridorController, PointerSample,
};
#[cfg(feature = "overlays")]
use super::hover::Branch;

#[derive(Clone)]
pub(super) struct PendingSubHover {
    pub item_id: Option<String>,
    pub submenu_id: Option<String>,
    pub open_sub: Option<Callback<()>>,
    pub is_disabled: Option<CopyProp<bool>>,
}

impl PendingSubHover {
    fn is_inactive(&self, kbd: &MenuLevelKbd) -> bool {
        self.is_disabled
            .is_some_and(|d| untrack(|| d.try_with(|v| *v).unwrap_or(true)))
            || self
                .item_id
                .as_deref()
                .is_some_and(|id| kbd.is_item_disabled(id))
    }
}

fn leaf_node_item_id(store: &NodeStore, node: NodeId) -> Option<String> {
    let dbg = store.try_row::<DebugId>(node)?;
    if !dbg.id().is_empty() {
        Some(dbg.id().to_owned())
    } else if !dbg.test_id().is_empty() {
        Some(dbg.test_id().to_owned())
    } else {
        None
    }
}

#[derive(Clone)]
pub(super) struct MenuLevel {
    pub open_sub: LocalSignal<Option<String>>,
    pub kbd: MenuLevelKbd,
    #[cfg(feature = "overlays")]
    pub corridor: HoverCorridorController,
    #[cfg(feature = "overlays")]
    pub pending: Rc<RefCell<Option<PendingSubHover>>>,
    #[cfg(feature = "overlays")]
    pub commit_pending: Callback<()>,
    #[cfg(feature = "overlays")]
    pub branch: Branch,
}

impl MenuLevel {
    pub fn new() -> Self {
        Self::with_parent(None)
    }
    pub fn with_parent(parent: Option<&MenuLevel>) -> Self {
        let open_sub = LocalSignal::new(None);
        #[cfg(feature = "overlays")]
        let corridor = HoverCorridorController::new(CorridorConfig::default());
        #[cfg(feature = "overlays")]
        let pending: Rc<RefCell<Option<PendingSubHover>>> = Rc::new(RefCell::new(None));
        #[cfg(feature = "overlays")]
        let cancel_hover = {
            let (cor_c, pend_c) = (corridor, Rc::clone(&pending));
            Some(Callback::new(move |()| {
                cor_c.cancel();
                pend_c.borrow_mut().take();
            }))
        };
        #[cfg(feature = "overlays")]
        let evict_pending = {
            let pend_c = Rc::clone(&pending);
            Some(Callback::new(move |id: String| {
                let mut slot = pend_c.borrow_mut();
                if slot.as_ref().and_then(|h| h.item_id.as_deref()) == Some(id.as_str()) {
                    slot.take();
                }
            }))
        };
        #[cfg(not(feature = "overlays"))]
        let (cancel_hover, evict_pending) = (None, None);
        let parent_preempt = parent.map(|p| {
            let pk = p.kbd.clone();
            Callback::new(move |()| pk.preempt_hover_ancestry())
        });
        let kbd = MenuLevelKbd::new(open_sub, cancel_hover, evict_pending, parent_preempt);
        #[cfg(feature = "overlays")]
        let commit_pending = {
            let pending_cb = Rc::clone(&pending);
            let kbd_cb = kbd.clone();
            Callback::new(move |()| {
                let next = pending_cb.borrow_mut().take();
                if let Some(h) = next {
                    if h.is_inactive(&kbd_cb) {
                        return;
                    }
                    if let Some(cb) = h.open_sub {
                        let _ = cb.try_call(());
                    } else {
                        kbd_cb.close_active_child();
                        if open_sub.try_with_untracked(Option::is_some).unwrap_or(false) {
                            let _ = open_sub.try_set(None);
                        }
                    }
                }
            })
        };
        Self {
            open_sub,
            kbd,
            #[cfg(feature = "overlays")]
            corridor,
            #[cfg(feature = "overlays")]
            pending,
            #[cfg(feature = "overlays")]
            commit_pending,
            #[cfg(feature = "overlays")]
            branch: Branch::default(),
        }
    }

    pub fn commit(&self, hover: PendingSubHover) {
        if hover.is_inactive(&self.kbd) {
            return;
        }
        if let Some(ref sid) = hover.submenu_id
            && self
                .open_sub
                .try_with_untracked(|id| id.as_deref() == Some(sid.as_str()))
                .unwrap_or(false)
        {
            #[cfg(feature = "overlays")]
            self.clear_corridor();
            self.kbd.close_active_child_descendants(sid);
            return;
        }
        if let Some(cb) = hover.open_sub {
            let _ = cb.try_call(());
        } else {
            self.kbd.close_active_child();
            if self.open_sub.try_with_untracked(Option::is_some).unwrap_or(false) {
                let _ = self.open_sub.try_set(None);
            }
        }
    }

    #[cfg(feature = "overlays")]
    pub fn set_active_sub_geometry(
        &self,
        sub_id: String,
        trig: ReadSignal<Option<LayoutRect>>,
        cont: ReadSignal<Option<LayoutRect>>,
        child: MenuLevel,
    ) {
        self.branch.attach(sub_id, trig, cont, &child.branch);
    }

    #[cfg(feature = "overlays")]
    pub fn clear_sub_geometry_if(&self, sub_id: &str) {
        // A pending sibling may be removed while a different panel stays open.
        {
            let mut pending = self.pending.borrow_mut();
            if pending.as_ref().and_then(|h| h.submenu_id.as_deref()) == Some(sub_id) {
                pending.take();
            }
        }
        if self.branch.detach(sub_id) {
            self.clear_corridor();
        }
    }

    #[cfg(feature = "overlays")]
    pub fn clear_corridor(&self) {
        self.corridor.cancel();
        self.pending.borrow_mut().take();
    }

    #[cfg(feature = "overlays")]
    pub fn arm_from_leave(&self, sample: PointerSample, sub_id: &str) {
        self.branch.arm(self.corridor, self.open_sub, sub_id, sample, self.commit_pending);
    }

    #[cfg(feature = "overlays")]
    pub fn on_item_enter(&self, sample: PointerSample, hover: PendingSubHover) {
        if hover.is_inactive(&self.kbd) {
            return;
        }
        if hover.submenu_id.as_ref().is_some_and(|sid| {
            self.open_sub
                .try_with_untracked(|id| id.as_deref() == Some(sid.as_str()))
                .unwrap_or(false)
        }) {
            self.commit(hover);
            return;
        }
        if !self.corridor.is_active() {
            self.commit(hover);
            return;
        }
        *self.pending.borrow_mut() = Some(hover);
        self.on_panel_move(sample);
    }

    #[cfg(feature = "overlays")]
    pub fn on_panel_move(&self, sample: PointerSample) {
        if self.corridor.is_active() {
            self.branch.motion(self.corridor, sample, &self.pending, self.commit_pending);
        }
    }

    #[cfg(feature = "overlays")]
    pub fn on_item_down(&self, pointer_id: u32, hover: PendingSubHover) {
        if hover.is_inactive(&self.kbd) || !self.corridor.is_active() {
            return;
        }
        let _ = self.corridor.on_pointer_down(pointer_id);
        self.pending.borrow_mut().take();
        self.commit(hover);
    }

    #[cfg(feature = "overlays")]
    pub fn on_key_preempt(&self) {
        self.kbd.preempt_hover_ancestry();
    }

    /// Programmatically opens the submenu with `sub_id` on this level, clearing any stale
    /// `returning_to` token when no active child is currently mounted/tracked.
    pub(super) fn open_submenu(&self, sub_id: &str) {
        #[cfg(feature = "overlays")]
        self.on_key_preempt();
        let no_active_child = self.kbd.active_child.borrow().is_none();
        if no_active_child {
            self.kbd.clear_focus_return();
        }
        let _ = self.open_sub.try_set(Some(sub_id.to_owned()));
    }
}

/// Opaque handle to one menu level's cascading submenu state, shareable between an external
/// trigger and a lazily mounted panel (`Show`) so trigger-focused keyboard navigation can open
/// submenus directly.
#[derive(Clone)]
pub struct MenuLevelHandle(MenuLevel);

impl MenuLevelHandle {
    /// Creates a fresh menu level handle.
    #[inline]
    pub fn new() -> Self {
        Self(MenuLevel::new())
    }
    /// Programmatically opens the submenu with `sub_id` on this level.
    pub fn open_submenu(&self, sub_id: &str) {
        self.0.open_submenu(sub_id);
    }
    /// Closes any open submenu on this level (recursively).
    pub fn close_submenus(&self) {
        #[cfg(feature = "overlays")]
        self.0.clear_corridor();
        self.0.kbd.close_active_child();
        let _ = self.0.open_sub.try_set(None);
    }
    /// Returns `true` when a cascading submenu on this level is currently open.
    #[inline]
    pub fn has_open_submenu(&self) -> bool {
        self.0
            .open_sub
            .try_with_untracked(Option::is_some)
            .unwrap_or(false)
    }
    /// Reconciles roving traversal order with `ordered_ids` in O(N) while preserving active ID.
    #[inline]
    pub fn sync_order(&self, ordered_ids: &[String]) {
        self.0.kbd.sync_order(ordered_ids);
    }
    /// Registers an interactive item into this menu level's single roving keyboard state.
    #[inline]
    pub fn register_item(
        &self,
        id: String,
        disabled: bool,
        is_submenu: bool,
        on_activate: Callback<()>,
    ) {
        self.0
            .kbd
            .register_item(id, disabled, is_submenu, on_activate);
    }
    /// Updates an item's disabled state reactively in this menu level.
    #[inline]
    pub fn set_item_disabled(&self, id: &str, disabled: bool) {
        self.0.kbd.set_item_disabled(id, disabled);
    }
    /// Unregisters an item from this menu level on unmount.
    #[inline]
    pub fn unregister_item(&self, id: &str) {
        self.0.kbd.unregister_item(id);
    }
    /// Focuses the first enabled item in this menu level.
    #[inline]
    pub fn focus_first(&self) -> Option<String> {
        self.0.kbd.focus_first()
    }
    /// Sets active roving focus to `id` (closing any unrelated open submenu).
    #[inline]
    pub fn set_active_id(&self, id: &str) {
        self.0.kbd.set_active_id(id);
    }
    /// Returns `true` when `id` is the active roving item on this level (subscribes reactively).
    #[inline]
    pub fn is_active_id(&self, id: &str) -> bool {
        self.0.kbd.is_active_id(id)
    }
    /// Returns the roving `tab_index` (`0` or `-1`) for `id` (subscribes reactively).
    #[inline]
    pub fn tab_index_for(&self, id: &str) -> i16 {
        self.0.kbd.tab_index_for(id)
    }
    /// Handles a keyboard key on this menu level (delegating to any active open submenu first).
    #[inline]
    pub fn handle_key(&self, key: &str, repeat: bool, shift: bool, is_rtl: bool) -> bool {
        self.0
            .kbd
            .dispatch_root_content_key(key, repeat, shift, is_rtl)
    }
    /// Routes a keyboard key to the deepest active submenu below this level.
    #[inline]
    pub fn handle_active_submenu_key(
        &self,
        key: &str,
        repeat: bool,
        shift: bool,
        is_rtl: bool,
    ) -> bool {
        self.0
            .kbd
            .handle_active_child_key(key, repeat, shift, is_rtl)
    }
}

impl Default for MenuLevelHandle {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

/// Provides an existing [`MenuLevelHandle`] into the current reactive scope.
pub fn provide_existing_menu_level(level: MenuLevelHandle) {
    provide_context(level.0);
}

/// Provides a fresh submenu coordination level in the current reactive scope.
pub fn provide_menu_level() {
    provide_context(MenuLevel::new());
}

/// Reconciles the nearest enclosing [`MenuLevel`]'s keyboard roving order with `ordered_ids`.
pub fn sync_menu_level_order(ordered_ids: &[String]) {
    if let Some(lvl) = try_use_context::<MenuLevel>() {
        lvl.kbd.sync_order(ordered_ids);
    }
}

/// Returns `true` when `id` is the active roving item in the nearest enclosing [`MenuLevel`].
pub fn is_menu_level_item_active(id: &str) -> bool {
    try_use_context::<MenuLevel>().is_some_and(|lvl| lvl.kbd.is_active_id(id))
}

/// Programmatically opens the submenu with `sub_id` inside the nearest [`MenuLevel`].
pub fn open_menu_submenu(sub_id: &str) -> bool {
    let Some(lvl) = try_use_context::<MenuLevel>() else {
        return false;
    };
    lvl.open_submenu(sub_id);
    true
}

/// Attaches `PointerMove` corridor tracking onto a custom menu panel container.
pub fn attach_panel_corridor_modifier(mods: &mut ModifierList) {
    #[cfg(feature = "overlays")]
    if let Some(lvl) = try_use_context::<MenuLevel>() {
        mods.push(AnyModifier::new(TypedEventModifier::<Interaction> {
            event: InteractionEvent::PointerMove,
            listener: Rc::new(move |cx| {
                lvl.on_panel_move(PointerSample::from_event(cx.event()));
            }),
        }));
    }
    #[cfg(not(feature = "overlays"))]
    let _ = mods;
}

/// Attaches `PointerEnter` / `PointerMove` / `PointerDown` corridor gating onto a custom leaf
/// menu item so hovering a leaf sibling closes open submenus (respecting the safe polygon).
pub fn attach_leaf_corridor_modifiers(mods: &mut ModifierList) {
    let Some(lvl) = try_use_context::<MenuLevel>() else {
        return;
    };
    let lvl_enter = lvl.clone();
    mods.push(AnyModifier::new(TypedEventModifier::<Interaction> {
        event: InteractionEvent::PointerEnter,
        listener: Rc::new(move |cx| {
            if is_subtree_disabled(cx.store(), cx.current_target()) {
                return;
            }
            let item_id = leaf_node_item_id(cx.store(), cx.current_target());
            if item_id
                .as_deref()
                .is_some_and(|id| lvl_enter.kbd.is_item_disabled(id))
            {
                return;
            }
            let h = PendingSubHover {
                item_id,
                submenu_id: None,
                open_sub: None,
                is_disabled: None,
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
                lvl_move.on_panel_move(PointerSample::from_event(cx.event()))
            }),
        }));
        mods.push(AnyModifier::new(TypedEventModifier::<Interaction> {
            event: InteractionEvent::PointerDown,
            listener: Rc::new(move |cx| {
                if is_subtree_disabled(cx.store(), cx.current_target()) {
                    return;
                }
                let item_id = leaf_node_item_id(cx.store(), cx.current_target());
                if item_id
                    .as_deref()
                    .is_some_and(|id| lvl.kbd.is_item_disabled(id))
                {
                    return;
                }
                lvl.on_item_down(
                    cx.event().pointer_id(),
                    PendingSubHover {
                        item_id,
                        submenu_id: None,
                        open_sub: None,
                        is_disabled: None,
                    },
                );
            }),
        }));
    }
}
