//! Capability-agnostic zero-copy external frame C ABI (`NveVideoFrame`, `NveFramePlane`,
//! `NveMappedPlane`, [`ExternalTextureId`], colorimetry/pixel/backing enums, and lease/CPU-map
//! callbacks).
//!
//! Single source of truth via `#[derive(NveAbi)]`, `abi_consts!`, and `abi_callbacks!`:
//! `nve codegen abi` emits C11/C++20, Swift, Java, Dart, and TypeScript bindings directly from
//! these definitions (`[INV:single-source-generated-abi]`).

use core::ffi::c_void;
use core::fmt;
use core::mem::{align_of, size_of};

use nve_abi_macros::{NveAbi, ReprEnum};

nve_abi_macros::abi_consts! {
    pub(crate) const EXTERNAL_FRAME_ABI_CONSTS;

    /// Wire/ABI version of `NveVideoFrame`.
    pub const NVE_VIDEO_FRAME_VERSION: u8 = 1;
    /// Maximum planar count supported by `NveVideoFrame` (BGRA8=1, NV12/P010=2, YUV420_888=3).
    pub const NVE_VIDEO_FRAME_MAX_PLANES: usize = 3;
    /// Frame flag: content is horizontally mirrored relative to natural upright presentation.
    #[nve_abi(hex)]
    pub const NVE_FRAME_FLAG_MIRRORED: u8 = 1 << 0;
    /// Frame flag: backing buffer lives on a GPU / hardware surface (`IOSurface`, `AHardwareBuffer`, etc.).
    #[nve_abi(hex)]
    pub const NVE_FRAME_FLAG_GPU_BACKED: u8 = 1 << 1;
    /// Frame flag: `map_cpu_fn` can yield readable CPU plane slices without tearing down GPU ownership.
    #[nve_abi(hex)]
    pub const NVE_FRAME_FLAG_CPU_MAPPABLE: u8 = 1 << 2;
}

/// Typed opaque handle identifying an external texture / frame source (`0` = invalid/unbound).
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, NveAbi)]
#[nve_abi(name = "NveExternalTextureId")]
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
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, ReprEnum, NveAbi)]
#[nve_abi(name = "NveFramePixelFormat", c_prefix = "NVE_FRAME_PIXEL_FORMAT_")]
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
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, ReprEnum, NveAbi)]
#[nve_abi(name = "NveFrameColorSpace", c_prefix = "NVE_FRAME_COLOR_SPACE_")]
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
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, ReprEnum, NveAbi)]
#[nve_abi(name = "NveFrameTransfer", c_prefix = "NVE_FRAME_TRANSFER_")]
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
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, ReprEnum, NveAbi)]
#[nve_abi(name = "NveFrameColorRange", c_prefix = "NVE_FRAME_COLOR_RANGE_")]
pub enum FrameColorRange {
    #[default]
    Unspecified = 0,
    Video = 1,
    Full = 2,
}

/// Native backing handle tag for [`NveVideoFrame::backing_kind`].
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, ReprEnum, NveAbi)]
#[nve_abi(name = "NveFrameBackingKind", c_prefix = "NVE_FRAME_BACKING_")]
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
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, NveAbi)]
#[nve_abi(size = 12)]
pub struct NveFramePlane {
    #[nve_abi(offset = 0)]
    pub offset: u32,
    #[nve_abi(offset = 4)]
    pub stride_bytes: u32,
    #[nve_abi(offset = 8)]
    pub pixel_stride: u16,
    #[nve_abi(offset = 10)]
    pub _pad: u16,
}

/// `#[repr(C)]` mapped CPU plane slice returned by [`NveFrameMapCpuFn`].
#[repr(C)]
#[derive(Debug, Clone, Copy, NveAbi)]
#[nve_abi(size_64 = 24)]
pub struct NveMappedPlane {
    #[nve_abi(offset = 0)]
    pub data: *const u8,
    #[nve_abi(offset64 = 8)]
    pub len: usize,
    #[nve_abi(offset64 = 16)]
    pub stride_bytes: u32,
    #[nve_abi(offset64 = 20)]
    pub pixel_stride: u16,
    #[nve_abi(offset64 = 22)]
    pub _pad: u16,
}

impl Default for NveMappedPlane {
    #[inline]
    fn default() -> Self {
        Self {
            data: core::ptr::null(),
            len: 0,
            stride_bytes: 0,
            pixel_stride: 0,
            _pad: 0,
        }
    }
}

nve_abi_macros::abi_callbacks! {
    pub(crate) const EXTERNAL_FRAME_ABI_CALLBACKS;

    /// Increments the backing buffer's reference count (`Clone` on `ExternalFrameLease`).
    pub type NveFrameRetainFn = unsafe extern "C" fn(ctx: *mut c_void);
    /// Decrements the backing buffer's reference count (`Drop` on `ExternalFrameLease`).
    pub type NveFrameReleaseFn = unsafe extern "C" fn(ctx: *mut c_void);
    /// Maps readable CPU planes into `out_planes[..max_planes]`, writing plane count to `out_plane_count`.
    pub type NveFrameMapCpuFn = unsafe extern "C" fn(
        ctx: *mut c_void,
        out_planes: *mut NveMappedPlane,
        max_planes: u32,
        out_plane_count: *mut u32,
    ) -> bool;
    /// Releases a CPU mapping previously acquired via `NveFrameMapCpuFn`.
    pub type NveFrameUnmapCpuFn = unsafe extern "C" fn(ctx: *mut c_void);
}

/// Multi-planar, colorimetry-aware, lifetime-managed `#[repr(C)]` external frame descriptor.
#[repr(C)]
#[derive(Debug, Clone, Copy, NveAbi)]
#[nve_abi(size_64 = 144)]
pub struct NveVideoFrame {
    #[nve_abi(offset = 0)]
    pub version: u8,
    #[nve_abi(offset = 1)]
    pub plane_count: u8,
    #[nve_abi(offset = 2)]
    pub pixel_format: u8,
    #[nve_abi(offset = 3)]
    pub color_space: u8,
    #[nve_abi(offset = 4)]
    pub transfer: u8,
    #[nve_abi(offset = 5)]
    pub color_range: u8,
    #[nve_abi(offset = 6)]
    pub flags: u8,
    #[nve_abi(offset = 7)]
    pub _pad0: u8,
    #[nve_abi(offset = 8)]
    pub width: u32,
    #[nve_abi(offset = 12)]
    pub height: u32,
    #[nve_abi(offset = 16)]
    pub rotation_deg: u16,
    #[nve_abi(offset = 18)]
    pub _pad1: u16,
    #[nve_abi(offset = 20)]
    pub source_id: u32,
    #[nve_abi(offset = 24)]
    pub timestamp_ns: u64,
    #[nve_abi(offset = 32)]
    pub frame_seq: u64,
    #[nve_abi(offset = 40, c_type = "[NveFramePlane; 3]")]
    pub planes: [NveFramePlane; NVE_VIDEO_FRAME_MAX_PLANES],
    #[nve_abi(offset = 76)]
    pub backing_kind: u8,
    #[nve_abi(offset = 77)]
    pub _pad2: [u8; 3],
    #[nve_abi(offset = 80)]
    pub raw_handle: u64,
    #[nve_abi(offset = 88)]
    pub aux_handle: u64,
    #[nve_abi(offset = 96)]
    pub lease_ctx: *mut c_void,
    #[nve_abi(offset64 = 104)]
    pub retain_fn: Option<NveFrameRetainFn>,
    #[nve_abi(offset64 = 112)]
    pub release_fn: Option<NveFrameReleaseFn>,
    #[nve_abi(offset64 = 120)]
    pub map_cpu_fn: Option<NveFrameMapCpuFn>,
    #[nve_abi(offset64 = 128)]
    pub unmap_cpu_fn: Option<NveFrameUnmapCpuFn>,
    #[nve_abi(offset64 = 136)]
    pub _reserved_ptr: *mut c_void,
}

const PTR_SIZE: usize = size_of::<*mut c_void>();
const VIDEO_FRAME_RAW_END: usize = 96 + 6 * PTR_SIZE;
const VIDEO_FRAME_ALIGN: usize = align_of::<NveVideoFrame>();
/// Exact byte size of [`NveVideoFrame`] on the current target (`144` on 64-bit, `120` on 32-bit).
pub const NVE_VIDEO_FRAME_SIZE: usize =
    (VIDEO_FRAME_RAW_END + VIDEO_FRAME_ALIGN - 1) & !(VIDEO_FRAME_ALIGN - 1);

/// Ingress validation failure for [`NveVideoFrame`] / `ExternalFrameLease`.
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
