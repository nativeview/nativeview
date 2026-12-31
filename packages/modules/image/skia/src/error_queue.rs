//! Zero-alloc/zero-lock warm-path decode failure queue for [`super::ImageSkiaSystem`].

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use nativeview_store::{EventBatchBuf, NodeId, ResourceId, SurfaceId, TimestampUs};

#[derive(Default)]
struct ImageErrorInner {
    pending: Vec<NodeId>,
    reported: Vec<(NodeId, ResourceId, u64)>,
}

/// Deduplicated per-`(node, src_res, variant_hash)` queue emitting custom `"error"` events into
/// `SkiaBackend::drain_events` with zero locks or allocations on warm happy-path draws.
#[derive(Default)]
pub(crate) struct ImageErrorQueue {
    has_pending: AtomicBool,
    has_reported: AtomicBool,
    inner: Mutex<ImageErrorInner>,
}

impl ImageErrorQueue {
    pub(crate) fn record_failure(
        &self,
        node: NodeId,
        src_res: ResourceId,
        variant_hash: u64,
    ) -> bool {
        let Ok(mut g) = self.inner.lock() else { return false };
        if let Some(entry) = g.reported.iter_mut().find(|(n, _, _)| *n == node) {
            if entry.1 == src_res && entry.2 == variant_hash {
                return false;
            }
            entry.1 = src_res;
            entry.2 = variant_hash;
        } else {
            g.reported.push((node, src_res, variant_hash));
        }
        g.pending.push(node);
        self.has_reported.store(true, Ordering::Release);
        self.has_pending.store(true, Ordering::Release);
        true
    }

    #[inline]
    pub(crate) fn clear_node(&self, node: NodeId) {
        if !self.has_reported.load(Ordering::Relaxed) && !self.has_pending.load(Ordering::Relaxed) {
            return;
        }
        if let Ok(mut g) = self.inner.lock() {
            g.reported.retain(|(n, _, _)| *n != node);
            g.pending.retain(|n| *n != node);
            self.has_reported.store(!g.reported.is_empty(), Ordering::Release);
            self.has_pending.store(!g.pending.is_empty(), Ordering::Release);
        }
    }

    pub(crate) fn reset(&self) {
        if let Ok(mut g) = self.inner.lock() {
            g.reported.clear();
            g.pending.clear();
            self.has_reported.store(false, Ordering::Release);
            self.has_pending.store(false, Ordering::Release);
        }
    }

    #[inline]
    pub(crate) fn drain(&self, surface: SurfaceId, out: &mut EventBatchBuf) {
        if !self.has_pending.swap(false, Ordering::AcqRel) {
            return;
        }
        if let Ok(mut g) = self.inner.lock() {
            for node in g.pending.drain(..) {
                out.push_custom(surface, node, TimestampUs(0), "error", &[]);
            }
        }
    }
}
