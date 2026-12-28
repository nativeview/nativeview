//! Lifetime-safe zero-copy frame types re-exported from `nativeview-resources::external_frame` plus the
//! in-process [`CameraFrameProcessor`] callback trait.

pub use nativeview_resources::external_frame::{
    CpuFrameDesc, CpuPlanesGuard, ExternalFrameError, ExternalFrameLease, ExternalTextureId,
    FrameBackingKind, FrameBackpressureGate, FrameColorRange, FrameColorSpace, FramePermit,
    FramePixelFormat, FrameSourceId, FrameTransfer, FrameWakeFn, LatestFrameSlot, NvFrameMapCpuFn, NvFramePlane,
    NvFrameReleaseFn, NvFrameRetainFn, NvFrameUnmapCpuFn, NvMappedPlane, NvVideoFrame,
    OwnedFramePermit, DEFAULT_MAX_IN_FLIGHT_FRAMES, MAX_IN_FLIGHT_FRAMES,
    NV_FRAME_FLAG_CPU_MAPPABLE, NV_FRAME_FLAG_GPU_BACKED, NV_FRAME_FLAG_MIRRORED,
    NV_VIDEO_FRAME_MAX_PLANES, NV_VIDEO_FRAME_SIZE, NV_VIDEO_FRAME_VERSION,
};

/// Domain alias for a lifetime-managed zero-copy camera frame lease.
pub type FrameLease = ExternalFrameLease;

/// Zero-copy in-process frame processor callback receiving a lifetime-pinned [`FrameLease`]
/// reference directly, without copying the pixels or converting them to another format.
///
/// Any closure `Fn(&FrameLease) + Send + Sync` implements this trait.
pub trait CameraFrameProcessor: Send + Sync {
    /// Called once for each camera frame. `frame` is only valid during the call, so copy out
    /// anything you need to keep.
    fn on_frame(&self, frame: &FrameLease);
}

impl<F: Fn(&FrameLease) + Send + Sync> CameraFrameProcessor for F {
    #[inline]
    fn on_frame(&self, frame: &FrameLease) {
        self(frame);
    }
}
