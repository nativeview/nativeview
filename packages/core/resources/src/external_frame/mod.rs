//! Capability-agnostic zero-copy external frame ABI (`NveVideoFrame`), RAII [`ExternalFrameLease`],
//! non-blocking [`FrameBackpressureGate`], and atomic-fast-path [`LatestFrameSlot`].
//!
//! Designed to cross Rust / C / C++ / Objective-C / JNI / WASM boundaries with zero heap
//! allocations on clone, drop, publish, take, peek, and CPU plane mapping.

mod lease;
mod source;
mod sync;

use std::ffi::c_void;
use std::fmt;
use std::mem::{align_of, offset_of, size_of};

use nve_abi::ReprEnum;

pub use lease::{CpuFrameDesc, CpuPlanesGuard, ExternalFrameLease};
pub use source::{
    ExternalFrameHub, ExternalFrameRegistry, ExternalFrameSource, ExternalSourceHandle,
};
pub use sync::{
    FrameBackpressureGate, FramePermit, FrameWakeFn, LatestFrameSlot, OwnedFramePermit,
    DEFAULT_MAX_IN_FLIGHT_FRAMES, MAX_IN_FLIGHT_FRAMES,
};

/// Capability-neutral alias for [`NveVideoFrame`] used by backend rendering seams.
pub type ExternalFrame = NveVideoFrame;

/// Wire/ABI version of [`NveVideoFrame`].
pub const NVE_VIDEO_FRAME_VERSION: u8 = 1;

/// Maximum planar count supported by [`NveVideoFrame`] (BGRA8=1, NV12/P010=2, YUV420_888=3).
pub const NVE_VIDEO_FRAME_MAX_PLANES: usize = 3;

/// Frame flag: content is horizontally mirrored relative to natural upright presentation.
pub const NVE_FRAME_FLAG_MIRRORED: u8 = 1 << 0;
/// Frame flag: backing buffer lives on a GPU / hardware surface (`IOSurface`, `AHardwareBuffer`, etc.).
pub const NVE_FRAME_FLAG_GPU_BACKED: u8 = 1 << 1;
/// Frame flag: `map_cpu_fn` can yield readable CPU plane slices without tearing down GPU ownership.
pub const NVE_FRAME_FLAG_CPU_MAPPABLE: u8 = 1 << 2;

/// Typed opaque handle identifying an external texture / frame source (`0` = invalid/unbound).
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct ExternalTextureId(u64);

impl ExternalTextureId {
    pub const NONE: Self = Self(0);

    #[must_use]
    #[inline(always)]
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    #[must_use]
    #[inline(always)]
    pub const fn raw(self) -> u64 {
        self.0
    }

    #[must_use]
    #[inline(always)]
    pub const fn is_valid(self) -> bool {
        self.0 != 0
    }
}

impl fmt::Display for ExternalTextureId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ExternalTextureId({})", self.0)
    }
}

/// Pixel format discriminant for [`NveVideoFrame::pixel_format`].
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, ReprEnum)]
pub enum FramePixelFormat {
    #[default]
    Bgra8 = 0,
    Rgba8 = 1,
    Nv12 = 2,
    P010 = 3,
    Yuv420_888 = 4,
}

impl FramePixelFormat {
    /// Indexed by discriminant (`Bgra8=0, Rgba8=1, Nv12=2, P010=3, Yuv420_888=4`).
    const PLANE_COUNTS: [u8; 5] = [1, 1, 2, 2, 3];
    const PLANE0_BPP: [u32; 5] = [4, 4, 1, 2, 1];
    /// Fixed bytes per chroma sample pair (`width.div_ceil(2)`) for planes >= 1;
    /// `0` signals variable `pixel_stride` (`Yuv420_888` U/V planes).
    const CHROMA_FIXED_BPP: [u32; 5] = [0, 0, 2, 4, 0];

    /// Expected number of planes for this pixel format (branchless const table lookup).
    #[must_use]
    #[inline]
    pub const fn plane_count(self) -> u8 {
        Self::PLANE_COUNTS[self as usize]
    }

    /// Minimum byte stride of `plane_idx` for `width` pixels (`None` if `width == 0`,
    /// `plane_idx >= self.plane_count()`, or arithmetic overflows `u32`).
    #[must_use]
    #[inline]
    pub const fn min_plane_stride(
        self,
        plane_idx: u8,
        width: u32,
        pixel_stride: u16,
    ) -> Option<u32> {
        let idx = self as usize;
        if width == 0 || plane_idx >= Self::PLANE_COUNTS[idx] {
            return None;
        }
        if plane_idx == 0 {
            return width.checked_mul(Self::PLANE0_BPP[idx]);
        }
        let chroma_w = width.div_ceil(2);
        let fixed_bpp = Self::CHROMA_FIXED_BPP[idx];
        if fixed_bpp != 0 {
            chroma_w.checked_mul(fixed_bpp)
        } else {
            let ps = if pixel_stride > 1 {
                pixel_stride as u32
            } else {
                1
            };
            match (chroma_w - 1).checked_mul(ps) {
                Some(span) => span.checked_add(1),
                None => None,
            }
        }
    }

    /// Minimum byte stride of plane 0 for `width` pixels (`None` on `width == 0` or `u32` overflow).
    #[must_use]
    #[inline]
    pub const fn min_plane0_stride(self, width: u32) -> Option<u32> {
        self.min_plane_stride(0, width, 0)
    }
}

/// Color primaries / matrix discriminant for [`NveVideoFrame::color_space`].
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, ReprEnum)]
pub enum FrameColorSpace {
    #[default]
    Unspecified = 0,
    Srgb = 1,
    Rec601 = 2,
    Rec709 = 3,
    Bt2020 = 4,
    DisplayP3 = 5,
}

/// Transfer function discriminant for [`NveVideoFrame::transfer`].
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, ReprEnum)]
pub enum FrameTransfer {
    #[default]
    Unspecified = 0,
    Srgb = 1,
    Linear = 2,
    Hlg = 3,
    Pq = 4,
}

/// Quantization range discriminant for [`NveVideoFrame::color_range`].
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, ReprEnum)]
pub enum FrameColorRange {
    #[default]
    Unspecified = 0,
    Video = 1,
    Full = 2,
}

/// Native backing handle tag for [`NveVideoFrame::backing_kind`].
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, ReprEnum)]
pub enum FrameBackingKind {
    #[default]
    CpuBuffer = 0,
    Iosurface = 1,
    CvPixelBuffer = 2,
    AndroidHardwareBuffer = 3,
    D3d11SharedHandle = 4,
    DmaBuf = 5,
    WebVideoFrame = 6,
}

/// 12-byte `#[repr(C)]` plane geometry descriptor inside [`NveVideoFrame`].
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct NveFramePlane {
    pub offset: u32,
    pub stride_bytes: u32,
    pub pixel_stride: u16,
    pub _pad: u16,
}

const _: () = {
    assert!(size_of::<NveFramePlane>() == 12);
    assert!(offset_of!(NveFramePlane, offset) == 0);
    assert!(offset_of!(NveFramePlane, stride_bytes) == 4);
    assert!(offset_of!(NveFramePlane, pixel_stride) == 8);
    assert!(offset_of!(NveFramePlane, _pad) == 10);
};

/// `#[repr(C)]` mapped CPU plane slice returned by [`NveFrameMapCpuFn`].
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct NveMappedPlane {
    pub data: *const u8,
    pub len: usize,
    pub stride_bytes: u32,
    pub pixel_stride: u16,
    pub _pad: u16,
}

impl Default for NveMappedPlane {
    #[inline]
    fn default() -> Self {
        Self {
            data: std::ptr::null(),
            len: 0,
            stride_bytes: 0,
            pixel_stride: 0,
            _pad: 0,
        }
    }
}

const PTR_SIZE: usize = size_of::<*mut c_void>();

const _: () = {
    assert!(offset_of!(NveMappedPlane, data) == 0);
    assert!(offset_of!(NveMappedPlane, len) == PTR_SIZE);
    assert!(offset_of!(NveMappedPlane, stride_bytes) == 2 * PTR_SIZE);
    assert!(offset_of!(NveMappedPlane, pixel_stride) == 2 * PTR_SIZE + 4);
    assert!(offset_of!(NveMappedPlane, _pad) == 2 * PTR_SIZE + 6);
    assert!(size_of::<NveMappedPlane>() == 2 * PTR_SIZE + 8);
};

/// Increments the backing buffer's reference count (`Clone` on [`ExternalFrameLease`]).
pub type NveFrameRetainFn = unsafe extern "C" fn(ctx: *mut c_void);
/// Decrements the backing buffer's reference count (`Drop` on [`ExternalFrameLease`]).
pub type NveFrameReleaseFn = unsafe extern "C" fn(ctx: *mut c_void);
/// Maps readable CPU planes into `out_planes[..max_planes]`, writing plane count to `out_plane_count`.
pub type NveFrameMapCpuFn = unsafe extern "C" fn(
    ctx: *mut c_void,
    out_planes: *mut NveMappedPlane,
    max_planes: u32,
    out_plane_count: *mut u32,
) -> bool;
/// Releases a CPU mapping previously acquired via [`NveFrameMapCpuFn`].
pub type NveFrameUnmapCpuFn = unsafe extern "C" fn(ctx: *mut c_void);

/// Multi-planar, colorimetry-aware, lifetime-managed `#[repr(C)]` external frame descriptor.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct NveVideoFrame {
    pub version: u8,
    pub plane_count: u8,
    pub pixel_format: u8,
    pub color_space: u8,
    pub transfer: u8,
    pub color_range: u8,
    pub flags: u8,
    pub _pad0: u8,
    pub width: u32,
    pub height: u32,
    pub rotation_deg: u16,
    pub _pad1: u16,
    pub source_id: u32,
    pub timestamp_ns: u64,
    pub frame_seq: u64,
    pub planes: [NveFramePlane; NVE_VIDEO_FRAME_MAX_PLANES],
    pub backing_kind: u8,
    pub _pad2: [u8; 3],
    pub raw_handle: u64,
    pub aux_handle: u64,
    pub lease_ctx: *mut c_void,
    pub retain_fn: Option<NveFrameRetainFn>,
    pub release_fn: Option<NveFrameReleaseFn>,
    pub map_cpu_fn: Option<NveFrameMapCpuFn>,
    pub unmap_cpu_fn: Option<NveFrameUnmapCpuFn>,
    pub _reserved_ptr: *mut c_void,
}

const VIDEO_FRAME_RAW_END: usize = 96 + 6 * PTR_SIZE;
const VIDEO_FRAME_ALIGN: usize = align_of::<NveVideoFrame>();
pub const NVE_VIDEO_FRAME_SIZE: usize =
    (VIDEO_FRAME_RAW_END + VIDEO_FRAME_ALIGN - 1) & !(VIDEO_FRAME_ALIGN - 1);

// Compile-time ABI layout locks ([INV:abi-repr-c-locks]).
const _: () = {
    assert!(offset_of!(NveVideoFrame, version) == 0);
    assert!(offset_of!(NveVideoFrame, plane_count) == 1);
    assert!(offset_of!(NveVideoFrame, pixel_format) == 2);
    assert!(offset_of!(NveVideoFrame, color_space) == 3);
    assert!(offset_of!(NveVideoFrame, transfer) == 4);
    assert!(offset_of!(NveVideoFrame, color_range) == 5);
    assert!(offset_of!(NveVideoFrame, flags) == 6);
    assert!(offset_of!(NveVideoFrame, _pad0) == 7);
    assert!(offset_of!(NveVideoFrame, width) == 8);
    assert!(offset_of!(NveVideoFrame, height) == 12);
    assert!(offset_of!(NveVideoFrame, rotation_deg) == 16);
    assert!(offset_of!(NveVideoFrame, _pad1) == 18);
    assert!(offset_of!(NveVideoFrame, source_id) == 20);
    assert!(offset_of!(NveVideoFrame, timestamp_ns) == 24);
    assert!(offset_of!(NveVideoFrame, frame_seq) == 32);
    assert!(offset_of!(NveVideoFrame, planes) == 40);
    assert!(offset_of!(NveVideoFrame, backing_kind) == 76);
    assert!(offset_of!(NveVideoFrame, _pad2) == 77);
    assert!(offset_of!(NveVideoFrame, raw_handle) == 80);
    assert!(offset_of!(NveVideoFrame, aux_handle) == 88);
    assert!(offset_of!(NveVideoFrame, lease_ctx) == 96);
    assert!(offset_of!(NveVideoFrame, retain_fn) == 96 + PTR_SIZE);
    assert!(offset_of!(NveVideoFrame, release_fn) == 96 + 2 * PTR_SIZE);
    assert!(offset_of!(NveVideoFrame, map_cpu_fn) == 96 + 3 * PTR_SIZE);
    assert!(offset_of!(NveVideoFrame, unmap_cpu_fn) == 96 + 4 * PTR_SIZE);
    assert!(offset_of!(NveVideoFrame, _reserved_ptr) == 96 + 5 * PTR_SIZE);
    assert!(VIDEO_FRAME_RAW_END == NVE_VIDEO_FRAME_SIZE);
    assert!(size_of::<NveVideoFrame>() == NVE_VIDEO_FRAME_SIZE);
};

/// Ingress validation failure for [`NveVideoFrame`] / [`ExternalFrameLease`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExternalFrameError {
    UnsupportedVersion(u8),
    InvalidDimensions,
    InvalidPlaneCount(u8),
    InvalidPixelFormat(u8),
    InvalidColorSpace(u8),
    InvalidTransfer(u8),
    InvalidColorRange(u8),
    InvalidBackingKind(u8),
    InvalidRotation(u16),
    InvalidStride { plane: u8, stride: u32 },
    AsymmetricLeaseCallbacks,
    MissingLeaseCallbacks,
    MissingCpuMapCallback,
    BufferTooSmall { expected: usize, actual: usize },
}

impl fmt::Display for ExternalFrameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for ExternalFrameError {}

impl NveVideoFrame {
    /// Validates every structural invariant at ingress so hot reads stay branch-minimal.
    pub fn validate(&self) -> Result<(), ExternalFrameError> {
        if self.version != NVE_VIDEO_FRAME_VERSION {
            return Err(ExternalFrameError::UnsupportedVersion(self.version));
        }
        if self.width == 0 || self.height == 0 {
            return Err(ExternalFrameError::InvalidDimensions);
        }
        let fmt = FramePixelFormat::try_from_u8(self.pixel_format)
            .ok_or(ExternalFrameError::InvalidPixelFormat(self.pixel_format))?;
        let _ = FrameColorSpace::try_from_u8(self.color_space)
            .ok_or(ExternalFrameError::InvalidColorSpace(self.color_space))?;
        let _ = FrameTransfer::try_from_u8(self.transfer)
            .ok_or(ExternalFrameError::InvalidTransfer(self.transfer))?;
        let _ = FrameColorRange::try_from_u8(self.color_range)
            .ok_or(ExternalFrameError::InvalidColorRange(self.color_range))?;
        let _ = FrameBackingKind::try_from_u8(self.backing_kind)
            .ok_or(ExternalFrameError::InvalidBackingKind(self.backing_kind))?;
        if !matches!(self.rotation_deg, 0 | 90 | 180 | 270) {
            return Err(ExternalFrameError::InvalidRotation(self.rotation_deg));
        }
        if self.plane_count == 0
            || usize::from(self.plane_count) > NVE_VIDEO_FRAME_MAX_PLANES
            || self.plane_count != fmt.plane_count()
        {
            return Err(ExternalFrameError::InvalidPlaneCount(self.plane_count));
        }
        for i in 0..usize::from(self.plane_count) {
            let min_stride = fmt
                .min_plane_stride(i as u8, self.width, self.planes[i].pixel_stride)
                .ok_or(ExternalFrameError::InvalidDimensions)?;
            if self.planes[i].stride_bytes < min_stride {
                return Err(ExternalFrameError::InvalidStride {
                    plane: i as u8,
                    stride: self.planes[i].stride_bytes,
                });
            }
        }
        if self.retain_fn.is_some() != self.release_fn.is_some() {
            return Err(ExternalFrameError::AsymmetricLeaseCallbacks);
        }
        if self.is_cpu_mappable() && self.map_cpu_fn.is_none() {
            return Err(ExternalFrameError::MissingCpuMapCallback);
        }
        Ok(())
    }

    #[inline]
    pub fn pixel_format_enum(&self) -> Option<FramePixelFormat> {
        FramePixelFormat::try_from_u8(self.pixel_format)
    }

    #[inline]
    pub fn backing_kind_enum(&self) -> Option<FrameBackingKind> {
        FrameBackingKind::try_from_u8(self.backing_kind)
    }

    #[inline]
    pub fn color_space_enum(&self) -> Option<FrameColorSpace> {
        FrameColorSpace::try_from_u8(self.color_space)
    }

    #[inline]
    pub fn color_range_enum(&self) -> Option<FrameColorRange> {
        FrameColorRange::try_from_u8(self.color_range)
    }

    #[inline]
    pub fn transfer_enum(&self) -> Option<FrameTransfer> {
        FrameTransfer::try_from_u8(self.transfer)
    }

    #[inline]
    pub const fn is_mirrored(&self) -> bool {
        (self.flags & NVE_FRAME_FLAG_MIRRORED) != 0
    }

    #[inline]
    pub const fn is_gpu_backed(&self) -> bool {
        (self.flags & NVE_FRAME_FLAG_GPU_BACKED) != 0
    }

    #[inline]
    pub const fn is_cpu_mappable(&self) -> bool {
        (self.flags & NVE_FRAME_FLAG_CPU_MAPPABLE) != 0
    }
}
