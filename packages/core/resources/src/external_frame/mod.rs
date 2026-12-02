//! Capability-agnostic zero-copy external frame ABI (`NveVideoFrame`, re-exported from
//! `nve_abi::external_frame`), RAII [`ExternalFrameLease`], non-blocking
//! [`FrameBackpressureGate`], and atomic-fast-path [`LatestFrameSlot`].
//!
//! Designed to cross Rust / C / C++ / Objective-C / JNI / WASM boundaries with zero heap
//! allocations on clone, drop, publish, take, peek, and CPU plane mapping.

mod lease;
mod source;
mod sync;

pub use lease::{CpuFrameDesc, CpuPlanesGuard, ExternalFrameLease};
pub use nve_abi::external_frame::{
    ExternalFrameError, ExternalTextureId, FrameBackingKind, FrameColorRange, FrameColorSpace,
    FramePixelFormat, FrameTransfer, NveFrameMapCpuFn, NveFramePlane, NveFrameReleaseFn,
    NveFrameRetainFn, NveFrameUnmapCpuFn, NveMappedPlane, NveVideoFrame,
    NVE_FRAME_FLAG_CPU_MAPPABLE, NVE_FRAME_FLAG_GPU_BACKED, NVE_FRAME_FLAG_MIRRORED,
    NVE_VIDEO_FRAME_MAX_PLANES, NVE_VIDEO_FRAME_SIZE, NVE_VIDEO_FRAME_VERSION,
};
pub use source::{
    ExternalFrameHub, ExternalFrameRegistry, ExternalFrameSource, ExternalSourceHandle,
};
pub use sync::{
    FrameBackpressureGate, FramePermit, FrameWakeFn, LatestFrameSlot, OwnedFramePermit,
    DEFAULT_MAX_IN_FLIGHT_FRAMES, MAX_IN_FLIGHT_FRAMES,
};

/// Capability-neutral alias for [`NveVideoFrame`] used by backend rendering seams.
pub type ExternalFrame = NveVideoFrame;
