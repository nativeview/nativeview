//! Zero-copy Apple Metal external-texture import (`IOSurface` & `CVPixelBuffer`) via
//! `CVMetalTextureCache` for single-plane BGRA8/RGBA8 and bi-planar NV12 YUVA textures.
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
    FramePixelFormat,
};
use objc2::{rc::Retained, runtime::ProtocolObject};
use objc2_metal::{MTLCreateSystemDefaultDevice, MTLDevice, MTLPixelFormat};
use skia_safe::gpu::{self, mtl, DirectContext, SurfaceOrigin, YUVABackendTextures};
use skia_safe::{
    yuva_info::{PlaneConfig, Subsampling},
    AlphaType, ColorType, Image, YUVAInfo, YUVColorSpace,
};

const MTL_FMT_R8_UNORM: usize = 10;
const MTL_FMT_RG8_UNORM: usize = 30;
const MTL_FMT_RGBA8_UNORM: usize = 70;
const MTL_FMT_BGRA8_UNORM: usize = 80;

const _: () = {
    assert!(MTLPixelFormat::R8Unorm.0 == MTL_FMT_R8_UNORM);
    assert!(MTLPixelFormat::RG8Unorm.0 == MTL_FMT_RG8_UNORM);
    assert!(MTLPixelFormat::RGBA8Unorm.0 == MTL_FMT_RGBA8_UNORM);
    assert!(MTLPixelFormat::BGRA8Unorm.0 == MTL_FMT_BGRA8_UNORM);
};

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFRelease(cf: *const c_void);
}

#[link(name = "CoreVideo", kind = "framework")]
unsafe extern "C" {
    fn CVMetalTextureCacheCreate(
        allocator: *const c_void,
        cache_attributes: *const c_void,
        metal_device: *mut c_void,
        texture_attributes: *const c_void,
        cache_out: *mut *mut c_void,
    ) -> i32;

    fn CVMetalTextureCacheCreateTextureFromImage(
        allocator: *const c_void,
        texture_cache: *mut c_void,
        source_image: *mut c_void,
        texture_attributes: *const c_void,
        pixel_format: usize,
        width: usize,
        height: usize,
        plane_index: usize,
        texture_out: *mut *mut c_void,
    ) -> i32;

    fn CVMetalTextureGetTexture(image: *mut c_void) -> *mut c_void;

    fn CVMetalTextureCacheFlush(texture_cache: *mut c_void, options: u64);

    fn CVPixelBufferCreateWithIOSurface(
        allocator: *const c_void,
        surface: *mut c_void,
        pixel_buffer_attributes: *const c_void,
        pixel_buffer_out: *mut *mut c_void,
    ) -> i32;
}

/// Owns a `CVMetalTextureCacheRef` bound to the active Ganesh Metal context tag and device.
pub(crate) struct MetalTextureCacheOwner {
    cache: *mut c_void,
    device_ptr: usize,
    context_tag: u32,
    _fallback_device: Option<Retained<ProtocolObject<dyn MTLDevice>>>,
}

impl MetalTextureCacheOwner {
    pub(crate) fn new(context_tag: u32, explicit_device: Option<usize>) -> Option<Self> {
        let (device_ptr, fallback_device) = match explicit_device {
            Some(ptr) if ptr != 0 => (ptr, None),
            _ => {
                let dev = MTLCreateSystemDefaultDevice()?;
                let ptr = Retained::as_ptr(&dev) as usize;
                (ptr, Some(dev))
            }
        };
        let mut cache = ptr::null_mut();
        // SAFETY: `device_ptr` is a live `id<MTLDevice>` kept alive by the swapchain (or
        // `fallback_device`); `cache` receives a retained `CVMetalTextureCacheRef` on success.
        let status = unsafe {
            CVMetalTextureCacheCreate(
                ptr::null(),
                ptr::null(),
                device_ptr as *mut c_void,
                ptr::null(),
                &mut cache,
            )
        };
        if status != 0 || cache.is_null() {
            return None;
        }
        Some(Self {
            cache,
            device_ptr,
            context_tag,
            _fallback_device: fallback_device,
        })
    }

    #[inline]
    pub(crate) fn matches(&self, context_tag: u32, explicit_device: Option<usize>) -> bool {
        self.context_tag == context_tag
            && explicit_device.is_none_or(|ptr| ptr == 0 || ptr == self.device_ptr)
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
/// `Image` has been dropped.
pub(crate) struct MetalTextureHandles {
    cv_textures: [*mut c_void; 2],
    cv_pixel_buffer: *mut c_void,
}

impl Default for MetalTextureHandles {
    fn default() -> Self {
        Self {
            cv_textures: [ptr::null_mut(); 2],
            cv_pixel_buffer: ptr::null_mut(),
        }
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

#[inline]
pub(crate) fn select_yuv_color_space(frame: &ExternalFrame) -> YUVColorSpace {
    let full = matches!(frame.color_range_enum(), Some(FrameColorRange::Full));
    match frame.color_space_enum().unwrap_or(FrameColorSpace::Rec601) {
        FrameColorSpace::Rec709 => {
            if full {
                YUVColorSpace::Rec709_Full
            } else {
                YUVColorSpace::Rec709_Limited
            }
        }
        FrameColorSpace::Bt2020 => {
            if full {
                YUVColorSpace::BT2020_8bit_Full
            } else {
                YUVColorSpace::BT2020_8bit_Limited
            }
        }
        FrameColorSpace::Rec601
        | FrameColorSpace::Unspecified
        | FrameColorSpace::Srgb
        | FrameColorSpace::DisplayP3 => {
            if full {
                YUVColorSpace::JPEG_Full
            } else {
                YUVColorSpace::Rec601_Limited
            }
        }
    }
}

fn create_plane_texture(
    cache: *mut c_void,
    cv_pb: *mut c_void,
    pixel_format: usize,
    width: usize,
    height: usize,
    plane_index: usize,
    label: &str,
) -> Option<(*mut c_void, gpu::BackendTexture)> {
    let w_i32 = i32::try_from(width).ok()?;
    let h_i32 = i32::try_from(height).ok()?;
    let mut cv_tex = ptr::null_mut();
    // SAFETY: `cache` is a live `CVMetalTextureCacheRef` and `cv_pb` is a live `CVPixelBufferRef`.
    let status = unsafe {
        CVMetalTextureCacheCreateTextureFromImage(
            ptr::null(),
            cache,
            cv_pb,
            ptr::null(),
            pixel_format,
            width,
            height,
            plane_index,
            &mut cv_tex,
        )
    };
    if status != 0 || cv_tex.is_null() {
        return None;
    }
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
    let backend_tex = unsafe {
        gpu::backend_textures::make_mtl((w_i32, h_i32), gpu::Mipmapped::No, &tex_info, label)
    };
    Some((cv_tex, backend_tex))
}

/// Imports an `IOSurface` or `CVPixelBuffer`-backed [`ExternalFrameLease`] zero-copy into Skia
/// Ganesh Metal as a BGRA8/RGBA8 borrowed texture or bi-planar NV12 YUVA texture.
pub(crate) fn import_metal_frame(
    cache_owner: &mut MetalTextureCacheOwner,
    dc: &mut DirectContext,
    lease: &ExternalFrameLease,
) -> Option<(Image, MetalTextureHandles)> {
    let frame = lease.frame();
    if frame.raw_handle == 0 || frame.width == 0 || frame.height == 0 {
        return None;
    }
    let raw_ptr = frame.raw_handle as usize as *mut c_void;
    let mut handles = MetalTextureHandles::default();
    let cv_pb = match frame.backing_kind_enum()? {
        FrameBackingKind::CvPixelBuffer => raw_ptr,
        FrameBackingKind::Iosurface => {
            let mut pb = ptr::null_mut();
            // SAFETY: `raw_ptr` is a live `IOSurfaceRef` kept alive by `lease`.
            let status =
                unsafe { CVPixelBufferCreateWithIOSurface(ptr::null(), raw_ptr, ptr::null(), &mut pb) };
            if status != 0 || pb.is_null() {
                return None;
            }
            handles.cv_pixel_buffer = pb;
            pb
        }
        _ => return None,
    };

    cache_owner.flush();
    let w = frame.width as usize;
    let h = frame.height as usize;

    match frame.pixel_format_enum()? {
        FramePixelFormat::Bgra8 | FramePixelFormat::Rgba8 => {
            let is_bgra = frame.pixel_format_enum() == Some(FramePixelFormat::Bgra8);
            let mtl_fmt = if is_bgra {
                MTL_FMT_BGRA8_UNORM
            } else {
                MTL_FMT_RGBA8_UNORM
            };
            let color_type = if is_bgra {
                ColorType::BGRA8888
            } else {
                ColorType::RGBA8888
            };
            let (cv_tex, backend_tex) =
                create_plane_texture(cache_owner.cache, cv_pb, mtl_fmt, w, h, 0, "nve_ext_rgba")?;
            handles.cv_textures[0] = cv_tex;
            let img = gpu::images::borrow_texture_from(
                dc,
                &backend_tex,
                SurfaceOrigin::TopLeft,
                color_type,
                AlphaType::Premul,
                None,
            )?;
            Some((img, handles))
        }
        FramePixelFormat::Nv12 => {
            let w_i32 = i32::try_from(w).ok()?;
            let h_i32 = i32::try_from(h).ok()?;
            let (cv_y, tex_y) = create_plane_texture(
                cache_owner.cache,
                cv_pb,
                MTL_FMT_R8_UNORM,
                w,
                h,
                0,
                "nve_ext_nv12_y",
            )?;
            handles.cv_textures[0] = cv_y;
            let (cv_uv, tex_uv) = create_plane_texture(
                cache_owner.cache,
                cv_pb,
                MTL_FMT_RG8_UNORM,
                w.div_ceil(2),
                h.div_ceil(2),
                1,
                "nve_ext_nv12_uv",
            )?;
            handles.cv_textures[1] = cv_uv;
            let yuv_cs = select_yuv_color_space(frame);
            let yuva_info = YUVAInfo::new(
                (w_i32, h_i32),
                PlaneConfig::Y_UV,
                Subsampling::S420,
                yuv_cs,
                None,
                None,
            )?;
            let yuva_textures =
                YUVABackendTextures::new(&yuva_info, &[tex_y, tex_uv], SurfaceOrigin::TopLeft)?;
            let img = gpu::images::texture_from_yuva_textures(dc, &yuva_textures, None)?;
            Some((img, handles))
        }
        FramePixelFormat::P010 | FramePixelFormat::Yuv420_888 => None,
    }
}
