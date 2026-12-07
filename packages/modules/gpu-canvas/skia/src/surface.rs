//! Declarative GPU external-texture table (`GpuSurface`), lock-free [`GpuSurfaceFrameHub`],
//! and [`GpuSurfaceSkiaSystem`] connecting `wgpu` / GPU producers straight into Skia's
//! `SkiaTableSystem::external_texture` compositor.

use std::sync::{Arc, OnceLock};

use nativeview_abi::external_frame::{NvFramePlane, NV_VIDEO_FRAME_MAX_PLANES};
use nativeview_backend_skia::{
    ExternalMirrorMode, ExternalTextureBinding, ExternalTextureQuery, PluginCanvas,
    SkiaTableRegistry, SkiaTableSystem, TextureFilter, TextureRects,
};
use nativeview_engine::LayoutRect;
use nativeview_media_fit::{compute_placement, ImageFit};
use nativeview_resources::external_frame::{
    CpuFrameDesc, ExternalFrameHub, ExternalFrameLease, ExternalFrameSource, ExternalSourceHandle,
    ExternalTextureId, FrameColorRange, FrameColorSpace, FramePixelFormat, FrameTransfer,
    FrameWakeFn, LatestFrameSlot,
};
use nativeview_store::{NodeId, NodeStore, NvTable, TableSlot};
use nativeview_style::TypedStyle;
use nativeview_view::{Modifier, MountCx, Node};

/// High-bit namespace tag isolating `GpuSurface` [`ExternalTextureId`]s from video/camera IDs.
pub const GPU_SURFACE_TEXTURE_TAG: u64 = 0x4750_5500_0000_0000;

/// Maps a non-zero `surface_id` to its namespaced [`ExternalTextureId`] (`0` -> `NONE`).
#[must_use]
#[inline]
pub const fn gpu_surface_texture_id(surface_id: u32) -> ExternalTextureId {
    if surface_id == 0 {
        ExternalTextureId::NONE
    } else {
        ExternalTextureId::new(GPU_SURFACE_TEXTURE_TAG | (surface_id as u64))
    }
}

/// Declarative `NvTable` row (`"nv.gpu_surface"`) binding a UI node directly to a live
/// GPU external-texture surface without touching `Image` or `ImageCache`.
#[derive(NvTable)]
#[nv_table(
    name = "nv.gpu_surface",
    storage = "sparse",
    flags = "publish",
    priority = 120
)]
pub struct GpuSurface {
    /// Non-zero producer surface identifier mapped via [`gpu_surface_texture_id`].
    #[effect(realize, paint)]
    #[default(0u32)]
    pub surface_id: u32,
    /// Monotonic frame revision incremented on publish to trigger repaint when needed.
    #[effect(paint)]
    #[default(0u32)]
    pub frame_rev: u32,
}

/// Shared lock-free hub holding the latest [`ExternalFrameLease`] per `surface_id`.
#[derive(Debug, Default)]
pub struct GpuSurfaceFrameHub {
    inner: ExternalFrameHub,
}

impl GpuSurfaceFrameHub {
    /// Returns the process-wide shared hub for desktop hosts.
    #[must_use]
    pub fn shared() -> Arc<Self> {
        static SHARED: OnceLock<Arc<GpuSurfaceFrameHub>> = OnceLock::new();
        Arc::clone(SHARED.get_or_init(|| Arc::new(Self::new())))
    }

    /// Creates a new isolated [`GpuSurfaceFrameHub`].
    #[must_use]
    pub fn new() -> Self {
        Self {
            inner: ExternalFrameHub::new(),
        }
    }

    /// Creates a new [`GpuSurfaceFrameHub`] invoking `waker` whenever a new frame is published.
    #[must_use]
    pub fn with_waker(waker: FrameWakeFn) -> Self {
        Self {
            inner: ExternalFrameHub::with_waker(waker),
        }
    }

    /// Returns the underlying [`ExternalFrameHub`].
    #[inline]
    pub fn inner(&self) -> &ExternalFrameHub {
        &self.inner
    }

    /// Replaces or clears the optional wake callback fired on frame publish.
    pub fn bind_waker(&self, waker: Option<FrameWakeFn>) {
        self.inner.bind_waker(waker);
    }

    /// Returns or creates the [`LatestFrameSlot`] for `surface_id` (`None` when `surface_id == 0`).
    #[must_use]
    pub fn surface_slot(&self, surface_id: u32) -> Option<Arc<LatestFrameSlot>> {
        self.inner
            .get_or_create_slot(gpu_surface_texture_id(surface_id))
    }

    /// Publishes the latest rendered GPU or CPU [`ExternalFrameLease`] for `surface_id`.
    pub fn publish_surface(&self, surface_id: u32, lease: ExternalFrameLease) -> bool {
        self.inner
            .publish(gpu_surface_texture_id(surface_id), lease)
    }

    /// Acquires the most recently published [`ExternalFrameLease`] for `surface_id`.
    #[must_use]
    pub fn acquire_latest_surface(&self, surface_id: u32) -> Option<ExternalFrameLease> {
        self.inner
            .acquire_latest(gpu_surface_texture_id(surface_id))
    }

    /// Removes `surface_id`'s slot and drops any retained frame lease.
    pub fn remove_surface(&self, surface_id: u32) -> bool {
        self.inner.remove(gpu_surface_texture_id(surface_id))
    }

    /// Clears all buffered GPU surface frame slots.
    pub fn clear(&self) {
        self.inner.clear();
    }
}

impl ExternalFrameSource for GpuSurfaceFrameHub {
    #[inline]
    fn acquire_latest(&self, id: ExternalTextureId) -> Option<ExternalFrameLease> {
        self.inner.acquire_latest(id)
    }
}

/// Lock-free [`SkiaTableSystem`] binding [`GpuSurface`] nodes straight to Skia's external-texture
/// compositor (`CVMetalTextureCache` zero-copy on Metal, direct CPU map on headless surfaces).
#[derive(Debug, Default, Clone)]
pub struct GpuSurfaceSkiaSystem {
    hub: Option<Arc<GpuSurfaceFrameHub>>,
}

impl GpuSurfaceSkiaSystem {
    /// Creates a [`GpuSurfaceSkiaSystem`] resolving textures from the backend's registered
    /// [`ExternalFrameSource`]s.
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

impl SkiaTableSystem for GpuSurfaceSkiaSystem {
    #[inline]
    fn slot(&self) -> TableSlot {
        GpuSurface::slot()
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
    fn external_texture(
        &self,
        store: &NodeStore,
        node: NodeId,
        rect: LayoutRect,
        query: &mut ExternalTextureQuery<'_>,
    ) -> Option<ExternalTextureBinding> {
        let row = store.try_row::<GpuSurface>(node)?;
        let texture_id = gpu_surface_texture_id(row.surface_id());
        if !texture_id.is_valid() {
            return None;
        }
        let (eff_w, eff_h) = query.acquire_oriented_size(texture_id, None)?;
        let p = compute_placement(
            rect.x,
            rect.y,
            rect.width,
            rect.height,
            eff_w,
            eff_h,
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

    fn reset(&self) {
        // Do NOT clear `self.hub` on single-window reset; sibling windows may share the hub.
        let _ = &self.hub;
    }
}

/// Registers [`GpuSurfaceSkiaSystem`] and `hub` onto `registry`.
pub fn register_gpu_surface_skia(
    registry: &mut SkiaTableRegistry,
    hub: Arc<GpuSurfaceFrameHub>,
) -> ExternalSourceHandle {
    registry.register(GpuSurfaceSkiaSystem::with_hub(Arc::clone(&hub)));
    registry.register_external_frame_source(hub)
}

/// [`Modifier`] attaching a [`GpuSurface`] row `(surface_id, frame_rev)` directly to a [`Node`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GpuSurfaceModifier {
    /// Non-zero GPU surface identifier.
    pub surface_id: u32,
    /// Frame revision counter.
    pub frame_rev: u32,
}

impl Modifier for GpuSurfaceModifier {
    fn apply(self, cx: &mut MountCx<'_>, node: NodeId) {
        cx.tx
            .edit::<GpuSurface>(node)
            .surface_id(self.surface_id)
            .frame_rev(self.frame_rev);
    }
}

/// Builds a full-bleed NativeView [`Node`] bound directly to GPU external surface `surface_id`.
#[must_use]
pub fn gpu_surface_view(surface_id: u32, frame_rev: u32, test_id: &'static str) -> Node {
    Node::new()
        .test_id(test_id)
        .with(GpuSurfaceModifier {
            surface_id,
            frame_rev,
        })
        .style(|| TypedStyle::new().width_pct(100.0).height_pct(100.0))
}

/// Constructs a safe CPU-backed [`ExternalFrameLease`] from tight straight-alpha RGBA8888 bytes
/// (used as a fallback when no zero-copy GPU external texture backing is available).
pub fn cpu_rgba_lease(
    surface_id: u32,
    width: u32,
    height: u32,
    frame_seq: u64,
    rgba: Vec<u8>,
) -> Result<ExternalFrameLease, String> {
    let stride_bytes = width
        .checked_mul(4)
        .ok_or_else(|| "cpu_rgba_lease width * 4 overflow".to_owned())?;
    let mut planes = [NvFramePlane::default(); NV_VIDEO_FRAME_MAX_PLANES];
    planes[0] = NvFramePlane {
        offset: 0,
        stride_bytes,
        pixel_stride: 4,
        _pad: 0,
    };
    let desc = CpuFrameDesc {
        width,
        height,
        pixel_format: FramePixelFormat::Rgba8,
        color_space: FrameColorSpace::Srgb,
        transfer: FrameTransfer::Srgb,
        color_range: FrameColorRange::Full,
        rotation_deg: 0,
        mirrored: false,
        source_id: surface_id,
        timestamp_ns: frame_seq.saturating_mul(16_666_667),
        frame_seq,
        planes,
    };
    ExternalFrameLease::from_cpu_buffer(desc, rgba.into_boxed_slice())
        .map_err(|e| format!("ExternalFrameLease::from_cpu_buffer failed: {e:?}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_store::ChangeSet;

    #[test]
    fn gpu_surface_frame_hub_publishes_acquires_and_removes_leases() {
        let hub = GpuSurfaceFrameHub::new();
        assert_eq!(gpu_surface_texture_id(0), ExternalTextureId::NONE);
        assert!(gpu_surface_texture_id(7).is_valid());
        assert!(hub.acquire_latest_surface(7).is_none());

        let rgba = vec![255u8; 4 * 2 * 4];
        let lease = cpu_rgba_lease(7, 4, 2, 1, rgba).expect("valid CPU RGBA lease");
        assert!(hub.publish_surface(7, lease));
        let acquired = hub.acquire_latest_surface(7).expect("published lease");
        assert_eq!(acquired.frame().width, 4);
        assert_eq!(acquired.frame().height, 2);
        assert_eq!(acquired.frame().frame_seq, 1);

        // Zero surface_id is rejected cleanly.
        let zero_lease = cpu_rgba_lease(0, 2, 2, 1, vec![0u8; 16]).expect("valid lease");
        assert!(!hub.publish_surface(0, zero_lease));

        assert!(hub.remove_surface(7));
        assert!(hub.acquire_latest_surface(7).is_none());
        assert!(!hub.remove_surface(7));
    }

    #[test]
    fn gpu_surface_skia_system_binds_contain_rect_and_preserves_shared_hub_on_reset() {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let unbound = tx.create();
        let bound = tx.create();
        tx.set_children(NodeId::ROOT, &[unbound, bound]);
        tx.edit::<GpuSurface>(unbound).surface_id(0);
        tx.edit::<GpuSurface>(bound).surface_id(3).frame_rev(2);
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
