//! Tier-1 hot-patch helpers of [`ReactiveSurface`] (`feature = "hot-reload"`).

use nativeview_engine::HotPatchMsg;

use super::ReactiveSurface;
use crate::origins::WrittenBy;
use nativeview_hot_reload::HotPatchIndex;

impl ReactiveSurface {
    /// Queues a Tier-1 [`HotPatchMsg`] to be applied on the next reconcile pass.
    #[inline]
    pub fn enqueue_hot_patch(&mut self, patch: &HotPatchMsg) -> bool {
        let ok = self.pending_hot_patches.push(patch);
        if ok {
            self.runtime.set_external_dirty(true);
        }
        ok
    }

    /// Immediately applies a Tier-1 [`HotPatchMsg`] directly into `NodeStore` and updates `last_changes`.
    pub fn apply_hot_patch_now(&mut self, patch: &HotPatchMsg) -> bool {
        let _writer = WrittenBy::TOOL.enter();
        let mut tx = self.store.tx();
        let applied = self.hot_patches.apply_hot_patch_now(&mut tx, patch);
        tx.commit_into(&mut self.last_changes);
        applied
    }

    /// Borrows this surface's [`HotPatchIndex`] mapping template anchors to live `NodeId`s.
    #[inline]
    pub fn hot_patch_index(&self) -> &HotPatchIndex {
        &self.hot_patches
    }
}
