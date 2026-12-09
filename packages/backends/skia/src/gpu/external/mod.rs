//! Generic Skia external-texture cache, CPU raster fallback, async GPU retirement ring, and
//! unified plugin-op dispatch seam (`ExternalTextureBinding` bypasses `PluginPictureCache`).
//!
//! GPU-imported `skia_safe::Image`s, native texture handles, and `ExternalFrameLease`s live
//! strictly inside [`ExternalTextureCache`] (owned by `SkiaRendererCaches`) and are evicted on
//! `SkiaRendererCaches::evict_gpu_entries` (`[INV:gpu-context-loss-drop-order]`).

use nativeview_engine::LayoutRect;
#[cfg(any(all(feature = "skia-metal", any(target_os = "macos", target_os = "ios")), all(feature = "skia-d3d", target_os = "windows"), feature = "skia-vulkan"))]
use nativeview_resources::external_frame::{FrameBackingKind, FramePixelFormat, FrameTransfer};
use nativeview_resources::external_frame::{with_decoded_cpu_frame, CpuPixelLayout, ExternalFrame, ExternalFrameLease, ExternalFrameRegistry, ExternalTextureId};
#[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
use skia_safe::gpu::{self, DirectContext};
#[cfg(any(all(feature = "skia-metal", any(target_os = "macos", target_os = "ios")), all(feature = "skia-d3d", target_os = "windows"), feature = "skia-vulkan"))]
use skia_safe::ColorSpace;
use skia_safe::{canvas::SrcRectConstraint, images, AlphaType, Canvas, ColorType, CubicResampler, Data, FilterMode, Image, ImageInfo, MipmapMode, Paint, Rect, SamplingOptions};

#[cfg(any(all(feature = "skia-metal", any(target_os = "macos", target_os = "ios")), all(feature = "skia-d3d", target_os = "windows"), feature = "skia-vulkan"))]
mod color;
#[cfg(all(feature = "skia-d3d", target_os = "windows"))]
pub(crate) mod d3d12;
#[cfg(all(feature = "skia-metal", any(target_os = "macos", target_os = "ios")))]
pub(crate) mod metal;
#[cfg(feature = "skia-vulkan")]
pub(crate) mod vulkan;
#[cfg(test)]
mod tests;

#[cfg(any(all(feature = "skia-metal", any(target_os = "macos", target_os = "ios")), all(feature = "skia-d3d", target_os = "windows"), feature = "skia-vulkan"))]
pub(crate) use self::color::resolve_frame_color_space;
#[cfg(any(all(feature = "skia-metal", any(target_os = "macos", target_os = "ios")), all(feature = "skia-d3d", target_os = "windows"), feature = "skia-vulkan"))]
use self::color::blit_gpu_texture_to_rt;
#[cfg(all(feature = "skia-d3d", target_os = "windows"))]
use self::d3d12::{import_d3d12_frame, D3d12DeviceHandle, D3d12TextureHandles};
#[cfg(all(feature = "skia-metal", any(target_os = "macos", target_os = "ios")))]
use self::metal::{import_metal_frame, MetalDeviceHandle, MetalTextureCacheOwner, MetalTextureHandles};
#[cfg(feature = "skia-vulkan")]
use self::vulkan::{import_vulkan_frame, VulkanExternalContext, VulkanTextureHandles};
use super::renderer_cache::SkiaRendererCaches;
use super::skia_primitives::{apply_clip, rect_is_valid};
use crate::table_system::{ExternalTextureBinding, TextureFilter, TextureRects};

const MAX_EXTERNAL_TEXTURES: usize = 32;
const STALE_EXTERNAL_TEXTURE_FRAMES: u64 = 2;

/// Platform-agnostic owned native GPU handles retained strictly after `skia_safe::Image` drops
/// and strictly before `ExternalFrameLease` drops (`[INV:gpu-context-loss-drop-order]`).
pub(crate) enum GpuTextureHandles {
    None,
    #[cfg(all(feature = "skia-metal", any(target_os = "macos", target_os = "ios")))]
    Metal { _handles: MetalTextureHandles },
    #[cfg(all(feature = "skia-d3d", target_os = "windows"))]
    D3d12 { _handles: D3d12TextureHandles },
    #[cfg(feature = "skia-vulkan")]
    Vulkan { _handles: VulkanTextureHandles },
}

impl GpuTextureHandles {
    #[inline]
    fn is_some(&self) -> bool {
        !matches!(self, Self::None)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct FrameStamp {
    frame_seq: u64,
    raw_handle: u64,
    aux_handle: u64,
    width: u32,
    height: u32,
    context_tag: u32,
    pixel_format: u8,
    color_space: u8,
    color_range: u8,
    transfer: u8,
    backing_kind: u8,
    dst_untagged: u8,
}

const _: () = assert!(std::mem::size_of::<FrameStamp>() == 48);

impl FrameStamp {
    #[inline]
    fn from_frame(f: &ExternalFrame, context_tag: u32, dst_untagged: bool) -> Self {
        Self {
            frame_seq: f.frame_seq,
            raw_handle: f.raw_handle,
            aux_handle: f.aux_handle,
            width: f.width,
            height: f.height,
            context_tag,
            pixel_format: f.pixel_format,
            color_space: f.color_space,
            color_range: f.color_range,
            transfer: f.transfer,
            backing_kind: f.backing_kind,
            dst_untagged: u8::from(dst_untagged),
        }
    }
}

struct CachedExternalTexture {
    texture_id: ExternalTextureId,
    stamp: FrameStamp,
    gpu_backed: bool,
    #[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
    is_yuva: bool,
    #[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
    use_rt_mipmap_blit: bool,
    #[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
    mipmap_upgrade_failed: bool,
    last_seen_frame: u64,
    last_used_seq: u64,
    last_gpu_ticket: u64,
    // Drop order [INV:gpu-context-loss-drop-order]: Skia Image -> native handles -> ExternalFrameLease.
    image: Image,
    _gpu_handles: GpuTextureHandles,
    _lease: Option<ExternalFrameLease>,
}

pub(crate) struct RetiredExternalTexture {
    #[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
    retire_after_ticket: u64,
    // Drop order: native handles strictly BEFORE ExternalFrameLease.
    _gpu_handles: GpuTextureHandles,
    _lease: Option<ExternalFrameLease>,
}

const _: () = {
    fn assert_send<T: Send>() {}
    let _ = assert_send::<GpuTextureHandles>;
    let _ = assert_send::<RetiredExternalTexture>;
};

/// Per-presenter cache of live external-texture `skia_safe::Image` imports, async GPU retirement
/// ring, and held frame leases.
pub(crate) struct ExternalTextureCache {
    // Drop order: active & retired entries strictly BEFORE native caches and device handles.
    entries: Vec<CachedExternalTexture>,
    retired: Vec<RetiredExternalTexture>,
    decode_scratch: Vec<u8>,
    frame_counter: u64,
    use_seq: u64,
    active_gpu_ticket: u64,
    completed_gpu_ticket: u64,
    #[cfg(all(feature = "skia-metal", any(target_os = "macos", target_os = "ios")))]
    metal_cache_dirty: bool,
    #[cfg(all(feature = "skia-metal", any(target_os = "macos", target_os = "ios")))]
    metal_cache: Option<MetalTextureCacheOwner>,
    #[cfg(all(feature = "skia-metal", any(target_os = "macos", target_os = "ios")))]
    metal_device: Option<MetalDeviceHandle>,
    #[cfg(all(feature = "skia-d3d", target_os = "windows"))]
    d3d12_device: Option<D3d12DeviceHandle>,
    #[cfg(feature = "skia-vulkan")]
    vulkan_ctx: Option<VulkanExternalContext>,
}

impl ExternalTextureCache {
    pub(crate) fn new() -> Self {
        Self {
            entries: Vec::new(), retired: Vec::new(), decode_scratch: Vec::new(),
            frame_counter: 0, use_seq: 0, active_gpu_ticket: 0, completed_gpu_ticket: 0,
            #[cfg(all(feature = "skia-metal", any(target_os = "macos", target_os = "ios")))]
            metal_cache_dirty: false,
            #[cfg(all(feature = "skia-metal", any(target_os = "macos", target_os = "ios")))]
            metal_cache: None,
            #[cfg(all(feature = "skia-metal", any(target_os = "macos", target_os = "ios")))]
            metal_device: None,
            #[cfg(all(feature = "skia-d3d", target_os = "windows"))]
            d3d12_device: None,
            #[cfg(feature = "skia-vulkan")]
            vulkan_ctx: None,
        }
    }

    #[cfg(all(feature = "skia-metal", any(target_os = "macos", target_os = "ios")))]
    pub(crate) fn set_metal_device(&mut self, device: MetalDeviceHandle) {
        let same = self.metal_device.as_ref().is_some_and(|cur| {
            objc2::rc::Retained::as_ptr(cur) == objc2::rc::Retained::as_ptr(&device)
        });
        if !same {
            self.evict_gpu();
            self.metal_device = Some(device);
        }
    }

    #[cfg(all(feature = "skia-d3d", target_os = "windows"))]
    pub(crate) fn set_d3d12_device(&mut self, device: D3d12DeviceHandle) {
        if !self.d3d12_device.as_ref().is_some_and(|c| c.raw_device_ptr() == device.raw_device_ptr()) {
            self.evict_gpu();
            self.d3d12_device = Some(device);
        }
    }

    #[cfg(feature = "skia-vulkan")]
    pub(crate) fn set_vulkan_context(&mut self, ctx: VulkanExternalContext) {
        if !self.vulkan_ctx.as_ref().is_some_and(|c| c.device.handle() == ctx.device.handle()) {
            self.evict_gpu();
            self.vulkan_ctx = Some(ctx);
        }
    }

    #[inline]
    pub(crate) fn begin_frame(&mut self) {
        self.frame_counter = self.frame_counter.saturating_add(1);
    }

    #[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
    #[inline]
    pub(crate) fn sync_gpu_frame(&mut self, active_ticket: u64, completed_ticket: u64) {
        self.active_gpu_ticket = active_ticket;
        self.retire_completed(completed_ticket);
    }

    #[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
    #[inline]
    pub(crate) fn retire_completed(&mut self, completed_ticket: u64) {
        self.completed_gpu_ticket = self.completed_gpu_ticket.max(completed_ticket);
        if !self.retired.is_empty() {
            let done = self.completed_gpu_ticket;
            self.retired.retain(|r| r.retire_after_ticket > done);
        }
    }

    #[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
    pub(crate) fn drain_retired_for_commit(&mut self) -> Vec<RetiredExternalTexture> {
        if self.retired.is_empty() { return Vec::new(); }
        #[cfg(all(feature = "skia-metal", any(target_os = "macos", target_os = "ios")))]
        { self.metal_cache_dirty = true; }
        std::mem::take(&mut self.retired)
    }

    #[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
    pub(crate) fn requeue_retired(&mut self, batch: Vec<RetiredExternalTexture>) {
        if self.retired.is_empty() { self.retired = batch; } else { self.retired.extend(batch); }
    }

    #[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
    pub(crate) fn finish_gpu_frame(&mut self, completed_ticket: u64) {
        let had_retired = !self.retired.is_empty();
        self.retire_completed(completed_ticket);
        #[cfg(all(feature = "skia-metal", any(target_os = "macos", target_os = "ios")))]
        if (!self.entries.is_empty() || had_retired || self.metal_cache_dirty)
            && let Some(cache) = self.metal_cache.as_ref()
        {
            cache.flush();
            self.metal_cache_dirty = false;
        }
        #[cfg(not(all(feature = "skia-metal", any(target_os = "macos", target_os = "ios"))))]
        let _ = had_retired;
    }

    pub(crate) fn sweep_unseen(&mut self) {
        let now = self.frame_counter;
        let mut i = self.entries.len();
        while i > 0 {
            i -= 1;
            if now.saturating_sub(self.entries[i].last_seen_frame) >= STALE_EXTERNAL_TEXTURE_FRAMES {
                let evicted = self.entries.swap_remove(i);
                self.retire_entry(evicted);
            }
        }
    }

    pub(crate) fn evict_texture(&mut self, texture_id: ExternalTextureId) {
        let mut i = self.entries.len();
        while i > 0 {
            i -= 1;
            if self.entries[i].texture_id == texture_id {
                let evicted = self.entries.swap_remove(i);
                self.retire_entry(evicted);
            }
        }
    }

    fn retire_entry(&mut self, entry: CachedExternalTexture) {
        let CachedExternalTexture { gpu_backed, last_gpu_ticket, image, _gpu_handles, _lease, .. } = entry;
        drop(image);
        if gpu_backed && last_gpu_ticket > self.completed_gpu_ticket && (_gpu_handles.is_some() || _lease.is_some()) {
            self.retired.push(RetiredExternalTexture {
                #[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
                retire_after_ticket: last_gpu_ticket,
                _gpu_handles,
                _lease,
            });
        }
    }

    fn clear_native_caches(&mut self) {
        #[cfg(all(feature = "skia-metal", any(target_os = "macos", target_os = "ios")))]
        {
            self.metal_cache = None;
            self.metal_cache_dirty = false;
        }
    }

    pub(crate) fn evict_gpu(&mut self) {
        self.entries.retain(|e| !e.gpu_backed && e.stamp.context_tag == 0);
        self.retired.clear();
        self.clear_native_caches();
    }

    pub(crate) fn release_scratch(&mut self) { self.decode_scratch = Vec::new(); }

    pub(crate) fn clear(&mut self) {
        self.entries.clear();
        self.retired.clear();
        self.decode_scratch = Vec::new();
        self.clear_native_caches();
    }

    #[cfg(all(test, feature = "skia-metal", target_os = "macos"))]
    pub(crate) fn retired_len(&self) -> usize { self.retired.len() }
    #[cfg(test)] pub(crate) fn entries_len(&self) -> usize { self.entries.len() }
    #[cfg(test)] pub(crate) fn has_texture(&self, id: ExternalTextureId) -> bool { self.entries.iter().any(|e| e.texture_id == id) }
    #[cfg(all(test, any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d")))]
    pub(crate) fn entry_flags(&self, id: ExternalTextureId) -> Option<(bool, bool, bool, bool)> {
        self.entries.iter().find(|e| e.texture_id == id).map(|e| (e.gpu_backed, e.is_yuva, e.image.has_mipmaps(), e.mipmap_upgrade_failed))
    }
    #[cfg(all(test, any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d")))]
    pub(crate) fn try_upgrade_with_for_test(&mut self, id: ExternalTextureId, needs_mipmaps: bool, f: impl FnOnce(&Image) -> Option<Image>) -> Option<bool> {
        self.entries.iter_mut().find(|e| e.texture_id == id).map(|e| maybe_upgrade_entry_mipmaps_with(e, needs_mipmaps, f))
    }

    #[cfg(any(
        all(feature = "skia-metal", any(target_os = "macos", target_os = "ios")),
        all(feature = "skia-d3d", target_os = "windows"),
        feature = "skia-vulkan"
    ))]
    fn try_import_gpu(
        &mut self,
        context_tag: u32,
        dc: &mut DirectContext,
        lease: &ExternalFrameLease,
    ) -> Option<(Image, GpuTextureHandles, bool)> {
        if context_tag == 0 || dc.abandoned() {
            return None;
        }
        #[cfg(all(feature = "skia-metal", any(target_os = "macos", target_os = "ios")))]
        if let Some(device) = self.metal_device.clone() {
            if self.metal_cache.as_ref().is_none_or(|c| !c.matches(context_tag, &device)) {
                if self.metal_cache.is_some() { self.evict_gpu(); }
                self.metal_cache = MetalTextureCacheOwner::new(context_tag, device);
            }
            if let Some(cache_owner) = self.metal_cache.as_mut()
                && let Some((image, _handles, is_yuva)) = import_metal_frame(cache_owner, dc, lease)
            {
                return Some((image, GpuTextureHandles::Metal { _handles }, is_yuva));
            }
        }
        #[cfg(all(feature = "skia-d3d", target_os = "windows"))]
        if let Some(device) = self.d3d12_device.as_ref()
            && let Some((image, _handles)) = import_d3d12_frame(device, dc, lease)
        {
            return Some((image, GpuTextureHandles::D3d12 { _handles }, false));
        }
        #[cfg(feature = "skia-vulkan")]
        if let Some(vk_ctx) = self.vulkan_ctx.as_ref()
            && let Some((image, _handles)) = import_vulkan_frame(vk_ctx, dc, lease)
        {
            return Some((image, GpuTextureHandles::Vulkan { _handles }, false));
        }
        None
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn resolve_texture(
        &mut self,
        texture_id: ExternalTextureId,
        lease: ExternalFrameLease,
        context_tag: u32,
        dst_untagged: bool,
        needs_mipmaps: bool,
        #[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
        mut direct_context: Option<&mut DirectContext>,
    ) -> Option<(Image, bool)> {
        let stamp = FrameStamp::from_frame(lease.frame(), context_tag, dst_untagged);
        self.use_seq = self.use_seq.saturating_add(1);
        let (use_seq, frame_now, gpu_ticket) = (self.use_seq, self.frame_counter, self.active_gpu_ticket);
        if let Some(hit) = self.entries.iter_mut().find(|e| e.texture_id == texture_id && e.stamp == stamp) {
            hit.last_seen_frame = frame_now;
            hit.last_used_seq = use_seq;
            hit.last_gpu_ticket = gpu_ticket;
            #[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
            let allow_mipmaps = maybe_upgrade_entry_mipmaps(hit, needs_mipmaps, direct_context);
            #[cfg(not(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d")))]
            let allow_mipmaps = true;
            return Some((hit.image.clone(), allow_mipmaps));
        }
        self.evict_texture(texture_id);

        #[cfg(any(
            all(feature = "skia-metal", any(target_os = "macos", target_os = "ios")),
            all(feature = "skia-d3d", target_os = "windows"),
            feature = "skia-vulkan"
        ))]
        if let Some(dc) = direct_context.as_deref_mut()
            && let Some((mut image, handles, mut is_yuva)) = self.try_import_gpu(context_tag, dc, &lease)
        {
            let mut use_rt_mipmap_blit = matches!(
                (lease.frame().backing_kind_enum(), lease.frame().pixel_format_enum()),
                (Some(FrameBackingKind::AndroidHardwareBuffer), _)
                    | (Some(FrameBackingKind::DmaBuf), Some(FramePixelFormat::Nv12 | FramePixelFormat::P010 | FramePixelFormat::Yuv420_888))
            );
            if dst_untagged
                && matches!(
                    lease.frame().transfer_enum(),
                    Some(FrameTransfer::Pq | FrameTransfer::Hlg | FrameTransfer::Linear)
                )
                && image.color_space().is_some()
                && let Some(converted) = blit_gpu_texture_to_rt(dc, &image, Some(ColorSpace::new_srgb()), needs_mipmaps)
            {
                image = converted;
                is_yuva = false;
                use_rt_mipmap_blit = false;
            }
            let mut entry = CachedExternalTexture {
                texture_id, stamp, gpu_backed: true, is_yuva, use_rt_mipmap_blit, mipmap_upgrade_failed: false,
                last_seen_frame: frame_now, last_used_seq: use_seq, last_gpu_ticket: gpu_ticket,
                image, _gpu_handles: handles, _lease: Some(lease),
            };
            let allow_mipmaps = maybe_upgrade_entry_mipmaps(&mut entry, needs_mipmaps, Some(dc));
            let out = entry.image.clone();
            self.push_entry(entry);
            return Some((out, allow_mipmaps));
        }

        let raster = with_decoded_cpu_frame(&lease, &mut self.decode_scratch, |px| {
            let (ct, at) = match px.layout {
                CpuPixelLayout::Bgra8Premul => (ColorType::BGRA8888, AlphaType::Premul),
                CpuPixelLayout::Rgba8Premul => (ColorType::RGBA8888, AlphaType::Premul),
                CpuPixelLayout::Bgra8Opaque => (ColorType::BGRA8888, AlphaType::Opaque),
            };
            let dims = (i32::try_from(px.width).ok()?, i32::try_from(px.height).ok()?);
            images::raster_from_data(&ImageInfo::new(dims, ct, at, None), Data::new_copy(px.bytes), px.stride)
        })?;

        #[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
        let (image, gpu_backed) = if context_tag != 0
            && let Some(dc) = direct_context
            && !dc.abandoned()
            && let Some(tex) = gpu::images::texture_from_image(
                dc, &raster, if needs_mipmaps { gpu::Mipmapped::Yes } else { gpu::Mipmapped::No }, gpu::Budgeted::Yes,
            )
        { (tex, true) } else { (raster, false) };
        #[cfg(not(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d")))]
        let (image, gpu_backed) = {
            let _ = needs_mipmaps;
            (raster, false)
        };

        let out = image.clone();
        self.push_entry(CachedExternalTexture {
            texture_id, stamp, gpu_backed,
            #[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
            is_yuva: false,
            #[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
            use_rt_mipmap_blit: false,
            #[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
            mipmap_upgrade_failed: false,
            last_seen_frame: frame_now, last_used_seq: use_seq, last_gpu_ticket: gpu_ticket, image,
            _gpu_handles: GpuTextureHandles::None, _lease: None,
        });
        Some((out, true))
    }

    fn push_entry(&mut self, entry: CachedExternalTexture) {
        if self.entries.len() >= MAX_EXTERNAL_TEXTURES
            && let Some((oldest_idx, _)) = self.entries.iter().enumerate().min_by_key(|(_, e)| e.last_used_seq)
        {
            let evicted = self.entries.swap_remove(oldest_idx);
            self.retire_entry(evicted);
        }
        self.entries.push(entry);
    }
}

#[inline]
fn ctm_sampling_flags(
    canvas: &Canvas, dst_w: f32, dst_h: f32, src_w: f32, src_h: f32, allow_exact: bool,
) -> (bool, bool) {
    let m = canvas.local_to_device();
    let (m00, m10, m01, m11) = (m.rc(0, 0), m.rc(1, 0), m.rc(0, 1), m.rc(1, 1));
    let (m30, m31, m33) = (m.rc(3, 0), m.rc(3, 1), m.rc(3, 3));
    let (dst_phys_w, dst_phys_h) = (dst_w * m00.hypot(m10), dst_h * m01.hypot(m11));
    if !dst_phys_w.is_finite() || !dst_phys_h.is_finite() || dst_phys_w <= 1e-4 || dst_phys_h <= 1e-4 {
        return (false, false);
    }
    let no_persp = m30.abs() < 1e-4 && m31.abs() < 1e-4 && (m33 - 1.0).abs() < 1e-4;
    let axis_pos = no_persp && m10.abs() < 1e-4 && m01.abs() < 1e-4 && m00 > 0.0 && m11 > 0.0;
    let is_exact = allow_exact
        && axis_pos
        && (dst_phys_w - src_w).abs() < 0.01
        && (dst_phys_h - src_h).abs() < 0.01;
    let mut is_minifying = dst_phys_w + 0.5 < src_w || dst_phys_h + 0.5 < src_h;
    if !is_minifying && src_w > 0.0 && src_h > 0.0 {
        let (sx, sy) = (dst_w / src_w, dst_h / src_h);
        let (ux, uy, vx, vy) = (m00 * sx, m10 * sx, m01 * sy, m11 * sy);
        let dot = ux * vx + uy * vy;
        if dot.abs() > 1e-4 {
            let (a, b) = (ux * ux + uy * uy, vx * vx + vy * vy);
            let disc = ((a - b) * (a - b) + 4.0 * dot * dot).sqrt();
            let sigma_min = (0.5 * (a + b - disc)).max(0.0).sqrt();
            let min_src = src_w.min(src_h);
            is_minifying = sigma_min * min_src + 0.5 < min_src;
        }
    }
    (is_exact, is_minifying)
}

#[inline]
fn resolve_texture_filter(filter: TextureFilter, is_exact: bool, is_minifying: bool) -> SamplingOptions {
    match (filter, is_exact, is_minifying) {
        (TextureFilter::Nearest, _, _) | (TextureFilter::Auto | TextureFilter::Mipmap, true, _) => {
            SamplingOptions::new(FilterMode::Nearest, MipmapMode::None)
        }
        (TextureFilter::Auto | TextureFilter::Mipmap, false, true) => {
            SamplingOptions::new(FilterMode::Linear, MipmapMode::Linear)
        }
        (TextureFilter::Linear, _, _) | (TextureFilter::Auto, false, false) => {
            SamplingOptions::new(FilterMode::Linear, MipmapMode::None)
        }
        (TextureFilter::Mipmap, false, false) => SamplingOptions::from(CubicResampler::mitchell()),
    }
}

#[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
fn maybe_upgrade_entry_mipmaps_with(
    entry: &mut CachedExternalTexture, needs_mipmaps: bool, upgrade: impl FnOnce(&Image) -> Option<Image>,
) -> bool {
    // Bi-planar YUVA (`SkImage_GaneshYUVA::setupMipmapsForPlanes`) generates per-plane scratch
    // mips in-place while preserving 10-bit P010 & CICP `ColorSpace`; never flatten via `texture_from_image`.
    if !needs_mipmaps || !entry.gpu_backed || entry.image.has_mipmaps() || entry.is_yuva { return true; }
    if entry.image.width() <= 1 && entry.image.height() <= 1 { return true; }
    if entry.mipmap_upgrade_failed { return false; }
    if let Some(mipped) = upgrade(&entry.image) && mipped.has_mipmaps() {
        entry.image = mipped;
        entry.use_rt_mipmap_blit = false;
        true
    } else {
        entry.mipmap_upgrade_failed = true;
        false
    }
}

#[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
fn maybe_upgrade_entry_mipmaps(
    entry: &mut CachedExternalTexture, needs_mipmaps: bool, direct_context: Option<&mut DirectContext>,
) -> bool {
    if !needs_mipmaps || !entry.gpu_backed || entry.image.has_mipmaps() || entry.is_yuva { return true; }
    if entry.image.width() <= 1 && entry.image.height() <= 1 { return true; }
    if entry.mipmap_upgrade_failed { return false; }
    let Some(dc) = direct_context else { return false };
    if dc.abandoned() { return false; }
    let use_rt_blit = entry.use_rt_mipmap_blit;
    maybe_upgrade_entry_mipmaps_with(entry, needs_mipmaps, |img| {
        if use_rt_blit {
            blit_gpu_texture_to_rt(dc, img, img.color_space(), true)
        } else {
            gpu::images::texture_from_image(dc, img, gpu::Mipmapped::Yes, gpu::Budgeted::Yes)
        }
    })
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_external_texture(
    canvas: &Canvas, caches: &mut SkiaRendererCaches, image_paint: &Paint, rect: LayoutRect,
    radius: f32, frame_registry: &ExternalFrameRegistry, binding: ExternalTextureBinding,
    preacquired: Option<(ExternalTextureId, ExternalFrameLease)>,
    context_tag: u32,
    #[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
    direct_context: Option<&mut DirectContext>,
) {
    if !rect_is_valid(rect) || !binding.texture_id.is_valid() { return; }
    let [_, _, src_w, src_h] = binding.rects.src;
    let [_, _, dst_w, dst_h] = binding.rects.dst;
    if !src_w.is_finite() || !src_h.is_finite() || !dst_w.is_finite() || !dst_h.is_finite()
        || src_w <= 0.0 || src_h <= 0.0 || dst_w <= 0.0 || dst_h <= 0.0
    {
        return;
    }
    let lease = match preacquired {
        Some((tid, l)) if tid == binding.texture_id => l,
        _ => match frame_registry.acquire_latest(binding.texture_id) {
            Some(l) => l,
            None => {
                caches.external_textures.evict_texture(binding.texture_id);
                return;
            }
        },
    };
    let frame = *lease.frame();
    let total_turns = binding.quarter_turns.unwrap_or((frame.rotation_deg / 90) as u8) & 3;
    let mirror_x = binding.mirror.resolve(frame.is_mirrored());
    let (eff_w, eff_h) = if total_turns & 1 == 1 { (frame.height, frame.width) } else { (frame.width, frame.height) };
    let (is_exact, is_minifying) = ctm_sampling_flags(
        canvas, dst_w, dst_h, src_w, src_h, total_turns == 0 && !mirror_x,
    );
    let mut sampling = resolve_texture_filter(binding.filter, is_exact, is_minifying);
    let needs_mipmaps = sampling.mipmap != MipmapMode::None;
    let dst_untagged = canvas.image_info().color_space().is_none();
    let Some((sk_img, allow_mipmaps)) = caches.external_textures.resolve_texture(
        binding.texture_id, lease, context_tag, dst_untagged, needs_mipmaps,
        #[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
        direct_context,
    ) else { return };
    if !allow_mipmaps && needs_mipmaps {
        sampling = SamplingOptions::new(sampling.filter, MipmapMode::None);
    }
    draw_oriented_external_texture(
        canvas, image_paint, rect, radius, eff_w, eff_h, total_turns, mirror_x, binding.rects, sampling, &sk_img,
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_oriented_external_texture(
    canvas: &Canvas, image_paint: &Paint, rect: LayoutRect, radius: f32,
    eff_w: u32, eff_h: u32, total_turns: u8, mirror_x: bool,
    rects: TextureRects, sampling: SamplingOptions, sk_img: &Image,
) {
    let [src_x, src_y, src_w, src_h] = rects.src;
    let [dst_x, dst_y, dst_w, dst_h] = rects.dst;
    canvas.save();
    apply_clip(canvas, rect, radius);
    let dst_r = Rect::from_xywh(dst_x, dst_y, dst_w, dst_h);
    if total_turns == 0 && !mirror_x {
        let src_r = Rect::from_xywh(src_x, src_y, src_w, src_h);
        canvas.draw_image_rect_with_sampling_options(sk_img, Some((&src_r, SrcRectConstraint::Strict)), dst_r, sampling, image_paint);
    } else {
        canvas.clip_rect(dst_r, skia_safe::ClipOp::Intersect, true);
        let (sx, sy) = (dst_w / src_w.max(f32::EPSILON), dst_h / src_h.max(f32::EPSILON));
        let (full_w, full_h) = ((eff_w as f32) * sx, (eff_h as f32) * sy);
        let (cx, cy) = (dst_x - src_x * sx + full_w * 0.5, dst_y - src_y * sy + full_h * 0.5);
        canvas.translate((cx, cy));
        if mirror_x { canvas.scale((-1.0, 1.0)); }
        if total_turns != 0 { canvas.rotate((total_turns as f32) * 90.0, None); }
        let (lw, lh) = if total_turns & 1 == 1 { (full_h, full_w) } else { (full_w, full_h) };
        let local_dst = Rect::from_xywh(-lw * 0.5, -lh * 0.5, lw, lh);
        canvas.draw_image_rect_with_sampling_options(sk_img, None, local_dst, sampling, image_paint);
    }
    canvas.restore();
}

