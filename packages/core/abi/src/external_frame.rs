//! Capability-agnostic zero-copy external frame C ABI (`NvVideoFrame`, `NvFramePlane`,
//! `NvMappedPlane`, [`ExternalTextureId`], colorimetry/pixel/backing enums, and lease/CPU-map
//! callbacks).
//!
//! Single source of truth via `#[derive(NvAbi)]`, `abi_consts!`, and `abi_callbacks!`:
//! `nv codegen abi` emits C11/C++20, Swift, Java, Dart, and TypeScript bindings directly from
//! these definitions (`[INV:single-source-generated-abi]`).

use core::ffi::c_void;
use core::fmt;
use core::mem::size_of;

use nativeview_abi_macros::{NvAbi, ReprEnum};

nativeview_abi_macros::abi_consts! {
    pub(crate) const EXTERNAL_FRAME_ABI_CONSTS;

    /// Wire/ABI version of `NvVideoFrame`.
    pub const NV_VIDEO_FRAME_VERSION: u8 = 1;
    /// Maximum planar count supported by `NvVideoFrame` (BGRA8=1, NV12/P010=2, YUV420_888=3).
    pub const NV_VIDEO_FRAME_MAX_PLANES: usize = 3;
    /// Frame flag: content is horizontally mirrored relative to natural upright presentation.
    #[nativeview_abi(hex)]
    pub const NV_FRAME_FLAG_MIRRORED: u8 = 1 << 0;
    /// Frame flag: backing buffer lives on a GPU / hardware surface (`IOSurface`, `AHardwareBuffer`, etc.).
    #[nativeview_abi(hex)]
    pub const NV_FRAME_FLAG_GPU_BACKED: u8 = 1 << 1;
    /// Frame flag: `map_cpu_fn` can yield readable CPU plane slices without tearing down GPU ownership.
    #[nativeview_abi(hex)]
    pub const NV_FRAME_FLAG_CPU_MAPPABLE: u8 = 1 << 2;
}

/// Typed opaque handle identifying an external texture / frame source (`0` = invalid/unbound).
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, NvAbi)]
#[nativeview_abi(name = "NvExternalTextureId")]
pub struct ExternalTextureId(u64);

impl ExternalTextureId {
    /// Invalid / unbound external texture sentinel (`0`).
    pub const NONE: Self = Self(0);

    /// Wraps a raw `u64` external texture identifier.
    #[must_use]
    #[inline(always)]
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    /// Returns the underlying raw `u64` identifier.
    #[must_use]
    #[inline(always)]
    pub const fn raw(self) -> u64 {
        self.0
    }

    /// Returns `true` when this identifier is non-zero (`self != Self::NONE`).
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

/// Pixel format discriminant for [`NvVideoFrame::pixel_format`].
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, ReprEnum, NvAbi)]
#[nativeview_abi(name = "NvFramePixelFormat", c_prefix = "NV_FRAME_PIXEL_FORMAT_")]
pub enum FramePixelFormat {
    /// Packed 8-bit-per-channel BGRA (1 plane, 4 bytes/pixel).
    #[default]
    Bgra8 = 0,
    /// Packed 8-bit-per-channel RGBA (1 plane, 4 bytes/pixel).
    Rgba8 = 1,
    /// Semi-planar 8-bit 4:2:0 Y + interleaved UV (2 planes).
    Nv12 = 2,
    /// Semi-planar 10-bit (MSB-aligned in `u16`) 4:2:0 Y + interleaved UV (2 planes).
    P010 = 3,
    /// Tri-planar 8-bit 4:2:0 Y + U + V with arbitrary chroma `pixel_stride` (3 planes).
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

/// Color primaries / matrix discriminant for [`NvVideoFrame::color_space`].
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, ReprEnum, NvAbi)]
#[nativeview_abi(name = "NvFrameColorSpace", c_prefix = "NV_FRAME_COLOR_SPACE_")]
pub enum FrameColorSpace {
    /// Color primaries/matrix not specified by producer.
    #[default]
    Unspecified = 0,
    /// Standard sRGB / IEC 61966-2-1 primaries.
    Srgb = 1,
    /// ITU-R BT.601 SDTV primaries/matrix.
    Rec601 = 2,
    /// ITU-R BT.709 HDTV primaries/matrix.
    Rec709 = 3,
    /// ITU-R BT.2020 UHD/HDR wide-gamut primaries/matrix.
    Bt2020 = 4,
    /// Apple Display P3 wide-gamut primaries.
    DisplayP3 = 5,
}

/// Transfer function discriminant for [`NvVideoFrame::transfer`].
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, ReprEnum, NvAbi)]
#[nativeview_abi(name = "NvFrameTransfer", c_prefix = "NV_FRAME_TRANSFER_")]
pub enum FrameTransfer {
    /// Transfer curve not specified by producer.
    #[default]
    Unspecified = 0,
    /// Standard sRGB piecewise transfer curve.
    Srgb = 1,
    /// Scene-linear transfer (`gamma = 1.0`).
    Linear = 2,
    /// Hybrid Log-Gamma HDR transfer (ITU-R BT.2100 HLG).
    Hlg = 3,
    /// Perceptual Quantizer HDR transfer (SMPTE ST 2084 / BT.2100 PQ).
    Pq = 4,
}

/// Quantization range discriminant for [`NvVideoFrame::color_range`].
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, ReprEnum, NvAbi)]
#[nativeview_abi(name = "NvFrameColorRange", c_prefix = "NV_FRAME_COLOR_RANGE_")]
pub enum FrameColorRange {
    /// Quantization range not specified by producer.
    #[default]
    Unspecified = 0,
    /// Limited/studio video range (`16..=235` luma, `16..=240` chroma).
    Video = 1,
    /// Full quantization range (`0..=255`).
    Full = 2,
}

/// Native backing handle tag for [`NvVideoFrame::backing_kind`].
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, ReprEnum, NvAbi)]
#[nativeview_abi(name = "NvFrameBackingKind", c_prefix = "NV_FRAME_BACKING_")]
pub enum FrameBackingKind {
    /// Host-memory CPU buffer accessed via `map_cpu_fn`.
    #[default]
    CpuBuffer = 0,
    /// Apple `IOSurfaceRef` GPU-backed surface.
    Iosurface = 1,
    /// Apple CoreVideo `CVPixelBufferRef`.
    CvPixelBuffer = 2,
    /// Android `AHardwareBuffer` native handle.
    AndroidHardwareBuffer = 3,
    /// Windows Direct3D 11 shared NT/DXGI texture handle.
    D3d11SharedHandle = 4,
    /// Linux DMA-BUF file descriptor.
    DmaBuf = 5,
    /// WebCodecs `VideoFrame` JS handle.
    WebVideoFrame = 6,
}

/// 12-byte `#[repr(C)]` plane geometry descriptor inside [`NvVideoFrame`].
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, NvAbi)]
#[nativeview_abi(size = 12)]
pub struct NvFramePlane {
    /// Byte offset of this plane from the start of the backing allocation.
    #[nativeview_abi(offset = 0)]
    pub offset: u32,
    /// Row stride in bytes between consecutive scanlines of this plane.
    #[nativeview_abi(offset = 4)]
    pub stride_bytes: u32,
    /// Horizontal byte stride between adjacent samples (`0` or `1` for tightly packed planes).
    #[nativeview_abi(offset = 8)]
    pub pixel_stride: u16,
    /// Explicit alignment padding (`0`).
    #[nativeview_abi(offset = 10)]
    pub _pad: u16,
}

/// `#[repr(C)]` mapped CPU plane slice returned by [`NvFrameMapCpuFn`].
#[repr(C)]
#[derive(Debug, Clone, Copy, NvAbi)]
#[nativeview_abi(size_64 = 24)]
pub struct NvMappedPlane {
    /// Readable CPU pointer to the start of the mapped plane.
    #[nativeview_abi(offset = 0)]
    pub data: *const u8,
    /// Total readable byte length of the mapped plane.
    #[nativeview_abi(offset64 = 8)]
    pub len: usize,
    /// Row stride in bytes between consecutive scanlines.
    #[nativeview_abi(offset64 = 16)]
    pub stride_bytes: u32,
    /// Horizontal byte stride between adjacent samples.
    #[nativeview_abi(offset64 = 20)]
    pub pixel_stride: u16,
    /// Explicit alignment padding (`0`).
    #[nativeview_abi(offset64 = 22)]
    pub _pad: u16,
}

impl Default for NvMappedPlane {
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

nativeview_abi_macros::abi_callbacks! {
    pub(crate) const EXTERNAL_FRAME_ABI_CALLBACKS;

    /// Increments the backing buffer's reference count (`Clone` on `ExternalFrameLease`).
    pub type NvFrameRetainFn = unsafe extern "C" fn(ctx: *mut c_void);
    /// Decrements the backing buffer's reference count (`Drop` on `ExternalFrameLease`).
    pub type NvFrameReleaseFn = unsafe extern "C" fn(ctx: *mut c_void);
    /// Maps readable CPU planes into `out_planes[..max_planes]`, writing plane count to `out_plane_count`.
    pub type NvFrameMapCpuFn = unsafe extern "C" fn(
        ctx: *mut c_void,
        out_planes: *mut NvMappedPlane,
        max_planes: u32,
        out_plane_count: *mut u32,
    ) -> bool;
    /// Releases a CPU mapping previously acquired via `NvFrameMapCpuFn`.
    pub type NvFrameUnmapCpuFn = unsafe extern "C" fn(ctx: *mut c_void);
}

/// Multi-planar, colorimetry-aware, lifetime-managed `#[repr(C)]` external frame descriptor.
#[repr(C)]
#[derive(Debug, Clone, Copy, NvAbi)]
#[nativeview_abi(size_64 = 144)]
pub struct NvVideoFrame {
    /// ABI version (must equal [`NV_VIDEO_FRAME_VERSION`]).
    #[nativeview_abi(offset = 0)]
    pub version: u8,
    /// Number of valid entries in `planes` (`1..=3`, matching `pixel_format`).
    #[nativeview_abi(offset = 1)]
    pub plane_count: u8,
    /// Raw [`FramePixelFormat`] discriminant.
    #[nativeview_abi(offset = 2)]
    pub pixel_format: u8,
    /// Raw [`FrameColorSpace`] discriminant.
    #[nativeview_abi(offset = 3)]
    pub color_space: u8,
    /// Raw [`FrameTransfer`] discriminant.
    #[nativeview_abi(offset = 4)]
    pub transfer: u8,
    /// Raw [`FrameColorRange`] discriminant.
    #[nativeview_abi(offset = 5)]
    pub color_range: u8,
    /// Bitwise OR of `NV_FRAME_FLAG_*` flags.
    #[nativeview_abi(offset = 6)]
    pub flags: u8,
    /// Explicit alignment padding (`0`).
    #[nativeview_abi(offset = 7)]
    pub _pad0: u8,
    /// Frame width in pixels (`> 0`).
    #[nativeview_abi(offset = 8)]
    pub width: u32,
    /// Frame height in pixels (`> 0`).
    #[nativeview_abi(offset = 12)]
    pub height: u32,
    /// Clockwise display rotation in degrees (`0`, `90`, `180`, or `270`).
    #[nativeview_abi(offset = 16)]
    pub rotation_deg: u16,
    /// Explicit alignment padding (`0`).
    #[nativeview_abi(offset = 18)]
    pub _pad1: u16,
    /// Producer-assigned source stream identifier.
    #[nativeview_abi(offset = 20)]
    pub source_id: u32,
    /// Presentation/capture timestamp in nanoseconds.
    #[nativeview_abi(offset = 24)]
    pub timestamp_ns: u64,
    /// Monotonic producer frame sequence number.
    #[nativeview_abi(offset = 32)]
    pub frame_seq: u64,
    /// Per-plane offset and stride metadata (first `plane_count` entries are valid).
    #[nativeview_abi(offset = 40, c_type = "[NvFramePlane; 3]")]
    pub planes: [NvFramePlane; NV_VIDEO_FRAME_MAX_PLANES],
    /// Raw [`FrameBackingKind`] discriminant.
    #[nativeview_abi(offset = 76)]
    pub backing_kind: u8,
    /// Explicit alignment padding (`[0; 3]`).
    #[nativeview_abi(offset = 77)]
    pub _pad2: [u8; 3],
    /// Primary platform-native buffer handle (`IOSurfaceRef`, `AHardwareBuffer*`, DMA-BUF fd, etc.).
    #[nativeview_abi(offset = 80)]
    pub raw_handle: u64,
    /// Auxiliary platform handle (e.g. DRM modifier or DXGI keyed-mutex token).
    #[nativeview_abi(offset = 88)]
    pub aux_handle: u64,
    /// Opaque context pointer passed to `retain_fn`, `release_fn`, `map_cpu_fn`, and `unmap_cpu_fn`.
    #[nativeview_abi(offset = 96)]
    pub lease_ctx: *mut c_void,
    /// Optional reference-count increment callback paired with `release_fn`.
    #[nativeview_abi(offset64 = 104)]
    pub retain_fn: Option<NvFrameRetainFn>,
    /// Optional reference-count decrement callback paired with `retain_fn`.
    #[nativeview_abi(offset64 = 112)]
    pub release_fn: Option<NvFrameReleaseFn>,
    /// Optional CPU plane mapping callback (required when [`NV_FRAME_FLAG_CPU_MAPPABLE`] is set).
    #[nativeview_abi(offset64 = 120)]
    pub map_cpu_fn: Option<NvFrameMapCpuFn>,
    /// Optional CPU plane unmapping callback paired with `map_cpu_fn`.
    #[nativeview_abi(offset64 = 128)]
    pub unmap_cpu_fn: Option<NvFrameUnmapCpuFn>,
    /// Reserved pointer slot for future ABI expansion (`null`).
    #[nativeview_abi(offset64 = 136)]
    pub _reserved_ptr: *mut c_void,
}

const PTR_SIZE: usize = size_of::<*mut c_void>();
/// Exact byte size of [`NvVideoFrame`] on the current target (`144` on 64-bit, `120` on 32-bit).
pub const NV_VIDEO_FRAME_SIZE: usize = 96 + 6 * PTR_SIZE;

/// Ingress validation failure for [`NvVideoFrame`] / `ExternalFrameLease`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExternalFrameError {
    /// `version` did not match [`NV_VIDEO_FRAME_VERSION`].
    UnsupportedVersion(u8),
    /// Frame `width` or `height` was zero or caused stride arithmetic overflow.
    InvalidDimensions,
    /// `plane_count` did not match the declared `pixel_format`.
    InvalidPlaneCount(u8),
    /// Unrecognized [`FramePixelFormat`] discriminant.
    InvalidPixelFormat(u8),
    /// Unrecognized [`FrameColorSpace`] discriminant.
    InvalidColorSpace(u8),
    /// Unrecognized [`FrameTransfer`] discriminant.
    InvalidTransfer(u8),
    /// Unrecognized [`FrameColorRange`] discriminant.
    InvalidColorRange(u8),
    /// Unrecognized [`FrameBackingKind`] discriminant.
    InvalidBackingKind(u8),
    /// `rotation_deg` was not one of `0`, `90`, `180`, `270`.
    InvalidRotation(u16),
    /// A plane's `stride_bytes` was smaller than the minimum row width.
    InvalidStride {
        /// Zero-based plane index that failed validation.
        plane: u8,
        /// Supplied row stride in bytes.
        stride: u32,
    },
    /// Only one of `retain_fn` / `release_fn` was provided instead of both.
    AsymmetricLeaseCallbacks,
    /// Lease creation required both `retain_fn` and `release_fn`, but neither was supplied.
    MissingLeaseCallbacks,
    /// [`NV_FRAME_FLAG_CPU_MAPPABLE`] was set without a `map_cpu_fn` callback.
    MissingCpuMapCallback,
    /// Backing CPU buffer was smaller than required by plane geometry.
    BufferTooSmall {
        /// Minimum required byte length.
        expected: usize,
        /// Actual provided byte length.
        actual: usize,
    },
}

impl fmt::Display for ExternalFrameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for ExternalFrameError {}

impl NvVideoFrame {
    /// Validates every structural invariant at ingress so hot reads stay branch-minimal.
    pub fn validate(&self) -> Result<(), ExternalFrameError> {
        if self.version != NV_VIDEO_FRAME_VERSION {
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
        if self.plane_count != fmt.plane_count() {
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

    /// Decodes [`Self::pixel_format`] into a typed [`FramePixelFormat`].
    #[inline]
    pub fn pixel_format_enum(&self) -> Option<FramePixelFormat> {
        FramePixelFormat::try_from_u8(self.pixel_format)
    }

    /// Decodes [`Self::backing_kind`] into a typed [`FrameBackingKind`].
    #[inline]
    pub fn backing_kind_enum(&self) -> Option<FrameBackingKind> {
        FrameBackingKind::try_from_u8(self.backing_kind)
    }

    /// Decodes [`Self::color_space`] into a typed [`FrameColorSpace`].
    #[inline]
    pub fn color_space_enum(&self) -> Option<FrameColorSpace> {
        FrameColorSpace::try_from_u8(self.color_space)
    }

    /// Decodes [`Self::color_range`] into a typed [`FrameColorRange`].
    #[inline]
    pub fn color_range_enum(&self) -> Option<FrameColorRange> {
        FrameColorRange::try_from_u8(self.color_range)
    }

    /// Decodes [`Self::transfer`] into a typed [`FrameTransfer`].
    #[inline]
    pub fn transfer_enum(&self) -> Option<FrameTransfer> {
        FrameTransfer::try_from_u8(self.transfer)
    }

    /// Returns `true` when [`NV_FRAME_FLAG_MIRRORED`] is set.
    #[inline]
    pub const fn is_mirrored(&self) -> bool {
        (self.flags & NV_FRAME_FLAG_MIRRORED) != 0
    }

    /// Returns `true` when [`NV_FRAME_FLAG_GPU_BACKED`] is set.
    #[inline]
    pub const fn is_gpu_backed(&self) -> bool {
        (self.flags & NV_FRAME_FLAG_GPU_BACKED) != 0
    }

    /// Returns `true` when [`NV_FRAME_FLAG_CPU_MAPPABLE`] is set.
    #[inline]
    pub const fn is_cpu_mappable(&self) -> bool {
        (self.flags & NV_FRAME_FLAG_CPU_MAPPABLE) != 0
    }
}
