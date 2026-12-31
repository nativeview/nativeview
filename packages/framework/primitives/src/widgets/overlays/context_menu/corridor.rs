//! Row highlight: hover, keyboard and scrub handling of a row, and the safe-polygon hover corridor
//! of [`super::state::MenuLevelContext`].

use std::rc::Rc;

use nativeview_abi::InteractionEvent;
use nativeview_reactive::Callback;
use nativeview_tables::tables::Interaction;
use nativeview_view::{table_effect, AnyModifier, ModifierList, Prop, TypedEventModifier};

#[cfg(feature = "overlays")]
use crate::hover_corridor::PointerSample;

use super::state::{handle_menu_keydown, MenuLevelContext};

#[derive(Clone)]
pub(super) struct PendingHover {
    pub item_id: String,
    pub submenu_id: Option<String>,
    pub open_sub_on_hover: Option<Callback<()>>,
    pub is_inactive: Option<Callback<(), bool>>,
}

impl PendingHover {
    pub fn is_inactive(&self) -> bool {
        self.is_inactive.is_some_and(|cb| cb.try_call(()).unwrap_or(true))
    }
}

impl MenuLevelContext {
    pub fn commit_hover(&self, hover: PendingHover) {
        if hover.is_inactive() {
            return;
        }
        self.set_active(&hover.item_id);
        if let Some(open_sub) = hover.open_sub_on_hover {
            let key = hover.submenu_id.unwrap_or(hover.item_id);
            let same_open = self
                .open_sub
                .try_with_untracked(|cur| cur.as_deref() == Some(key.as_str()))
                .unwrap_or(false);
            if same_open {
                let child = self.active_sub_level.borrow().clone();
                if let Some((_, child)) = child {
                    child.leave_rows();
                }
            } else {
                let switching = self
                    .active_sub_level
                    .borrow()
                    .as_ref()
                    .is_some_and(|(cur, _)| cur != &key);
                if switching {
                    self.close_open_sub();
                }
                let _ = self.open_sub.try_set(Some(key));
                let _ = open_sub.try_call(());
            }
        } else {
            self.close_open_sub();
        }
    }

    pub fn remove_sub(&self, id: &str) {
        #[cfg(feature = "overlays")]
        {
            {
                let mut pending = self.pending_hover.borrow_mut();
                if pending.as_ref().and_then(|h| h.submenu_id.as_deref()) == Some(id) {
                    pending.take();
                }
            }
            if self.branch.detach(id) {
                self.clear_corridor();
            }
        }
        let removed = {
            let mut slot = self.active_sub_level.borrow_mut();
            if slot.as_ref().is_some_and(|(sub_id, _)| sub_id == id) {
                slot.take()
            } else {
                None
            }
        };
        if let Some((_, child)) = removed {
            child.leave_rows();
        }
        if self.open_sub.try_with_untracked(|key| key.as_deref() == Some(id)).unwrap_or(false) {
            let _ = self.open_sub.try_set(None);
        }
    }

    #[cfg(feature = "overlays")]
    pub fn clear_corridor(&self) {
        self.corridor.cancel();
        self.pending_hover.borrow_mut().take();
    }

    #[cfg(feature = "overlays")]
    pub fn arm_corridor_from_leave(&self, sample: PointerSample, sub_id: &str) {
        self.branch.arm(self.corridor, self.open_sub, sub_id, sample, self.commit_pending);
    }

    #[cfg(feature = "overlays")]
    pub fn handle_item_pointer_enter(&self, sample: PointerSample, hover: PendingHover) {
        if hover.is_inactive() {
            return;
        }
        if hover.submenu_id.is_some()
            && self.open_sub.try_with_untracked(|id| id == &hover.submenu_id).unwrap_or(false)
        {
            self.clear_corridor();
            let child = self.active_sub_level.borrow().clone();
            if let Some((_, child)) = child {
                child.leave_rows();
            }
            self.set_active(&hover.item_id);
            return;
        }
        if self.corridor.is_active() {
            *self.pending_hover.borrow_mut() = Some(hover);
            self.handle_panel_pointer_move(sample);
        } else {
            self.commit_hover(hover);
        }
    }

    #[cfg(feature = "overlays")]
    pub fn handle_panel_pointer_move(&self, sample: PointerSample) {
        if self.corridor.is_active() {
            self.branch.motion(self.corridor, sample, &self.pending_hover, self.commit_pending);
        }
    }

    /// Click priority on a sibling item: cancels corridor and commits hover immediately.
    #[cfg(feature = "overlays")]
    pub fn handle_item_pointer_down(&self, pointer_id: u32, hover: PendingHover) {
        if hover.is_inactive() {
            return;
        }
        if self.corridor.is_active() {
            let _ = self.corridor.on_pointer_down(pointer_id);
            self.pending_hover.borrow_mut().take();
            self.commit_hover(hover);
        }
    }

    #[cfg(feature = "overlays")]
    pub fn preempt_hover_tree(&self) {
        if self.corridor.is_active() {
            let _ = self.corridor.on_key_down();
        }
        self.pending_hover.borrow_mut().take();
        let child = self.active_sub_level.borrow().clone();
        if let Some((_, child)) = child {
            child.preempt_hover_tree();
        }
    }

    #[cfg(feature = "overlays")]
    pub fn preempt_hover_ancestry(&self) {
        if self.parent_preempt.and_then(|p| p.try_call(())).is_none() {
            self.preempt_hover_tree();
        }
    }
}

/// Keyboard and pointer handling of one enabled row: hovering (or scrubbing) highlights it.
pub(super) fn attach_item_interactions(
    mods: &mut ModifierList,
    level: Option<MenuLevelContext>,
    item_id: String,
    submenu_id: Option<String>,
    open_sub_on_hover: Option<Callback<()>>,
    is_inactive: Option<Callback<(), bool>>,
) {
    if let Some(lvl) = level.clone() {
        let id_key = item_id.clone();
        mods.push(AnyModifier::new(TypedEventModifier::<Interaction> {
            event: InteractionEvent::KeyDown,
            listener: Rc::new(move |cx| {
                handle_menu_keydown(cx, &lvl, Some(&id_key));
            }),
        }));
    }
    if let Some(lvl) = level {
        let hover_enter = PendingHover {
            item_id: item_id.clone(),
            submenu_id: submenu_id.clone(),
            open_sub_on_hover,
            is_inactive,
        };
        let lvl_enter = lvl.clone();
        mods.push(AnyModifier::new(TypedEventModifier::<Interaction> {
            event: InteractionEvent::PointerEnter,
            listener: Rc::new(move |cx| {
                if hover_enter.submenu_id.is_some() && !crate::menu::panel::opens_on_enter(cx.event()) {
                    return;
                }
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
        // A submenu's row stays highlighted while its submenu is open.
        if open_sub_on_hover.is_none() {
            let (lvl_leave, id_leave) = (lvl.clone(), item_id.clone());
            mods.push(AnyModifier::new(TypedEventModifier::<Interaction> {
                event: InteractionEvent::PointerLeave,
                listener: Rc::new(move |_| lvl_leave.clear_active_of(&id_leave)),
            }));
        }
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
                is_inactive,
            };
            mods.push(AnyModifier::new(TypedEventModifier::<Interaction> {
                event: InteractionEvent::PointerDown,
                listener: Rc::new(move |cx| {
                    if hover_down.submenu_id.is_none() || crate::menu::panel::is_hover_pointer(cx.event().pointer_type()) {
                        lvl.handle_item_pointer_down(cx.event().pointer_id(), hover_down.clone());
                    }
                }),
            }));
        }
    }
}

/// Moves the host's real focus to the node while `holds` is true: styles read it as `:focus`, and
/// the next key goes there.
pub(super) fn follow_focus(holds: impl Fn() -> bool + 'static) -> AnyModifier {
    AnyModifier::new(table_effect(Prop::Derived(Box::new(holds)), |tx, node, holds: &bool| {
        tx.edit::<Interaction>(node).autofocus(*holds);
    }))
}
