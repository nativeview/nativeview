//! Retained live accessory [`SubtreeScratch`] pool for zero-allocation hit-testing during
//! continuous pointer/touch scrubbing.

use nativeview_backend_skia::{SkiaBackend, SubtreeCacheFingerprint, SubtreeScratch};
use nativeview_layout::StoreLayoutEngine;
use nativeview_store::{NodeId, NodeStore};

use crate::overlay::layout_fingerprint_changed;
use crate::state::ContextMenuPopupState;

/// Retained live accessory [`SubtreeScratch`] pool keyed by `(layout_gen, store_id, store_epoch,
/// backend_fp)` so repeated `scrub_target_in_backend` moves over an unchanged accessory allocate
/// nothing and skip Taffy re-layout on paint-only `:active` / `:hover` transitions.
#[derive(Debug, Default)]
pub(crate) struct AccessoryLiveHitCache {
    scratches: Vec<(NodeId, SubtreeScratch)>,
    cached_key: Option<(u64, u64, u64, SubtreeCacheFingerprint)>,
}

impl AccessoryLiveHitCache {
    pub(crate) fn clear(&mut self) {
        self.cached_key = None;
    }

    pub(crate) fn sync_for_popup<L: StoreLayoutEngine>(
        &mut self,
        popup: &ContextMenuPopupState,
        layout_gen: u64,
        backend: &SkiaBackend<L>,
        store: &NodeStore,
    ) {
        let fp = backend.subtree_cache_fingerprint();
        let key = (layout_gen, store.instance_id(), store.commit_epoch(), fp);
        if !fp.has_unkeyed_frame_hooks && self.cached_key == Some(key) {
            return;
        }
        // Paint-only interaction transitions (`:hover` / `:active` visual styles) keep identical
        // Taffy layout geometry: mirror interaction state only (0-alloc, zero Taffy relayout).
        if let Some((prev_gen, prev_sid, prev_ep, prev_fp)) = self.cached_key
            && prev_gen == key.0
            && prev_sid == key.1
            && prev_ep == key.2
            && !layout_fingerprint_changed(Some(prev_fp), Some(fp))
        {
            for (_, scratch) in &mut self.scratches {
                backend.sync_scratch_interaction_only(scratch);
            }
            self.cached_key = Some(key);
            return;
        }
        let mut idx = 0usize;
        for acc in &popup.accessories {
            if !acc.interactive {
                continue;
            }
            if idx == self.scratches.len() {
                self.scratches.push((acc.node_id, SubtreeScratch::new()));
            }
            self.scratches[idx].0 = acc.node_id;
            let _ = backend.snapshot_subtree_into(
                store,
                acc.node_id,
                (acc.width, acc.height),
                true,
                false,
                &mut self.scratches[idx].1,
            );
            idx += 1;
        }
        self.cached_key = if fp.has_unkeyed_frame_hooks { None } else { Some(key) };
    }

    pub(crate) fn scratch_for(&self, node_id: NodeId) -> Option<&SubtreeScratch> {
        self.scratches.iter().find(|(id, _)| *id == node_id).map(|(_, s)| s)
    }
}
