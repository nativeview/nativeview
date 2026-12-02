//! Thin Skia leaf adapter connecting [`VideoPlayer`] to `nve-backend-skia`'s generic
//! external-texture seam (`SkiaTableSystem::external_texture` + `ExternalFrameSource`).

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, RwLock, RwLockReadGuard, RwLockWriteGuard};

use nve_backend_skia::{
    ExternalMirrorMode, ExternalTextureBinding, PluginCanvas, SkiaTableRegistry, SkiaTableSystem,
};
use nve_hash::xxh64;
use nve_resources::external_frame::{
    ExternalFrameHub, ExternalFrameLease, ExternalFrameSource, ExternalSourceHandle,
    ExternalTextureId, FrameWakeFn, LatestFrameSlot,
};
use nve_store::{NodeId, NodeStore, NveTable, TableSlot};
use nve_tables::tables::ImageFit;
use nve_video::VideoPlayer;

const VIDEO_URI_HASH_SEED: u64 = 0x5649_4445_4F5F_4944;

/// Deterministically hashes a non-empty media URI into a non-zero [`ExternalTextureId`].
#[must_use]
#[inline]
pub fn video_uri_texture_id(uri: &str) -> ExternalTextureId {
    if uri.is_empty() {
        return ExternalTextureId::NONE;
    }
    let h = xxh64(uri.as_bytes(), VIDEO_URI_HASH_SEED);
    ExternalTextureId::new(if h == 0 { 1 } else { h })
}

/// Live video frame hub wrapping [`ExternalFrameHub`] with per-node [`ExternalTextureId`] bindings
/// and implementing [`ExternalFrameSource`].
#[derive(Debug)]
pub struct VideoFrameHub {
    inner: ExternalFrameHub,
    binding_count: AtomicUsize,
    node_bindings: RwLock<Vec<(NodeId, ExternalTextureId)>>,
}

impl Default for VideoFrameHub {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

impl VideoFrameHub {
    #[must_use]
    pub fn new() -> Self {
        let hub = Self {
            inner: ExternalFrameHub::new(),
            binding_count: AtomicUsize::new(0),
            node_bindings: RwLock::new(Vec::new()),
        };
        // Pre-warm OS rwlock so hot-path `texture_id_for_node` allocates zero heap memory.
        drop(hub.read_bindings());
        hub
    }

    #[must_use]
    pub fn with_waker(waker: FrameWakeFn) -> Self {
        let hub = Self {
            inner: ExternalFrameHub::with_waker(waker),
            binding_count: AtomicUsize::new(0),
            node_bindings: RwLock::new(Vec::new()),
        };
        drop(hub.read_bindings());
        hub
    }

    #[inline]
    fn read_bindings(&self) -> RwLockReadGuard<'_, Vec<(NodeId, ExternalTextureId)>> {
        self.node_bindings.read().unwrap_or_else(|e| e.into_inner())
    }

    #[inline]
    fn write_bindings(&self) -> RwLockWriteGuard<'_, Vec<(NodeId, ExternalTextureId)>> {
        self.node_bindings
            .write()
            .unwrap_or_else(|e| e.into_inner())
    }

    #[inline]
    pub fn inner(&self) -> &ExternalFrameHub {
        &self.inner
    }

    pub fn bind_waker(&self, waker: Option<FrameWakeFn>) {
        self.inner.bind_waker(waker);
    }

    /// Explicitly binds `node` to `texture_id` (overrides URI hashing for that node).
    pub fn bind_node(&self, node: NodeId, texture_id: ExternalTextureId) {
        if !texture_id.is_valid() {
            self.unbind_node(node);
            return;
        }
        let mut bindings = self.write_bindings();
        match bindings.binary_search_by_key(&node.raw(), |(n, _)| n.raw()) {
            Ok(idx) => bindings[idx].1 = texture_id,
            Err(insert_at) => bindings.insert(insert_at, (node, texture_id)),
        }
        self.binding_count.store(bindings.len(), Ordering::Release);
    }

    /// Removes any explicit texture binding for `node`.
    pub fn unbind_node(&self, node: NodeId) -> bool {
        if self.binding_count.load(Ordering::Acquire) == 0 {
            return false;
        }
        let mut bindings = self.write_bindings();
        let removed = match bindings.binary_search_by_key(&node.raw(), |(n, _)| n.raw()) {
            Ok(idx) => {
                bindings.remove(idx);
                true
            }
            Err(_) => false,
        };
        self.binding_count.store(bindings.len(), Ordering::Release);
        removed
    }

    /// Looks up `node`'s explicit [`ExternalTextureId`] binding with zero heap allocations.
    #[must_use]
    #[inline]
    pub fn texture_id_for_node(&self, node: NodeId) -> Option<ExternalTextureId> {
        if self.binding_count.load(Ordering::Acquire) == 0 {
            return None;
        }
        let bindings = self.read_bindings();
        let idx = bindings
            .binary_search_by_key(&node.raw(), |(n, _)| n.raw())
            .ok()?;
        Some(bindings[idx].1)
    }

    #[must_use]
    pub fn slot(&self, id: ExternalTextureId) -> Option<Arc<LatestFrameSlot>> {
        self.inner.get_or_create_slot(id)
    }

    /// Publishes `lease` for `id` (zero heap allocations on a warm `id`).
    pub fn publish(&self, id: ExternalTextureId, lease: ExternalFrameLease) -> bool {
        self.inner.publish(id, lease)
    }

    /// Removes `id`'s buffered frame slot and drops its held lease.
    pub fn remove(&self, id: ExternalTextureId) -> bool {
        self.inner.remove(id)
    }

    /// Clears all buffered frames and explicit node bindings.
    pub fn clear(&self) {
        {
            let mut bindings = self.write_bindings();
            bindings.clear();
            self.binding_count.store(0, Ordering::Release);
        }
        self.inner.clear();
    }
}

impl ExternalFrameSource for VideoFrameHub {
    #[inline]
    fn acquire_latest(&self, id: ExternalTextureId) -> Option<ExternalFrameLease> {
        self.inner.acquire_latest(id)
    }
}

/// [`SkiaTableSystem`] binding [`VideoPlayer`] nodes to live external textures.
#[derive(Debug)]
pub struct VideoSkiaSystem {
    hub: Arc<VideoFrameHub>,
}

impl VideoSkiaSystem {
    #[must_use]
    pub fn new(hub: Arc<VideoFrameHub>) -> Self {
        Self { hub }
    }
}

impl SkiaTableSystem for VideoSkiaSystem {
    #[inline]
    fn slot(&self) -> TableSlot {
        VideoPlayer::slot()
    }

    #[inline]
    fn paint(&self, _store: &NodeStore, _node: NodeId, _target: &PluginCanvas<'_>) -> bool {
        false
    }

    #[inline]
    fn is_external_texture_system(&self) -> bool {
        true
    }

    #[inline]
    fn external_texture(&self, store: &NodeStore, node: NodeId) -> Option<ExternalTextureBinding> {
        let texture_id = self.hub.texture_id_for_node(node).or_else(|| {
            let row = store.try_row::<VideoPlayer>(node)?;
            let id = video_uri_texture_id(row.source_uri());
            id.is_valid().then_some(id)
        })?;
        if !texture_id.is_valid() {
            return None;
        }
        Some(ExternalTextureBinding {
            texture_id,
            fit: ImageFit::Contain,
            mirror: ExternalMirrorMode::Auto,
            quarter_turns: None,
        })
    }

    fn remove_node(&self, node: NodeId) {
        self.hub.unbind_node(node);
    }

    fn reset(&self) {
        self.hub.clear();
    }
}

/// Registers [`VideoSkiaSystem`] and `hub` onto `registry`.
pub fn register_video_skia(
    registry: &mut SkiaTableRegistry,
    hub: Arc<VideoFrameHub>,
) -> ExternalSourceHandle {
    registry.register(VideoSkiaSystem::new(Arc::clone(&hub)));
    registry.register_external_frame_source(hub)
}

#[cfg(test)]
mod tests {
    use super::*;
    use nve_store::ChangeSet;

    #[test]
    fn video_binding_prefers_explicit_node_binding_then_falls_back_to_uri() {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let by_uri = tx.create();
        let by_bind = tx.create();
        let empty = tx.create();
        tx.set_children(NodeId::ROOT, &[by_uri, by_bind, empty]);
        tx.edit::<VideoPlayer>(by_uri)
            .source_uri("https://cdn.nve.dev/clip.mp4");
        tx.edit::<VideoPlayer>(by_bind)
            .source_uri("https://cdn.nve.dev/other.mp4");
        tx.edit::<VideoPlayer>(empty).source_uri("");
        let mut changes = ChangeSet::default();
        tx.commit_into(&mut changes);

        let hub = Arc::new(VideoFrameHub::new());
        let custom_id = ExternalTextureId::new(999);
        hub.bind_node(by_bind, custom_id);
        let sys = VideoSkiaSystem::new(Arc::clone(&hub));

        assert!(sys.is_external_texture_system());
        assert_eq!(
            sys.external_texture(&store, by_uri),
            Some(ExternalTextureBinding {
                texture_id: video_uri_texture_id("https://cdn.nve.dev/clip.mp4"),
                fit: ImageFit::Contain,
                mirror: ExternalMirrorMode::Auto,
                quarter_turns: None,
            })
        );
        assert_eq!(
            sys.external_texture(&store, by_bind),
            Some(ExternalTextureBinding {
                texture_id: custom_id,
                fit: ImageFit::Contain,
                mirror: ExternalMirrorMode::Auto,
                quarter_turns: None,
            })
        );
        assert_eq!(sys.external_texture(&store, empty), None);

        sys.remove_node(by_bind);
        assert_eq!(
            sys.external_texture(&store, by_bind).map(|b| b.texture_id),
            Some(video_uri_texture_id("https://cdn.nve.dev/other.mp4"))
        );
    }
}
