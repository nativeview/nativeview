//! Safe-polygon hover corridor wiring for [`super::state::MenuLevelContext`].

use nativeview_reactive::{untrack, Callback};
#[cfg(feature = "overlays")]
use nativeview_engine::LayoutRect;
#[cfg(feature = "overlays")]
use nativeview_reactive::ReadSignal;

#[cfg(feature = "overlays")]
use crate::hover_corridor::{layout_to_rect, CorridorDecision, PointerSample};
#[cfg(feature = "overlays")]
use crate::positioning::Rect;

use super::state::MenuLevelContext;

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
        child_level: MenuLevelContext,
    ) {
        *self.active_sub_trigger_rect.borrow_mut() = Some(trigger_rect);
        *self.active_sub_content_rect.borrow_mut() = Some(content_rect);
        *self.active_sub_level.borrow_mut() = Some(child_level);
    }

    #[cfg(feature = "overlays")]
    fn current_rects(&self, desc_buf: &mut [Rect; 8]) -> (Option<Rect>, Option<Rect>, usize) {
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
        if untrack(|| self.open_sub.get()).as_deref() != Some(sub_id) {
            return;
        }
        let mut buf = [Rect::default(); 8];
        let (trig, content, _) = self.current_rects(&mut buf);
        let _ = self.corridor.arm(sample, trig, content, self.commit_pending);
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
