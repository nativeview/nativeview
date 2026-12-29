//! Row highlight: hover, keyboard and scrub handling of a row, and the safe-polygon hover corridor
//! of [`super::state::MenuLevelContext`].

#[cfg(feature = "overlays")]
use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::InteractionEvent;
#[cfg(feature = "overlays")]
use nativeview_engine::LayoutRect;
#[cfg(feature = "overlays")]
use nativeview_reactive::ReadSignal;
use nativeview_reactive::{untrack, Callback};
use nativeview_tables::tables::Interaction;
use nativeview_view::{table_effect, AnyModifier, ModifierList, Prop, TypedEventModifier};

#[cfg(feature = "overlays")]
use crate::hover_corridor::{layout_to_rect, CorridorDecision, PointerSample};
#[cfg(feature = "overlays")]
use crate::positioning::Rect;

use super::state::{handle_menu_keydown, MenuLevelContext};

#[derive(Clone)]
pub(super) struct PendingHover {
    pub item_id: String,
    pub submenu_id: Option<String>,
    pub open_sub_on_hover: Option<Callback<()>>,
}

impl MenuLevelContext {
    pub fn commit_hover(&self, hover: PendingHover) {
        self.set_active(&hover.item_id);
        if let Some(open_sub) = hover.open_sub_on_hover {
            let key = hover.submenu_id.unwrap_or(hover.item_id);
            let _ = self.open_sub.try_set(Some(key));
            let _ = open_sub.try_call(());
        } else if untrack(|| self.open_sub.get()).is_some() {
            let _ = self.open_sub.try_set(None);
        }
    }

    #[cfg(feature = "overlays")]
    pub fn set_active_sub_geometry(
        &self,
        trigger_rect: ReadSignal<Option<LayoutRect>>,
        content_rect: ReadSignal<Option<LayoutRect>>,
    ) {
        *self.active_sub_trigger_rect.borrow_mut() = Some(trigger_rect);
        *self.active_sub_content_rect.borrow_mut() = Some(content_rect);
    }

    #[cfg(feature = "overlays")]
    fn active_rects(&self) -> (Option<Rect>, Option<Rect>) {
        let trig = self
            .active_sub_trigger_rect
            .borrow()
            .and_then(|s| untrack(|| s.get()))
            .map(layout_to_rect);
        let content = self
            .active_sub_content_rect
            .borrow()
            .and_then(|s| untrack(|| s.get()))
            .map(layout_to_rect);
        (trig, content)
    }

    #[cfg(feature = "overlays")]
    fn current_rects(&self, desc_buf: &mut [Rect; 8]) -> (Option<Rect>, Option<Rect>, usize) {
        let (trig, content) = self.active_rects();
        let mut count = 0usize;
        if let Some(child) = self.active_sub_level.borrow().as_ref() {
            child.collect_descendant_rects(desc_buf, &mut count);
        }
        (trig, content, count)
    }

    #[cfg(feature = "overlays")]
    fn collect_descendant_rects(&self, out: &mut [Rect; 8], count: &mut usize) {
        if *count >= out.len() || untrack(|| self.open_sub.get()).is_none() {
            return;
        }
        if let Some(r) = self
            .active_sub_content_rect
            .borrow()
            .and_then(|s| untrack(|| s.get()))
        {
            out[*count] = layout_to_rect(r);
            *count += 1;
        }
        if let Some(child) = self.active_sub_level.borrow().as_ref() {
            child.collect_descendant_rects(out, count);
        }
    }

    #[cfg(feature = "overlays")]
    pub fn clear_corridor(&self) {
        self.corridor.cancel();
        self.pending_hover.borrow_mut().take();
    }

    #[cfg(feature = "overlays")]
    pub fn arm_corridor_from_leave(&self, sample: PointerSample, sub_id: &str) {
        let _ = self.corridor.arm_for_open_submenu(
            &self.open_sub,
            sub_id,
            sample,
            || self.active_rects(),
            self.commit_pending,
        );
    }

    #[cfg(feature = "overlays")]
    pub fn handle_item_pointer_enter(&self, sample: PointerSample, hover: PendingHover) {
        if let Some(open_id) = untrack(|| self.open_sub.get())
            && hover.submenu_id.as_deref() == Some(open_id.as_str())
        {
            self.clear_corridor();
            self.set_active(&hover.item_id);
            return;
        }
        if self.corridor.is_active() {
            *self.pending_hover.borrow_mut() = Some(hover);
            let mut buf = [Rect::default(); 8];
            let (trig, content, n) = self.current_rects(&mut buf);
            match self
                .corridor
                .on_pointer_move(sample, trig, content, &buf[..n], self.commit_pending)
            {
                CorridorDecision::Hold { .. } => {}
                CorridorDecision::InsideTarget => self.clear_corridor(),
                CorridorDecision::CommitNow | CorridorDecision::Inactive => {
                    if let Some(h) = self.pending_hover.borrow_mut().take() {
                        self.commit_hover(h);
                    }
                }
            }
            return;
        }
        self.commit_hover(hover);
    }

    #[cfg(feature = "overlays")]
    pub fn handle_panel_pointer_move(&self, sample: PointerSample) {
        if !self.corridor.is_active() {
            return;
        }
        let mut buf = [Rect::default(); 8];
        let (trig, content, n) = self.current_rects(&mut buf);
        match self
            .corridor
            .on_pointer_move(sample, trig, content, &buf[..n], self.commit_pending)
        {
            CorridorDecision::Hold { .. } | CorridorDecision::Inactive => {}
            CorridorDecision::InsideTarget => self.clear_corridor(),
            CorridorDecision::CommitNow => {
                if let Some(h) = self.pending_hover.borrow_mut().take() {
                    self.commit_hover(h);
                }
            }
        }
    }

    /// Click priority on a sibling item: cancels corridor and commits hover immediately.
    /// Returns `true` when the corridor was active and committed on `PointerDown`.
    #[cfg(feature = "overlays")]
    pub fn handle_item_pointer_down(&self, pointer_id: u32, hover: PendingHover) -> bool {
        if self.corridor.is_active() {
            let _ = self.corridor.on_pointer_down(pointer_id);
            self.pending_hover.borrow_mut().take();
            self.commit_hover(hover);
            true
        } else {
            false
        }
    }

    #[cfg(feature = "overlays")]
    pub fn handle_key_preempt(&self) {
        if self.corridor.is_active() {
            let _ = self.corridor.on_key_down();
            self.pending_hover.borrow_mut().take();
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

/// Moves the host's real focus to the node while `holds` is true: styles read it as `:focus`, and
/// the next key goes there.
pub(super) fn follow_focus(holds: impl Fn() -> bool + 'static) -> AnyModifier {
    AnyModifier::new(table_effect(Prop::Derived(Box::new(holds)), |tx, node, holds: &bool| {
        tx.edit::<Interaction>(node).autofocus(*holds);
    }))
}
