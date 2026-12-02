//! Zero-copy Apple Metal external-texture import (`IOSurface` & `CVPixelBuffer`) via
//! `CVMetalTextureCache` for single-plane BGRA8/RGBA8 and bi-planar NV12 / 10-bit P010 YUVA.
//!
//! Lifetime & drop order (`[INV:gpu-context-loss-drop-order]`):
//! 1. `skia_safe::Image` drops first (releasing Skia's `GrBackendTexture` / `GrMtlTextureInfo`).
//! 2. [`MetalTextureHandles`] drops next (releasing `CVMetalTextureRef`s, then optional `CVPixelBufferRef`).
//! 3. `ExternalFrameLease` drops last (releasing the producer's underlying surface).
//! 4. [`MetalTextureCacheOwner`] flushes and releases `CVMetalTextureCacheRef` strictly after all
//!    entries are cleared inside `SkiaRendererCaches::evict_gpu_entries`.

use std::ffi::c_void;
use std::ptr;

use nve_resources::external_frame::{
    ExternalFrame, ExternalFrameLease, FrameBackingKind, FrameColorRange, FrameColorSpace,
    FramePixelFormat, FrameTransfer,
};
use objc2::{rc::Retained, runtime::ProtocolObject};
use objc2_metal::{MTLDevice, MTLPixelFormat};
use skia_safe::gpu::{self, mtl, DirectContext, SurfaceOrigin, YUVABackendTextures};
use skia_safe::{
    named_primaries, named_transfer_fn,
    yuva_info::{PlaneConfig, Subsampling},
    AlphaType, ColorSpace, ColorType, Image, YUVAInfo, YUVColorSpace,
};

/// Retained `id<MTLDevice>` handle shared between a Metal swapchain and its external-texture cache.
pub(crate) type MetalDeviceHandle = Retained<ProtocolObject<dyn MTLDevice>>;

const MTL_FMT_R8_UNORM: usize = 10;
const MTL_FMT_R16_UNORM: usize = 20;
const MTL_FMT_RG8_UNORM: usize = 30;
const MTL_FMT_RG16_UNORM: usize = 60;
const MTL_FMT_RGBA8_UNORM: usize = 70;
const MTL_FMT_BGRA8_UNORM: usize = 80;
const CV_FMT_32_BGRA: u32 = u32::from_be_bytes(*b"BGRA");
const CV_FMT_32_RGBA: u32 = u32::from_be_bytes(*b"RGBA");
const CV_FMT_420V: u32 = u32::from_be_bytes(*b"420v");
const CV_FMT_420F: u32 = u32::from_be_bytes(*b"420f");
const CV_FMT_X420: u32 = u32::from_be_bytes(*b"x420");
const CV_FMT_XF20: u32 = u32::from_be_bytes(*b"xf20");

const _: () = {
    assert!(MTLPixelFormat::R8Unorm.0 == MTL_FMT_R8_UNORM);
    assert!(MTLPixelFormat::R16Unorm.0 == MTL_FMT_R16_UNORM);
    assert!(MTLPixelFormat::RG8Unorm.0 == MTL_FMT_RG8_UNORM);
    assert!(MTLPixelFormat::RG16Unorm.0 == MTL_FMT_RG16_UNORM);
    assert!(MTLPixelFormat::RGBA8Unorm.0 == MTL_FMT_RGBA8_UNORM);
    assert!(MTLPixelFormat::BGRA8Unorm.0 == MTL_FMT_BGRA8_UNORM);
    assert!(FrameColorSpace::Unspecified as usize == 0 && FrameColorSpace::Srgb as usize == 1);
    assert!(FrameColorSpace::Rec601 as usize == 2 && FrameColorSpace::Rec709 as usize == 3);
    assert!(FrameColorSpace::Bt2020 as usize == 4 && FrameColorSpace::DisplayP3 as usize == 5);
};

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFRelease(cf: *const c_void);
}

#[link(name = "CoreVideo", kind = "framework")]
unsafe extern "C" {
    fn CVMetalTextureCacheCreate(a: *const c_void, ca: *const c_void, dev: *mut c_void, ta: *const c_void, out: *mut *mut c_void) -> i32;
    fn CVMetalTextureCacheCreateTextureFromImage(a: *const c_void, c: *mut c_void, src: *mut c_void, ta: *const c_void, fmt: usize, w: usize, h: usize, plane: usize, out: *mut *mut c_void) -> i32;
    fn CVMetalTextureGetTexture(image: *mut c_void) -> *mut c_void;
    fn CVMetalTextureCacheFlush(texture_cache: *mut c_void, options: u64);
    fn CVPixelBufferCreateWithIOSurface(a: *const c_void, s: *mut c_void, attrs: *const c_void, out: *mut *mut c_void) -> i32;
    fn CVPixelBufferGetPixelFormatType(pixel_buffer: *mut c_void) -> u32;
    fn CVPixelBufferGetWidth(pixel_buffer: *mut c_void) -> usize;
    fn CVPixelBufferGetHeight(pixel_buffer: *mut c_void) -> usize;
    fn CVPixelBufferGetPlaneCount(pixel_buffer: *mut c_void) -> usize;
    fn CVPixelBufferGetWidthOfPlane(pixel_buffer: *mut c_void, plane_index: usize) -> usize;
    fn CVPixelBufferGetHeightOfPlane(pixel_buffer: *mut c_void, plane_index: usize) -> usize;
}

/// Owns a `CVMetalTextureCacheRef` bound to the active Ganesh Metal context tag and retained device.
pub(crate) struct MetalTextureCacheOwner {
    // Drop order: `cache` is flushed and released in `Drop` strictly BEFORE `_device` drops.
    cache: *mut c_void,
    device_ptr: usize,
    context_tag: u32,
    _device: MetalDeviceHandle,
}

impl MetalTextureCacheOwner {
    pub(crate) fn new(context_tag: u32, device: MetalDeviceHandle) -> Option<Self> {
        let device_ptr = Retained::as_ptr(&device) as usize;
        if device_ptr == 0 { return None; }
        let mut cache = ptr::null_mut();
        // SAFETY: `device` is a live retained `id<MTLDevice>`; `_device` keeps it alive until drop.
        let status = unsafe { CVMetalTextureCacheCreate(ptr::null(), ptr::null(), device_ptr as *mut c_void, ptr::null(), &mut cache) };
        (status == 0 && !cache.is_null()).then_some(Self { cache, device_ptr, context_tag, _device: device })
    }

    #[inline]
    pub(crate) fn matches(&self, context_tag: u32, device: &MetalDeviceHandle) -> bool {
        self.context_tag == context_tag && self.device_ptr == (Retained::as_ptr(device) as usize)
    }

    #[inline]
    pub(crate) fn flush(&self) {
        if !self.cache.is_null() {
            // SAFETY: `self.cache` is a live `CVMetalTextureCacheRef`.
            unsafe { CVMetalTextureCacheFlush(self.cache, 0) };
        }
    }
}

impl Drop for MetalTextureCacheOwner {
    fn drop(&mut self) {
        if !self.cache.is_null() {
            // SAFETY: `self.cache` is uniquely owned by `self`; flush before releasing.
            unsafe {
                CVMetalTextureCacheFlush(self.cache, 0);
                CFRelease(self.cache.cast());
            }
            self.cache = ptr::null_mut();
        }
    }
}

/// Retains `CVMetalTextureRef`s (and any wrapper `CVPixelBufferRef`) until the cached Skia
/// `Image` has been dropped and any in-flight GPU work has completed.
pub(crate) struct MetalTextureHandles {
    cv_textures: [*mut c_void; 2],
    cv_pixel_buffer: *mut c_void,
}

// SAFETY: `MetalTextureHandles` uniquely owns its retained `CVMetalTextureRef`s and optional
// `CVPixelBufferRef`; CoreFoundation's `CFRelease` is thread-safe, so moving handles to Metal's
// `MTLCommandBuffer::addCompletedHandler` completion thread is sound.
unsafe impl Send for MetalTextureHandles {}

impl Default for MetalTextureHandles {
    fn default() -> Self {
        Self { cv_textures: [ptr::null_mut(); 2], cv_pixel_buffer: ptr::null_mut() }
    }
}

impl Drop for MetalTextureHandles {
    fn drop(&mut self) {
        for tex in &mut self.cv_textures {
            if !tex.is_null() {
                // SAFETY: each non-null slot owns one retained `CVMetalTextureRef`.
                unsafe { CFRelease(tex.cast()) };
                *tex = ptr::null_mut();
            }
        }
        if !self.cv_pixel_buffer.is_null() {
            // SAFETY: non-null slot owns one retained `CVPixelBufferRef` from `CVPixelBufferCreateWithIOSurface`.
            unsafe { CFRelease(self.cv_pixel_buffer.cast()) };
            self.cv_pixel_buffer = ptr::null_mut();
        }
    }
}

const YUV_CS_LIMITED: [YUVColorSpace; 6] = [
    YUVColorSpace::Rec601_Limited, YUVColorSpace::Rec601_Limited, YUVColorSpace::Rec601_Limited,
    YUVColorSpace::Rec709_Limited, YUVColorSpace::BT2020_8bit_Limited, YUVColorSpace::Rec601_Limited,
];
const YUV_CS_FULL: [YUVColorSpace; 6] = [
    YUVColorSpace::JPEG_Full, YUVColorSpace::JPEG_Full, YUVColorSpace::JPEG_Full,
    YUVColorSpace::Rec709_Full, YUVColorSpace::BT2020_8bit_Full, YUVColorSpace::JPEG_Full,
];

#[inline]
pub(crate) fn select_yuv_color_space(frame: &ExternalFrame) -> YUVColorSpace {
    let cs = frame.color_space_enum().unwrap_or(FrameColorSpace::Rec601);
    let full = matches!(frame.color_range_enum(), Some(FrameColorRange::Full));
    if frame.pixel_format_enum() == Some(FramePixelFormat::P010) && cs == FrameColorSpace::Bt2020 {
        return if full { YUVColorSpace::BT2020_10bit_Full } else { YUVColorSpace::BT2020_10bit_Limited };
    }
    let idx = cs as usize;
    if full { YUV_CS_FULL[idx] } else { YUV_CS_LIMITED[idx] }
}

/// Maps `frame`'s color primaries and transfer characteristics to a Skia CICP [`ColorSpace`] so
/// HDR10 (`Pq`), `Hlg`, `Linear`, and wide-gamut (`Bt2020` / `DisplayP3`) textures are color-managed
/// instead of sampled as raw untagged code values.
#[inline]
pub(crate) fn select_frame_color_space(frame: &ExternalFrame) -> Option<ColorSpace> {
    let primaries = match frame.color_space_enum().unwrap_or(FrameColorSpace::Rec709) {
        FrameColorSpace::Bt2020 => named_primaries::CicpId::Rec2020,
        FrameColorSpace::DisplayP3 => named_primaries::CicpId::SMPTE_EG_432_1,
        FrameColorSpace::Rec601 => named_primaries::CicpId::Rec601,
        FrameColorSpace::Rec709 | FrameColorSpace::Srgb | FrameColorSpace::Unspecified => {
            named_primaries::CicpId::Rec709
        }
    };
    let transfer = match frame.transfer_enum().unwrap_or(FrameTransfer::Unspecified) {
        FrameTransfer::Pq => named_transfer_fn::CicpId::PQ,
        FrameTransfer::Hlg => named_transfer_fn::CicpId::HLG,
        FrameTransfer::Linear => named_transfer_fn::CicpId::Linear,
        FrameTransfer::Srgb => named_transfer_fn::CicpId::SRGB,
        FrameTransfer::Unspecified => match frame.color_space_enum() {
            Some(FrameColorSpace::Bt2020) => named_transfer_fn::CicpId::Rec2020_10bit,
            Some(FrameColorSpace::DisplayP3) => named_transfer_fn::CicpId::SRGB,
            _ => return None,
        },
    };
    ColorSpace::new_cicp(primaries, transfer)
}

fn create_plane_texture(
    cache: *mut c_void, cv_pb: *mut c_void, pixel_format: usize,
    width: usize, height: usize, plane_index: usize, label: &str,
) -> Option<(*mut c_void, gpu::BackendTexture)> {
    let (w_i32, h_i32) = (i32::try_from(width).ok()?, i32::try_from(height).ok()?);
    let mut cv_tex = ptr::null_mut();
    // SAFETY: `cache` is a live `CVMetalTextureCacheRef` and `cv_pb` is a live `CVPixelBufferRef`.
    let status = unsafe {
        CVMetalTextureCacheCreateTextureFromImage(
            ptr::null(), cache, cv_pb, ptr::null(), pixel_format, width, height, plane_index, &mut cv_tex,
        )
    };
    if status != 0 || cv_tex.is_null() { return None; }
    // SAFETY: `cv_tex` is a live `CVMetalTextureRef`; returned `id<MTLTexture>` is borrowed until `cv_tex` drops.
    let mtl_tex = unsafe { CVMetalTextureGetTexture(cv_tex) };
    if mtl_tex.is_null() {
        // SAFETY: release `cv_tex` on error so no CoreVideo ref leaks.
        unsafe { CFRelease(cv_tex.cast()) };
        return None;
    }
    // SAFETY: `mtl_tex` is a valid non-null `id<MTLTexture>` retained by `TextureInfo::new` and `cv_tex`.
    let tex_info = unsafe { mtl::TextureInfo::new(mtl_tex as mtl::Handle) };
    // SAFETY: `tex_info` holds a live Metal texture matching `(w_i32, h_i32)`.
    Some((cv_tex, unsafe { gpu::backend_textures::make_mtl((w_i32, h_i32), gpu::Mipmapped::No, &tex_info, label) }))
}

#[allow(clippy::too_many_arguments)]
fn import_biplanar_metal(
    cache: *mut c_void, dc: &mut DirectContext, cv_pb: *mut c_void, frame: &ExternalFrame,
    w: usize, h: usize, plane_count: usize, cv_fmt: u32,
    valid_fmts: [u32; 2], y_mtl: usize, uv_mtl: usize, labels: [&str; 2],
    handles: &mut MetalTextureHandles,
) -> Option<Image> {
    let (uv_w, uv_h) = (w.div_ceil(2), h.div_ceil(2));
    if plane_count != 2 || (cv_fmt != valid_fmts[0] && cv_fmt != valid_fmts[1]) {
        return None;
    }
    // SAFETY: `cv_pb` is a live bi-planar `CVPixelBufferRef` with `plane_count == 2`.
    let (p0_w, p0_h, p1_w, p1_h) = unsafe {
        (CVPixelBufferGetWidthOfPlane(cv_pb, 0), CVPixelBufferGetHeightOfPlane(cv_pb, 0),
         CVPixelBufferGetWidthOfPlane(cv_pb, 1), CVPixelBufferGetHeightOfPlane(cv_pb, 1))
    };
    if p0_w != w || p0_h != h || p1_w != uv_w || p1_h != uv_h { return None; }
    let (w_i32, h_i32) = (i32::try_from(w).ok()?, i32::try_from(h).ok()?);
    let (cv_y, tex_y) = create_plane_texture(cache, cv_pb, y_mtl, w, h, 0, labels[0])?;
    handles.cv_textures[0] = cv_y;
    let (cv_uv, tex_uv) = create_plane_texture(cache, cv_pb, uv_mtl, uv_w, uv_h, 1, labels[1])?;
    handles.cv_textures[1] = cv_uv;
    let yuva_info = YUVAInfo::new((w_i32, h_i32), PlaneConfig::Y_UV, Subsampling::S420, select_yuv_color_space(frame), None, None)?;
    let yuva_textures = YUVABackendTextures::new(&yuva_info, &[tex_y, tex_uv], SurfaceOrigin::TopLeft)?;
    gpu::images::texture_from_yuva_textures(dc, &yuva_textures, select_frame_color_space(frame))
}

/// Imports an `IOSurface` or `CVPixelBuffer`-backed [`ExternalFrameLease`] zero-copy into Skia
/// Ganesh Metal as a BGRA8/RGBA8 borrowed texture or bi-planar NV12 / 10-bit P010 YUVA texture.
pub(crate) fn import_metal_frame(
    cache_owner: &mut MetalTextureCacheOwner,
    dc: &mut DirectContext,
    lease: &ExternalFrameLease,
) -> Option<(Image, MetalTextureHandles)> {
    let frame = lease.frame();
    if frame.raw_handle == 0 || frame.width == 0 || frame.height == 0 { return None; }
    let raw_ptr = frame.raw_handle as usize as *mut c_void;
    let mut handles = MetalTextureHandles::default();
    let cv_pb = match frame.backing_kind_enum()? {
        FrameBackingKind::CvPixelBuffer => raw_ptr,
        FrameBackingKind::Iosurface => {
            let mut pb = ptr::null_mut();
            // SAFETY: `raw_ptr` is a live `IOSurfaceRef` kept alive by `lease`.
            let status = unsafe { CVPixelBufferCreateWithIOSurface(ptr::null(), raw_ptr, ptr::null(), &mut pb) };
            if status != 0 || pb.is_null() { return None; }
            handles.cv_pixel_buffer = pb;
            pb
        }
        _ => return None,
    };

    let (w, h) = (frame.width as usize, frame.height as usize);
    // SAFETY: `cv_pb` is a live `CVPixelBufferRef` (either from `lease` or created above).
    let (cv_fmt, pb_w, pb_h, plane_count) = unsafe {
        (CVPixelBufferGetPixelFormatType(cv_pb), CVPixelBufferGetWidth(cv_pb), CVPixelBufferGetHeight(cv_pb), CVPixelBufferGetPlaneCount(cv_pb))
    };
    if pb_w != w || pb_h != h { return None; }

    match frame.pixel_format_enum()? {
        FramePixelFormat::Bgra8 | FramePixelFormat::Rgba8 => {
            let is_bgra = frame.pixel_format_enum() == Some(FramePixelFormat::Bgra8);
            let (exp_cv, mtl_fmt, ct) = if is_bgra {
                (CV_FMT_32_BGRA, MTL_FMT_BGRA8_UNORM, ColorType::BGRA8888)
            } else {
                (CV_FMT_32_RGBA, MTL_FMT_RGBA8_UNORM, ColorType::RGBA8888)
            };
            if plane_count > 1 || cv_fmt != exp_cv { return None; }
            let (cv_tex, backend_tex) = create_plane_texture(cache_owner.cache, cv_pb, mtl_fmt, w, h, 0, "nve_ext_rgba")?;
            handles.cv_textures[0] = cv_tex;
            let img = gpu::images::borrow_texture_from(dc, &backend_tex, SurfaceOrigin::TopLeft, ct, AlphaType::Premul, None)?;
            Some((img, handles))
        }
        FramePixelFormat::Nv12 => {
            let img = import_biplanar_metal(
                cache_owner.cache, dc, cv_pb, frame, w, h, plane_count, cv_fmt,
                [CV_FMT_420V, CV_FMT_420F], MTL_FMT_R8_UNORM, MTL_FMT_RG8_UNORM,
                ["nve_ext_nv12_y", "nve_ext_nv12_uv"], &mut handles,
            )?;
            Some((img, handles))
        }
        FramePixelFormat::P010 => {
            let img = import_biplanar_metal(
                cache_owner.cache, dc, cv_pb, frame, w, h, plane_count, cv_fmt,
                [CV_FMT_X420, CV_FMT_XF20], MTL_FMT_R16_UNORM, MTL_FMT_RG16_UNORM,
                ["nve_ext_p010_y", "nve_ext_p010_uv"], &mut handles,
            )?;
            Some((img, handles))
        }
        FramePixelFormat::Yuv420_888 => None,
    }
}
