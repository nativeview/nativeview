//! Capability-agnostic zero-copy external frame ABI (`NvVideoFrame`, re-exported from
//! `nativeview_abi::external_frame`), RAII [`ExternalFrameLease`], non-blocking
//! [`FrameBackpressureGate`], and atomic-fast-path [`LatestFrameSlot`].
//!
//! Designed to cross Rust / C / C++ / Objective-C / JNI / WASM boundaries with zero heap
//! allocations on clone, drop, publish, take, peek, and CPU plane mapping.

mod cpu_decode;
mod lease;
mod session_hub;
mod source;
mod sync;

pub use cpu_decode::{
    extract_transformed_rgba8, with_decoded_cpu_frame, CpuPixelLayout, DecodedCpuFrame,
};
pub use lease::{CpuFrameDesc, CpuPlanesGuard, ExternalFrameLease, FrameSourceId};
pub use nativeview_abi::external_frame::{
    ExternalFrameError, ExternalTextureId, FrameBackingKind, FrameColorRange, FrameColorSpace,
    FramePixelFormat, FrameTransfer, NvFrameMapCpuFn, NvFramePlane, NvFrameReleaseFn,
    NvFrameRetainFn, NvFrameUnmapCpuFn, NvMappedPlane, NvVideoFrame,
    NV_FRAME_FLAG_CPU_MAPPABLE, NV_FRAME_FLAG_GPU_BACKED, NV_FRAME_FLAG_MIRRORED,
    NV_VIDEO_FRAME_MAX_PLANES, NV_VIDEO_FRAME_SIZE, NV_VIDEO_FRAME_VERSION,
};
pub use session_hub::{tagged_session_texture_id, TaggedSessionFrameHub};
pub use source::{
    ExternalFrameHub, ExternalFrameRegistry, ExternalFrameSource, ExternalSourceHandle,
};
pub use sync::{
    FrameBackpressureGate, FramePermit, FrameWakeFn, LatestFrameSlot, OwnedFramePermit,
    DEFAULT_MAX_IN_FLIGHT_FRAMES, MAX_IN_FLIGHT_FRAMES,
};

/// Horizontal mirror policy for external-texture presentation.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, nativeview_abi::ReprEnum)]
pub enum ExternalMirrorMode {
    /// Follow the frame's own `NV_FRAME_FLAG_MIRRORED` flag.
    #[default]
    Auto = 0,
    /// Never mirror horizontally, even when the frame reports `is_mirrored()`.
    Never = 1,
    /// Always mirror horizontally, regardless of the frame's `is_mirrored()` flag.
    Always = 2,
}

impl ExternalMirrorMode {
    /// Resolves effective horizontal mirroring against `frame_mirrored`.
    #[must_use]
    #[inline]
    pub const fn resolve(self, frame_mirrored: bool) -> bool {
        match self {
            Self::Auto => frame_mirrored,
            Self::Never => false,
            Self::Always => true,
        }
    }
}

/// Capability-neutral alias for [`NvVideoFrame`] used by backend rendering seams.
pub type ExternalFrame = NvVideoFrame;
