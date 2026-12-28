//! RAII [`ExternalFrameLease`] (`!Copy`, `Send + Sync`), scoped [`CpuPlanesGuard`], and safe
//! CPU-backed frame constructor.

use std::ffi::c_void;
use std::fmt;
use std::slice;
use std::sync::atomic::{fence, AtomicUsize, Ordering};

use super::{
    ExternalFrameError, FrameBackingKind, FrameColorRange, FrameColorSpace, FramePixelFormat,
    FrameTransfer, NvFramePlane, NvMappedPlane, NvVideoFrame, NV_FRAME_FLAG_CPU_MAPPABLE,
    NV_FRAME_FLAG_MIRRORED, NV_VIDEO_FRAME_MAX_PLANES, NV_VIDEO_FRAME_VERSION,
};

/// RAII lifetime-safe handle owning one retain count on an [`NvVideoFrame`].
///
/// `!Copy`, `Send + Sync`. `Clone` invokes `retain_fn` with zero heap allocations; `Drop`
/// deterministically invokes `release_fn` (even during stack unwinding).
pub struct ExternalFrameLease {
    frame: NvVideoFrame,
}

// SAFETY: `NvVideoFrame` callbacks (`retain_fn`, `release_fn`, `map_cpu_fn`, `unmap_cpu_fn`) are
// contracted to be thread-safe refcount/mapping operations on the immutable underlying frame.
unsafe impl Send for ExternalFrameLease {}
// SAFETY: concurrent shared access only reads immutable frame metadata or invokes thread-safe
// `retain_fn` / `map_cpu_fn` / `unmap_cpu_fn` callbacks.
unsafe impl Sync for ExternalFrameLease {}

impl fmt::Debug for ExternalFrameLease {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ExternalFrameLease")
            .field("width", &self.frame.width)
            .field("height", &self.frame.height)
            .field("pixel_format", &self.frame.pixel_format)
            .field("frame_seq", &self.frame.frame_seq)
            .field("timestamp_ns", &self.frame.timestamp_ns)
            .finish()
    }
}

impl Clone for ExternalFrameLease {
    #[inline]
    fn clone(&self) -> Self {
        if let Some(retain) = self.frame.retain_fn {
            // SAFETY: `self` owns a live retain count on `lease_ctx`, so `retain` is valid.
            unsafe { retain(self.frame.lease_ctx) };
        }
        Self { frame: self.frame }
    }
}

impl Drop for ExternalFrameLease {
    #[inline]
    fn drop(&mut self) {
        if let Some(release) = self.frame.release_fn {
            // SAFETY: `self` owns exactly one retain count on `lease_ctx`; invoked once in Drop.
            unsafe { release(self.frame.lease_ctx) };
        }
    }
}

/// Scoped CPU read mapping of an [`ExternalFrameLease`]; unmaps deterministically on drop.
pub struct CpuPlanesGuard<'a> {
    frame: &'a NvVideoFrame,
    planes: [NvMappedPlane; NV_VIDEO_FRAME_MAX_PLANES],
    plane_count: usize,
}

impl<'a> CpuPlanesGuard<'a> {
    /// Returns the number of mapped planes (`1..=NV_VIDEO_FRAME_MAX_PLANES`).
    #[must_use]
    #[inline]
    pub const fn plane_count(&self) -> usize {
        self.plane_count
    }

    /// Returns the read-only byte slice for plane `index`, or `None` if out of bounds.
    #[must_use]
    #[inline]
    pub fn plane(&self, index: usize) -> Option<&[u8]> {
        if index >= self.plane_count {
            return None;
        }
        let p = &self.planes[index];
        if p.len == 0 {
            return Some(&[]);
        }
        if p.data.is_null() {
            return None;
        }
        // SAFETY: `map_cpu_fn` guarantees `p.data` stays valid & immutable until `unmap_cpu_fn` in Drop.
        Some(unsafe { slice::from_raw_parts(p.data, p.len) })
    }

    /// Returns the row stride in bytes for plane `index`, or `None` if out of bounds.
    #[must_use]
    #[inline]
    pub fn plane_stride(&self, index: usize) -> Option<u32> {
        (index < self.plane_count).then(|| self.planes[index].stride_bytes)
    }

    /// Returns the inter-sample pixel stride in bytes for plane `index`, or `None` if out of bounds.
    #[must_use]
    #[inline]
    pub fn plane_pixel_stride(&self, index: usize) -> Option<u16> {
        (index < self.plane_count).then(|| self.planes[index].pixel_stride)
    }
}

impl Drop for CpuPlanesGuard<'_> {
    #[inline]
    fn drop(&mut self) {
        if let Some(unmap) = self.frame.unmap_cpu_fn {
            // SAFETY: paired 1-to-1 with a successful `map_cpu_fn` call on `self.frame`.
            unsafe { unmap(self.frame.lease_ctx) };
        }
    }
}

struct CpuFrameBacking {
    refs: AtomicUsize,
    data: Box<[u8]>,
    plane_count: usize,
    planes: [CpuPlaneSpan; NV_VIDEO_FRAME_MAX_PLANES],
}

#[derive(Clone, Copy, Default)]
struct CpuPlaneSpan {
    offset: usize,
    len: usize,
    stride_bytes: u32,
    pixel_stride: u16,
}

unsafe extern "C" fn cpu_backing_retain(ctx: *mut c_void) {
    // SAFETY: `ctx` is a live `Box::into_raw` pointer to `CpuFrameBacking`.
    let backing = unsafe { &*(ctx as *const CpuFrameBacking) };
    if backing.refs.fetch_add(1, Ordering::Relaxed) > isize::MAX as usize {
        std::process::abort();
    }
}

unsafe extern "C" fn cpu_backing_release(ctx: *mut c_void) {
    // SAFETY: `ctx` is a live `Box::into_raw` pointer to `CpuFrameBacking`.
    let backing = unsafe { &*(ctx as *const CpuFrameBacking) };
    if backing.refs.fetch_sub(1, Ordering::Release) == 1 {
        fence(Ordering::Acquire);
        // SAFETY: last reference dropped; reclaim the Box allocation once.
        drop(unsafe { Box::from_raw(ctx as *mut CpuFrameBacking) });
    }
}

unsafe extern "C" fn cpu_backing_map(
    ctx: *mut c_void,
    out_planes: *mut NvMappedPlane,
    max_planes: u32,
    out_plane_count: *mut u32,
) -> bool {
    if ctx.is_null() || out_planes.is_null() || out_plane_count.is_null() {
        return false;
    }
    // SAFETY: `ctx` is a live `CpuFrameBacking` kept alive by the calling `ExternalFrameLease`.
    let backing = unsafe { &*(ctx as *const CpuFrameBacking) };
    let count = backing.plane_count.min(max_planes as usize);
    let base = backing.data.as_ptr();
    for (i, &sp) in backing.planes.iter().take(count).enumerate() {
        // SAFETY: `out_planes` has capacity `max_planes >= count`; `sp.offset + sp.len <= data.len()`.
        unsafe {
            *out_planes.add(i) = NvMappedPlane {
                data: base.add(sp.offset),
                len: sp.len,
                stride_bytes: sp.stride_bytes,
                pixel_stride: sp.pixel_stride,
                _pad: 0,
            };
        }
    }
    // SAFETY: caller provided valid `out_plane_count` pointer.
    unsafe { *out_plane_count = count as u32 };
    true
}

unsafe extern "C" fn cpu_backing_unmap(_ctx: *mut c_void) {}

/// Zero-cost `#[repr(transparent)]` producer-defined external frame source identifier.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FrameSourceId(pub u32);

impl FrameSourceId {
    /// Unspecified / zero source identifier (`0`).
    pub const ZERO: Self = Self(0);

    /// Returns the raw `u32` source identifier.
    #[inline(always)]
    pub const fn raw(self) -> u32 {
        self.0
    }
}

impl From<u32> for FrameSourceId {
    #[inline(always)]
    fn from(v: u32) -> Self {
        Self(v)
    }
}

impl fmt::Display for FrameSourceId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Parameters for safely constructing a CPU-backed [`ExternalFrameLease`].
#[derive(Debug, Clone, Copy)]
pub struct CpuFrameDesc {
    /// Frame width in pixels (`> 0`).
    pub width: u32,
    /// Frame height in pixels (`> 0`).
    pub height: u32,
    /// Pixel format describing plane layout and bit depth.
    pub pixel_format: FramePixelFormat,
    /// Color primaries / YUV matrix space.
    pub color_space: FrameColorSpace,
    /// Electro-optical transfer function (sRGB, Linear, PQ, HLG).
    pub transfer: FrameTransfer,
    /// Sample quantization range (video/limited vs full).
    pub color_range: FrameColorRange,
    /// Clockwise display rotation in degrees (`0`, `90`, `180`, `270`).
    pub rotation_deg: u16,
    /// `true` if the frame should be mirrored horizontally (e.g. front camera preview).
    pub mirrored: bool,
    /// Producer-defined source identifier.
    pub source_id: FrameSourceId,
    /// Presentation timestamp in nanoseconds.
    pub timestamp_ns: u64,
    /// Monotonic frame sequence number.
    pub frame_seq: u64,
    /// Per-plane offsets, row strides, and pixel strides within the backing buffer.
    pub planes: [NvFramePlane; NV_VIDEO_FRAME_MAX_PLANES],
}

impl ExternalFrameLease {
    /// Wraps an already-retained `NvVideoFrame` from C/ObjC/JNI FFI.
    ///
    /// If validation fails, invokes `frame.release_fn` only when `version` matches and both
    /// `retain_fn` and `release_fn` are present, so invalid ingress descriptors cannot leak
    /// native buffers while untrusted pointers on version/callback mismatch are never invoked.
    ///
    /// **Double-free hazard:** Callers MUST NOT call `frame.release_fn` again on `Err` when
    /// `frame.version == NV_VIDEO_FRAME_VERSION` and both `retain_fn` and `release_fn` were
    /// `Some`, because `from_raw_owned` has already released that retain count. Rust producers
    /// constructing descriptors should call `frame.validate()?` before retaining or allocating
    /// `lease_ctx` (matching [`Self::from_cpu_buffer`]).
    ///
    /// # Safety
    /// The caller must transfer ownership of exactly one retain count of `frame` (matching
    /// `release_fn`), and all non-null callbacks (`retain_fn`, `release_fn`, `map_cpu_fn`,
    /// `unmap_cpu_fn`) must be thread-safe and valid for `frame.lease_ctx`.
    pub unsafe fn from_raw_owned(frame: NvVideoFrame) -> Result<Self, ExternalFrameError> {
        if let Err(err) = frame.validate() {
            if frame.version == NV_VIDEO_FRAME_VERSION
                && frame.retain_fn.is_some()
                && let Some(release) = frame.release_fn
            {
                // SAFETY: version matched and lease callbacks are symmetric; caller transferred one retain count.
                unsafe { release(frame.lease_ctx) };
            }
            return Err(err);
        }
        Ok(Self { frame })
    }

    /// Validates and retains a borrowed `NvVideoFrame` from FFI.
    ///
    /// Rejects descriptors without `retain_fn` / `release_fn` ([`ExternalFrameError::MissingLeaseCallbacks`])
    /// so a `'static` lease can never outlive an unretained backing buffer.
    ///
    /// # Safety
    /// `frame` must remain live for the duration of this call, and all non-null callbacks must be
    /// thread-safe and valid for `frame.lease_ctx`.
    pub unsafe fn from_raw_borrowed(frame: NvVideoFrame) -> Result<Self, ExternalFrameError> {
        frame.validate()?;
        let (Some(retain), Some(_)) = (frame.retain_fn, frame.release_fn) else {
            return Err(ExternalFrameError::MissingLeaseCallbacks);
        };
        // SAFETY: `frame` is live and `retain_fn` is thread-safe.
        unsafe { retain(frame.lease_ctx) };
        Ok(Self { frame })
    }

    /// Safe Rust constructor for CPU-backed frames (tests, headless, Web fallback).
    pub fn from_cpu_buffer(
        desc: CpuFrameDesc,
        data: Box<[u8]>,
    ) -> Result<Self, ExternalFrameError> {
        let plane_count = desc.pixel_format.plane_count();
        let mut flags = NV_FRAME_FLAG_CPU_MAPPABLE;
        if desc.mirrored {
            flags |= NV_FRAME_FLAG_MIRRORED;
        }
        let mut frame = NvVideoFrame {
            version: NV_VIDEO_FRAME_VERSION,
            plane_count,
            pixel_format: desc.pixel_format as u8,
            color_space: desc.color_space as u8,
            transfer: desc.transfer as u8,
            color_range: desc.color_range as u8,
            flags,
            _pad0: 0,
            width: desc.width,
            height: desc.height,
            rotation_deg: desc.rotation_deg,
            _pad1: 0,
            source_id: desc.source_id.raw(),
            timestamp_ns: desc.timestamp_ns,
            frame_seq: desc.frame_seq,
            planes: desc.planes,
            backing_kind: FrameBackingKind::CpuBuffer as u8,
            _pad2: [0; 3],
            raw_handle: 0,
            aux_handle: 0,
            lease_ctx: std::ptr::null_mut(),
            retain_fn: Some(cpu_backing_retain),
            release_fn: Some(cpu_backing_release),
            map_cpu_fn: Some(cpu_backing_map),
            unmap_cpu_fn: Some(cpu_backing_unmap),
            _reserved_ptr: std::ptr::null_mut(),
        };
        frame.validate()?;

        let mut spans = [CpuPlaneSpan::default(); NV_VIDEO_FRAME_MAX_PLANES];
        for (i, sp) in spans.iter_mut().enumerate().take(usize::from(plane_count)) {
            let p = desc.planes[i];
            let rows = if i == 0 {
                desc.height
            } else {
                desc.height.div_ceil(2)
            };
            let len = (p.stride_bytes as usize)
                .checked_mul(rows as usize)
                .ok_or(ExternalFrameError::InvalidDimensions)?;
            let end = (p.offset as usize)
                .checked_add(len)
                .ok_or(ExternalFrameError::InvalidDimensions)?;
            if end > data.len() {
                return Err(ExternalFrameError::BufferTooSmall {
                    expected: end,
                    actual: data.len(),
                });
            }
            *sp = CpuPlaneSpan {
                offset: p.offset as usize,
                len,
                stride_bytes: p.stride_bytes,
                pixel_stride: p.pixel_stride,
            };
        }

        let backing = Box::new(CpuFrameBacking {
            refs: AtomicUsize::new(1),
            data,
            plane_count: usize::from(plane_count),
            planes: spans,
        });
        let raw_ptr = Box::into_raw(backing) as *mut c_void;
        frame.lease_ctx = raw_ptr;
        frame.raw_handle = raw_ptr as usize as u64;
        Ok(Self { frame })
    }

    /// Returns a reference to the underlying C ABI [`NvVideoFrame`] descriptor.
    #[must_use]
    #[inline]
    pub const fn frame(&self) -> &NvVideoFrame {
        &self.frame
    }

    /// Maps CPU-accessible planes with zero heap allocations (`None` if non-CPU-mappable or failed).
    #[must_use]
    pub fn map_cpu(&self) -> Option<CpuPlanesGuard<'_>> {
        let map_fn = self.frame.map_cpu_fn?;
        let mut planes = [NvMappedPlane::default(); NV_VIDEO_FRAME_MAX_PLANES];
        let mut count = 0u32;
        // SAFETY: `planes` has capacity `NV_VIDEO_FRAME_MAX_PLANES`, `self` holds a live lease.
        let ok = unsafe {
            map_fn(
                self.frame.lease_ctx,
                planes.as_mut_ptr(),
                NV_VIDEO_FRAME_MAX_PLANES as u32,
                &mut count,
            )
        };
        if !ok {
            return None;
        }
        let expected = u32::from(self.frame.plane_count);
        let valid = count == expected
            && planes[..count as usize]
                .iter()
                .all(|p| p.len == 0 || (!p.data.is_null() && p.len <= isize::MAX as usize));
        if !valid {
            if let Some(unmap) = self.frame.unmap_cpu_fn {
                // SAFETY: `map_cpu_fn` returned `true` so pair with `unmap_cpu_fn` before failing.
                unsafe { unmap(self.frame.lease_ctx) };
            }
            return None;
        }
        Some(CpuPlanesGuard {
            frame: &self.frame,
            planes,
            plane_count: count as usize,
        })
    }
}
