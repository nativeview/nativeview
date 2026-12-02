//! Lifetime-safe zero-copy frame types re-exported from `nve-resources::external_frame` plus the
//! in-process [`CameraFrameProcessor`] callback trait.

pub use nve_resources::external_frame::{
    CpuFrameDesc, CpuPlanesGuard, ExternalFrameError, ExternalFrameLease, ExternalTextureId,
    FrameBackingKind, FrameBackpressureGate, FrameColorRange, FrameColorSpace, FramePermit,
    FramePixelFormat, FrameTransfer, FrameWakeFn, LatestFrameSlot, NveFrameMapCpuFn, NveFramePlane,
    NveFrameReleaseFn, NveFrameRetainFn, NveFrameUnmapCpuFn, NveMappedPlane, NveVideoFrame,
    OwnedFramePermit, DEFAULT_MAX_IN_FLIGHT_FRAMES, MAX_IN_FLIGHT_FRAMES,
    NVE_FRAME_FLAG_CPU_MAPPABLE, NVE_FRAME_FLAG_GPU_BACKED, NVE_FRAME_FLAG_MIRRORED,
    NVE_VIDEO_FRAME_MAX_PLANES, NVE_VIDEO_FRAME_SIZE, NVE_VIDEO_FRAME_VERSION,
};

/// Domain alias for a lifetime-managed zero-copy camera frame lease.
pub type FrameLease = ExternalFrameLease;

/// Zero-copy in-process frame processor callback receiving a lifetime-pinned [`FrameLease`]
/// reference directly (zero serialization or heap allocation on the camera hot path).
pub trait CameraFrameProcessor: Send + Sync {
    fn on_frame(&self, frame: &FrameLease);
}

impl<F: Fn(&FrameLease) + Send + Sync> CameraFrameProcessor for F {
    #[inline]
    fn on_frame(&self, frame: &FrameLease) {
        self(frame);
    }
}
