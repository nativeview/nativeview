//! What pointers do with the items of a [`DragDropCoordinator`].

use nativeview_engine::tracker::PointerKey;
use nativeview_store::NodeId;

use super::DragDropCoordinator;
use crate::dnd::engine::DragDropEngine;
use crate::dnd::geometry::{DndItemId, DndPoint};

impl DragDropCoordinator {
    /// Feeds primary pointer down on `item`, returning whether this press was accepted.
    pub fn pointer_down(
        &self,
        item: DndItemId,
        pointer_id: u32,
        pointer_type: u8,
        point: DndPoint,
        now_ms: u64,
    ) -> bool {
        let (ev, accepted) = self.with_engine_mut(|e| {
            if e.pointer_key().is_some() {
                return (None, false);
            }
            let ev = e.pointer_down(item, pointer_id, pointer_type, point, now_ms);
            (ev, e.pointer_key().is_some())
        });
        if accepted {
            self.sync_after_mutation(ev);
        }
        accepted
    }

    /// Activates a pending touch drag from the host gesture arena's `LongPress` recognizer.
    pub fn force_activate_touch_gesture(&self, item: DndItemId, point: DndPoint, now_ms: u64) {
        let ev = self.with_engine_mut(|e| e.force_activate_touch_gesture(item, point, now_ms));
        self.sync_after_mutation(ev);
    }

    /// Cancels a pending (unactivated) touch drag when the host scroll arena takes over.
    pub fn cancel_pending_touch_gesture(&self, item: DndItemId) {
        self.with_engine_mut(|e| e.cancel_pending_touch_gesture(item));
        self.sync_held();
    }

    /// Feeds pointer movement (strictly zero-allocation in steady state, including across
    /// target-transition announcements).
    pub fn pointer_move(&self, pointer_id: u32, point: DndPoint, now_ms: u64) {
        let ev = self.with_engine_mut(|e| e.pointer_move(pointer_id, point, now_ms));
        self.sync_after_mutation(ev);
    }

    /// Feeds primary pointer release.
    pub fn pointer_up(&self, pointer_id: u32, point: DndPoint, now_ms: u64) {
        let ev = self.with_engine_mut(|e| e.pointer_up(pointer_id, point, now_ms));
        self.sync_after_mutation(ev);
    }

    /// A handle starts the press. The registered item owns it through handle replacements.
    pub(in crate::dnd) fn pointer_owner(&self) -> Option<NodeId> {
        self.with_engine(|e| {
            e.pointer_key()?;
            if let Some(active) = &e.active {
                return Some(active.drag_node);
            }
            let item = e.pending_item?;
            e.items.iter().find(|it| it.desc.id == item).map(|it| it.desc.node_id)
        }).filter(|node| !node.is_null())
    }

    /// Tells that people have let go of a pointer whose drag was cancelled before.
    pub(in crate::dnd) fn let_go(&self, pointer: PointerKey, now_ms: u64) {
        self.with_engine_mut(|e| e.let_go(pointer, now_ms));
    }

    /// Says under which id an item that people have just dropped goes on, so that it flies to where that one is. An id
    /// that depends on the container is another one after a drop.
    pub fn lands_as(&self, item: DndItemId) {
        self.with_engine_mut(|e| e.lands_as(item));
        self.sync_pose_only();
    }

    /// Feeds pointer cancellation or capture loss.
    pub fn pointer_cancel(&self, pointer_id: u32, now_ms: u64) {
        let ev = self.with_engine_mut(|e| e.pointer_cancel(pointer_id, now_ms));
        self.sync_after_mutation(ev);
    }

    pub(in crate::dnd) fn pointer_key(&self) -> Option<PointerKey> {
        self.with_engine(DragDropEngine::pointer_key)
    }
}
