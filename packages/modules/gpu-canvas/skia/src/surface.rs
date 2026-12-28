//! Skia external-texture compositor bridge ([`GpuSurfaceSkiaSystem`] and
//! [`register_gpu_surface_skia`]) connecting renderer-agnostic [`GpuSurface`] /
//! [`GpuSurfaceFrameHub`] from [`nativeview_gpu_canvas`] into Skia's
//! `SkiaTableSystem::external_texture` compositor.

use std::sync::Arc;

use nativeview_backend_skia::{
    CompositorTableSystem, ExternalMirrorMode, ExternalTextureBinding, ExternalTextureQuery,
    PluginCanvas, SkiaTableRegistry, SkiaTableSystem, TextureFilter, TextureRects,
};
use nativeview_engine::LayoutRect;
use nativeview_media_fit::{compute_placement, ImageFit};
use nativeview_resources::external_frame::ExternalSourceHandle;
use nativeview_store::{NodeId, NodeStore, NvTable, TableSlot};

pub use nativeview_gpu_canvas::surface::{
    cpu_rgba_lease, gpu_surface_texture_id, gpu_surface_view, GpuSurface, GpuSurfaceFrameHub,
    GpuSurfaceModifier, GpuSurfaceValue, GPU_SURFACE_TEXTURE_TAG,
};

/// Lock-free [`SkiaTableSystem`] binding [`GpuSurface`] nodes straight to Skia's external-texture
/// compositor (`CVMetalTextureCache` zero-copy on Metal, direct CPU map on headless surfaces).
#[derive(Debug, Default, Clone)]
pub struct GpuSurfaceSkiaSystem {
    hub: Option<Arc<GpuSurfaceFrameHub>>,
}

impl GpuSurfaceSkiaSystem {
    /// Creates a [`GpuSurfaceSkiaSystem`] resolving textures from the backend's registered
    /// [`ExternalFrameSource`](nativeview_resources::external_frame::ExternalFrameSource)s.
    #[must_use]
    #[inline]
    pub const fn new() -> Self {
        Self { hub: None }
    }

    /// Creates a [`GpuSurfaceSkiaSystem`] holding a strong reference to `hub`.
    #[must_use]
    #[inline]
    pub fn with_hub(hub: Arc<GpuSurfaceFrameHub>) -> Self {
        Self { hub: Some(hub) }
    }
}

impl CompositorTableSystem for GpuSurfaceSkiaSystem {
    #[inline]
    fn slot(&self) -> TableSlot {
        GpuSurface::slot()
    }

    fn reset(&self) {
        // Do NOT clear `self.hub` on single-window reset; sibling windows may share the hub.
        let _ = &self.hub;
    }
}

impl SkiaTableSystem for GpuSurfaceSkiaSystem {
    #[inline]
    fn paint(&self, _store: &NodeStore, _node: NodeId, _target: &PluginCanvas<'_>) -> bool {
        false
    }

    #[inline]
    fn is_external_texture_system(&self) -> bool {
        true
    }

    #[inline]
    fn external_texture(
        &self,
        store: &NodeStore,
        node: NodeId,
        rect: LayoutRect,
        query: &mut ExternalTextureQuery<'_>,
    ) -> Option<ExternalTextureBinding> {
        let row = store.try_row::<GpuSurface>(node)?;
        let texture_id = gpu_surface_texture_id(row.surface_id().0);
        if !texture_id.is_valid() {
            return None;
        }
        let (eff_w, eff_h) = query.acquire_oriented_size(texture_id, None)?;
        let p = compute_placement(
            rect.x,
            rect.y,
            rect.width,
            rect.height,
            eff_w as f32,
            eff_h as f32,
            ImageFit::Contain,
        )?;
        Some(ExternalTextureBinding {
            texture_id,
            rects: TextureRects {
                src: [p.src_x, p.src_y, p.src_w, p.src_h],
                dst: [p.dst_x, p.dst_y, p.dst_w, p.dst_h],
            },
            filter: TextureFilter::Linear,
            mirror: ExternalMirrorMode::Auto,
            quarter_turns: None,
        })
    }
}

/// Registers [`GpuSurfaceSkiaSystem`] and `hub` onto `registry` and wires Skia's shared
/// `CosmicTextEngine` into `nativeview-gpu-canvas` so GPU canvas labels avoid a second OS font scan.
pub fn register_gpu_surface_skia(
    registry: &mut SkiaTableRegistry,
    hub: Arc<GpuSurfaceFrameHub>,
) -> ExternalSourceHandle {
    let _ = crate::install_shared_font_provider();
    registry.register(GpuSurfaceSkiaSystem::with_hub(Arc::clone(&hub)));
    registry.register_external_frame_source(hub)
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_store::ChangeSet;

    #[test]
    fn gpu_surface_skia_system_binds_contain_rect_and_preserves_shared_hub_on_reset() {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let unbound = tx.create();
        let bound = tx.create();
        tx.set_children(NodeId::ROOT, &[unbound, bound]);
        tx.edit::<GpuSurface>(unbound).surface_id(nativeview_gpu_canvas::GpuSurfaceId(0));
        tx.edit::<GpuSurface>(bound).surface_id(nativeview_gpu_canvas::GpuSurfaceId(3)).frame_rev(2);
        let mut changes = ChangeSet::default();
        tx.commit_into(&mut changes);

        let hub = Arc::new(GpuSurfaceFrameHub::new());
        let lease = cpu_rgba_lease(3, 2, 1, 1, vec![0u8; 8]).expect("valid lease");
        assert!(hub.publish_surface(3, lease));

        let sys = GpuSurfaceSkiaSystem::with_hub(Arc::clone(&hub));
        assert!(sys.is_external_texture_system());
        let rect = LayoutRect {
            x: 0.0,
            y: 0.0,
            width: 100.0,
            height: 100.0,
        };
        let mut q = ExternalTextureQuery::fixed_size(200, 100);
        assert_eq!(sys.external_texture(&store, unbound, rect, &mut q), None);

        let binding = sys
            .external_texture(&store, bound, rect, &mut q)
            .expect("binding for bound surface");
        assert_eq!(binding.texture_id, gpu_surface_texture_id(3));
        assert_eq!(binding.filter, TextureFilter::Linear);
        assert_eq!(binding.rects.dst, [0.0, 25.0, 100.0, 50.0]);

        // Reset must not wipe frames held by a shared hub.
        sys.reset();
        assert!(hub.acquire_latest_surface(3).is_some());
    }
}
