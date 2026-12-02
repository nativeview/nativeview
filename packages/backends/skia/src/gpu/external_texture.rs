//! Generic Skia external-texture cache, CPU raster fallback (BGRA8/RGBA8/NV12), and unified
//! plugin-op dispatch seam (`ExternalTextureBinding` bypasses `PluginPictureCache`).
//!
//! GPU-imported `skia_safe::Image`s, native texture handles, and `ExternalFrameLease`s live
//! strictly inside [`ExternalTextureCache`] (owned by `SkiaRendererCaches`) and are evicted on
//! `SkiaRendererCaches::evict_gpu_entries` (`[INV:gpu-context-loss-drop-order]`).

use nve_engine::LayoutRect;
use nve_layout::image_place::compute_image_placement_scaled;
use nve_resources::external_frame::{
    ExternalFrame, ExternalFrameLease, ExternalFrameRegistry, ExternalTextureId, FrameColorRange,
    FrameColorSpace, FramePixelFormat,
};
use nve_store::{NodeId, NodeStore, Rgba};
use nve_tables::tables::Visual;
#[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
use skia_safe::gpu::{self, DirectContext};
use skia_safe::{
    canvas::SrcRectConstraint, images, AlphaType, Canvas, ColorType, Data, FilterMode, Image,
    ImageInfo, MipmapMode, Paint, Rect, SamplingOptions,
};

#[cfg(all(feature = "skia-metal", any(target_os = "macos", target_os = "ios")))]
use super::external_texture_metal::{
    import_metal_frame, MetalTextureCacheOwner, MetalTextureHandles,
};
use super::renderer_cache::SkiaRendererCaches;
use super::skia_primitives::{apply_clip, rect_is_valid};
use super::SkiaPluginContext;
use crate::table_system::ExternalTextureBinding;

const MAX_EXTERNAL_TEXTURES: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct FrameStamp {
    frame_seq: u64,
    raw_handle: u64,
    width: u32,
    height: u32,
    pixel_format: u8,
    context_tag: u32,
}

impl FrameStamp {
    #[inline]
    fn from_frame(frame: &ExternalFrame, context_tag: u32) -> Self {
        Self {
            frame_seq: frame.frame_seq,
            raw_handle: frame.raw_handle,
            width: frame.width,
            height: frame.height,
            pixel_format: frame.pixel_format,
            context_tag,
        }
    }
}

struct CachedExternalTexture {
    texture_id: ExternalTextureId,
    stamp: FrameStamp,
    gpu_backed: bool,
    // Drop order [INV:gpu-context-loss-drop-order]: Skia Image -> native handles -> ExternalFrameLease.
    image: Image,
    #[cfg(all(feature = "skia-metal", any(target_os = "macos", target_os = "ios")))]
    _metal_handles: Option<MetalTextureHandles>,
    _lease: Option<ExternalFrameLease>,
}

/// Per-presenter cache of live external-texture `skia_safe::Image` imports and held frame leases.
pub(crate) struct ExternalTextureCache {
    // Drop order: cached entries (Images, native textures, Leases) strictly BEFORE `metal_cache`.
    entries: Vec<CachedExternalTexture>,
    nv12_scratch: Vec<u8>,
    #[cfg(all(feature = "skia-metal", any(target_os = "macos", target_os = "ios")))]
    metal_device_ptr: Option<usize>,
    #[cfg(all(feature = "skia-metal", any(target_os = "macos", target_os = "ios")))]
    metal_cache: Option<MetalTextureCacheOwner>,
}

impl ExternalTextureCache {
    pub(crate) fn new() -> Self {
        Self {
            entries: Vec::new(),
            nv12_scratch: Vec::new(),
            #[cfg(all(feature = "skia-metal", any(target_os = "macos", target_os = "ios")))]
            metal_device_ptr: None,
            #[cfg(all(feature = "skia-metal", any(target_os = "macos", target_os = "ios")))]
            metal_cache: None,
        }
    }

    #[cfg(all(feature = "skia-metal", any(target_os = "macos", target_os = "ios")))]
    pub(crate) fn set_metal_device_ptr(&mut self, device_ptr: usize) {
        self.metal_device_ptr = (device_ptr != 0).then_some(device_ptr);
    }

    /// Drops all GPU-backed imported images, native Metal/CV texture handles, `CVMetalTextureCache`,
    /// and held GPU `ExternalFrameLease`s immediately.
    pub(crate) fn evict_gpu(&mut self) {
        self.entries
            .retain(|e| !e.gpu_backed && e.stamp.context_tag == 0);
        #[cfg(all(feature = "skia-metal", any(target_os = "macos", target_os = "ios")))]
        {
            self.metal_cache = None;
        }
    }

    pub(crate) fn clear(&mut self) {
        self.entries.clear();
        self.nv12_scratch.clear();
        #[cfg(all(feature = "skia-metal", any(target_os = "macos", target_os = "ios")))]
        {
            self.metal_cache = None;
        }
    }

    fn resolve_image(
        &mut self,
        texture_id: ExternalTextureId,
        lease: ExternalFrameLease,
        context_tag: u32,
        #[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
        mut direct_context: Option<&mut DirectContext>,
    ) -> Option<Image> {
        let stamp = FrameStamp::from_frame(lease.frame(), context_tag);
        if let Some(hit) = self
            .entries
            .iter()
            .find(|e| e.texture_id == texture_id && e.stamp == stamp)
        {
            return Some(hit.image.clone());
        }

        // Release any previous entry for `texture_id` before importing the next frame.
        self.entries.retain(|e| e.texture_id != texture_id);

        #[cfg(all(feature = "skia-metal", any(target_os = "macos", target_os = "ios")))]
        if context_tag != 0
            && let Some(dc) = direct_context.as_deref_mut()
            && !dc.abandoned()
        {
            let needs_new = self
                .metal_cache
                .as_ref()
                .is_none_or(|c| !c.matches(context_tag, self.metal_device_ptr));
            if needs_new {
                self.metal_cache = MetalTextureCacheOwner::new(context_tag, self.metal_device_ptr);
            }
            if let Some(cache_owner) = self.metal_cache.as_mut()
                && let Some((image, handles)) = import_metal_frame(cache_owner, dc, &lease)
            {
                let out = image.clone();
                self.push_entry(CachedExternalTexture {
                    texture_id,
                    stamp,
                    gpu_backed: true,
                    image,
                    _metal_handles: Some(handles),
                    _lease: Some(lease),
                });
                return Some(out);
            }
        }

        let raster = rasterize_external_frame_cpu(&mut self.nv12_scratch, &lease)?;

        #[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
        let (image, gpu_backed) = if context_tag != 0
            && let Some(dc) = direct_context
            && !dc.abandoned()
            && let Some(tex) =
                gpu::images::texture_from_image(dc, &raster, gpu::Mipmapped::No, gpu::Budgeted::Yes)
        {
            (tex, true)
        } else {
            (raster, false)
        };
        #[cfg(not(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d")))]
        let (image, gpu_backed) = (raster, false);

        let out = image.clone();
        self.push_entry(CachedExternalTexture {
            texture_id,
            stamp,
            gpu_backed,
            image,
            #[cfg(all(feature = "skia-metal", any(target_os = "macos", target_os = "ios")))]
            _metal_handles: None,
            _lease: None,
        });
        Some(out)
    }

    fn push_entry(&mut self, entry: CachedExternalTexture) {
        if self.entries.len() >= MAX_EXTERNAL_TEXTURES {
            self.entries.remove(0);
        }
        self.entries.push(entry);
    }
}

/// Dispatches `LocalPaintOp::Plugin` / `PaintOp::Plugin`: checks `external_texture` first (one
/// predicted `None` branch for static plugins) and bypasses `PluginPictureCache` on `Some`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_plugin_op(
    canvas: &Canvas,
    caches: &mut SkiaRendererCaches,
    image_paint: &Paint,
    node_id: NodeId,
    plugin_epoch: u64,
    rect: LayoutRect,
    inherited_text_color: Rgba,
    scale: f32,
    context_tag: u32,
    plugins: SkiaPluginContext<'_>,
    #[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
    direct_context: Option<&mut DirectContext>,
) {
    let (store, registry) = plugins;
    let mut external_binding: Option<ExternalTextureBinding> = None;
    for sys in registry.attached(store, node_id) {
        if let Some(binding) = sys.external_texture(store, node_id) {
            external_binding = Some(binding);
            break;
        }
    }
    if let Some(binding) = external_binding {
        draw_external_texture(
            canvas,
            caches,
            image_paint,
            rect,
            node_id,
            store,
            registry.external_frames(),
            binding,
            scale,
            context_tag,
            #[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
            direct_context,
        );
        return;
    }
    caches.plugins.draw(
        canvas,
        node_id,
        plugin_epoch,
        rect,
        inherited_text_color,
        plugins,
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_external_texture(
    canvas: &Canvas,
    caches: &mut SkiaRendererCaches,
    image_paint: &Paint,
    rect: LayoutRect,
    node_id: NodeId,
    store: &NodeStore,
    frame_registry: &ExternalFrameRegistry,
    binding: ExternalTextureBinding,
    scale: f32,
    context_tag: u32,
    #[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
    direct_context: Option<&mut DirectContext>,
) {
    if !rect_is_valid(rect) || !binding.texture_id.is_valid() {
        return;
    }
    let Some(lease) = frame_registry.acquire_latest(binding.texture_id) else {
        return;
    };
    let frame = *lease.frame();
    let Some(sk_img) = caches.external_textures.resolve_image(
        binding.texture_id,
        lease,
        context_tag,
        #[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
        direct_context,
    ) else {
        return;
    };
    let radius = store
        .try_row::<Visual>(node_id)
        .map_or(0.0, |v| v.border_radius().max(0.0));
    draw_oriented_external_image(
        canvas,
        image_paint,
        rect,
        radius,
        scale,
        &frame,
        binding,
        &sk_img,
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_oriented_external_image(
    canvas: &Canvas,
    image_paint: &Paint,
    rect: LayoutRect,
    radius: f32,
    scale: f32,
    frame: &ExternalFrame,
    binding: ExternalTextureBinding,
    sk_img: &Image,
) {
    let total_turns = ((frame.rotation_deg / 90) as u8).wrapping_add(binding.quarter_turns) & 3;
    let mirror_x = binding.mirror_x ^ frame.is_mirrored();
    let (eff_w, eff_h) = if total_turns & 1 == 1 {
        (frame.height, frame.width)
    } else {
        (frame.width, frame.height)
    };
    let Some(placement) =
        compute_image_placement_scaled(rect, eff_w, eff_h, eff_w, eff_h, binding.fit)
    else {
        return;
    };

    let eff_scale = super::sanitize_scale_factor(scale);
    let is_exact = total_turns == 0
        && !mirror_x
        && (placement.dst_w * eff_scale - placement.src_w).abs() < 0.01
        && (placement.dst_h * eff_scale - placement.src_h).abs() < 0.01;
    let sampling = SamplingOptions::new(
        if is_exact {
            FilterMode::Nearest
        } else {
            FilterMode::Linear
        },
        MipmapMode::None,
    );

    canvas.save();
    apply_clip(canvas, rect, radius);

    if total_turns == 0 && !mirror_x {
        let src_r = Rect::from_xywh(
            placement.src_x,
            placement.src_y,
            placement.src_w,
            placement.src_h,
        );
        let dst_r = Rect::from_xywh(
            placement.dst_x,
            placement.dst_y,
            placement.dst_w,
            placement.dst_h,
        );
        canvas.draw_image_rect_with_sampling_options(
            sk_img,
            Some((&src_r, SrcRectConstraint::Strict)),
            dst_r,
            sampling,
            image_paint,
        );
    } else {
        let dst_r = Rect::from_xywh(
            placement.dst_x,
            placement.dst_y,
            placement.dst_w,
            placement.dst_h,
        );
        canvas.clip_rect(dst_r, skia_safe::ClipOp::Intersect, true);

        let sx = placement.dst_w / placement.src_w.max(f32::EPSILON);
        let sy = placement.dst_h / placement.src_h.max(f32::EPSILON);
        let full_w = (eff_w as f32) * sx;
        let full_h = (eff_h as f32) * sy;
        let full_x = placement.dst_x - placement.src_x * sx;
        let full_y = placement.dst_y - placement.src_y * sy;
        let cx = full_x + full_w * 0.5;
        let cy = full_y + full_h * 0.5;

        canvas.translate((cx, cy));
        if mirror_x {
            canvas.scale((-1.0, 1.0));
        }
        if total_turns != 0 {
            canvas.rotate((total_turns as f32) * 90.0, None);
        }
        let (local_w, local_h) = if total_turns & 1 == 1 {
            (full_h, full_w)
        } else {
            (full_w, full_h)
        };
        let local_dst = Rect::from_xywh(-local_w * 0.5, -local_h * 0.5, local_w, local_h);
        canvas.draw_image_rect_with_sampling_options(sk_img, None, local_dst, sampling, image_paint);
    }

    canvas.restore();
}

#[derive(Clone, Copy)]
struct YuvCoeffs {
    y_off: f32,
    y_scale: f32,
    uv_scale: f32,
    cr_r: f32,
    cb_g: f32,
    cr_g: f32,
    cb_b: f32,
}

#[inline]
fn yuv_coeffs(frame: &ExternalFrame) -> YuvCoeffs {
    let full = matches!(frame.color_range_enum(), Some(FrameColorRange::Full));
    let (y_off, y_scale, uv_scale) = if full {
        (0.0, 1.0, 1.0)
    } else {
        (16.0, 255.0 / 219.0, 255.0 / 224.0)
    };
    let (cr_r, cb_g, cr_g, cb_b) = match frame.color_space_enum().unwrap_or(FrameColorSpace::Rec601)
    {
        FrameColorSpace::Rec709 => (1.5748, 0.187_324, 0.468_124, 1.8556),
        FrameColorSpace::Bt2020 => (1.4746, 0.164_553, 0.571_353, 1.8814),
        FrameColorSpace::Rec601
        | FrameColorSpace::Unspecified
        | FrameColorSpace::Srgb
        | FrameColorSpace::DisplayP3 => (1.402, 0.344_136, 0.714_136, 1.772),
    };
    YuvCoeffs {
        y_off,
        y_scale,
        uv_scale,
        cr_r,
        cb_g,
        cr_g,
        cb_b,
    }
}

#[inline]
fn clamp_u8(v: f32) -> u8 {
    v.round().clamp(0.0, 255.0) as u8
}

/// Maps CPU planes of `lease` and builds a raster `skia_safe::Image` (BGRA8, RGBA8, or NV12).
pub(crate) fn rasterize_external_frame_cpu(
    nv12_scratch: &mut Vec<u8>,
    lease: &ExternalFrameLease,
) -> Option<Image> {
    let frame = lease.frame();
    let w = usize::try_from(frame.width).ok()?;
    let h = usize::try_from(frame.height).ok()?;
    let w_i32 = i32::try_from(w).ok()?;
    let h_i32 = i32::try_from(h).ok()?;
    if w == 0 || h == 0 {
        return None;
    }
    let guard = lease.map_cpu()?;
    match frame.pixel_format_enum()? {
        FramePixelFormat::Bgra8 | FramePixelFormat::Rgba8 => {
            let plane = guard.plane(0)?;
            let stride = guard.plane_stride(0)? as usize;
            let min_row = w.checked_mul(4)?;
            if stride < min_row {
                return None;
            }
            let needed = stride.checked_mul(h - 1)?.checked_add(min_row)?;
            if plane.len() < needed {
                return None;
            }
            let copy_len = stride.checked_mul(h)?.min(plane.len());
            let color_type = if frame.pixel_format_enum() == Some(FramePixelFormat::Bgra8) {
                ColorType::BGRA8888
            } else {
                ColorType::RGBA8888
            };
            let info = ImageInfo::new((w_i32, h_i32), color_type, AlphaType::Premul, None);
            images::raster_from_data(&info, Data::new_copy(&plane[..copy_len]), stride)
        }
        FramePixelFormat::Nv12 => {
            let y_plane = guard.plane(0)?;
            let uv_plane = guard.plane(1)?;
            let y_stride = guard.plane_stride(0)? as usize;
            let uv_stride = guard.plane_stride(1)? as usize;
            let chroma_w = w.div_ceil(2);
            let chroma_h = h.div_ceil(2);
            if y_stride < w || uv_stride < chroma_w.checked_mul(2)? {
                return None;
            }
            let y_needed = y_stride.checked_mul(h - 1)?.checked_add(w)?;
            let uv_needed = uv_stride
                .checked_mul(chroma_h - 1)?
                .checked_add(chroma_w * 2)?;
            if y_plane.len() < y_needed || uv_plane.len() < uv_needed {
                return None;
            }
            let out_len = w.checked_mul(h)?.checked_mul(4)?;
            nv12_scratch.resize(out_len, 255);
            let c = yuv_coeffs(frame);
            for row in 0..h {
                let y_row = &y_plane[row * y_stride..row * y_stride + w];
                let uv_base = (row >> 1) * uv_stride;
                let uv_row = &uv_plane[uv_base..uv_base + chroma_w * 2];
                let dst_row = &mut nv12_scratch[row * w * 4..(row + 1) * w * 4];
                for (col, &luma) in y_row.iter().enumerate() {
                    let y = (f32::from(luma) - c.y_off) * c.y_scale;
                    let uv_i = (col >> 1) * 2;
                    let cb = (f32::from(uv_row[uv_i]) - 128.0) * c.uv_scale;
                    let cr = (f32::from(uv_row[uv_i + 1]) - 128.0) * c.uv_scale;
                    let r = clamp_u8(y + c.cr_r * cr);
                    let g = clamp_u8(y - c.cb_g * cb - c.cr_g * cr);
                    let b = clamp_u8(y + c.cb_b * cb);
                    let px = col * 4;
                    dst_row[px] = b;
                    dst_row[px + 1] = g;
                    dst_row[px + 2] = r;
                    dst_row[px + 3] = 255;
                }
            }
            let info = ImageInfo::new((w_i32, h_i32), ColorType::BGRA8888, AlphaType::Opaque, None);
            images::raster_from_data(&info, Data::new_copy(&nv12_scratch[..out_len]), w * 4)
        }
        FramePixelFormat::P010 | FramePixelFormat::Yuv420_888 => None,
    }
}
