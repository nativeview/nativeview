//! Shared live camera preview frame hub ([`CameraFrameHub`]) consumed by Skia, TUI, and custom
//! renderer leaf adapters.

use std::sync::{Arc, OnceLock};

use nativeview_resources::external_frame::{
    tagged_session_texture_id, ExternalFrameHub, ExternalFrameLease, ExternalFrameSource,
    ExternalTextureId, FrameWakeFn, LatestFrameSlot, TaggedSessionFrameHub,
};

/// High-bit namespace tag isolating camera session [`ExternalTextureId`]s from other capabilities.
pub const CAMERA_TEXTURE_ID_TAG: u64 = 0x4341_4D00_0000_0000;

/// Maps a camera `session_id` to its namespaced [`ExternalTextureId`] (`0` → `NONE`).
#[must_use]
#[inline]
pub const fn camera_session_texture_id(session_id: u32) -> ExternalTextureId {
    tagged_session_texture_id(CAMERA_TEXTURE_ID_TAG, session_id)
}

/// Shared live camera preview frame and streaming-state hub wrapping [`TaggedSessionFrameHub`] and
/// implementing [`ExternalFrameSource`].
#[derive(Debug, Default)]
pub struct CameraFrameHub {
    hub: TaggedSessionFrameHub<CAMERA_TEXTURE_ID_TAG>,
}

impl CameraFrameHub {
    /// Returns the process-wide shared [`CameraFrameHub`].
    #[must_use]
    pub fn shared() -> Arc<Self> {
        static SHARED: OnceLock<Arc<CameraFrameHub>> = OnceLock::new();
        Arc::clone(SHARED.get_or_init(|| Arc::new(Self::new())))
    }

    /// Creates an empty [`CameraFrameHub`].
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a [`CameraFrameHub`] bound to `waker` so new frames or streaming transitions wake
    /// the host event loop.
    #[must_use]
    pub fn with_waker(waker: FrameWakeFn) -> Self {
        Self {
            hub: TaggedSessionFrameHub::with_waker(waker),
        }
    }

    /// Returns the underlying [`ExternalFrameHub`].
    #[inline]
    pub fn inner(&self) -> &ExternalFrameHub {
        self.hub.inner()
    }

    /// Replaces or clears the wake callback invoked when new frames arrive or streaming starts.
    pub fn bind_waker(&self, waker: Option<FrameWakeFn>) {
        self.hub.bind_waker(waker);
    }

    /// Monotonic epoch bumped whenever active streaming session membership changes.
    #[inline]
    #[must_use]
    pub fn state_epoch(&self) -> u64 {
        self.hub.state_epoch()
    }

    /// Returns or creates the [`LatestFrameSlot`] for `session_id` (`None` when `session_id == 0`).
    #[must_use]
    pub fn session_slot(&self, session_id: u32) -> Option<Arc<LatestFrameSlot>> {
        self.hub.session_slot(session_id)
    }

    /// Publishes `lease` for `session_id` (zero heap allocations on a warm session).
    pub fn publish_session(&self, session_id: u32, lease: ExternalFrameLease) -> bool {
        self.hub.publish_session(session_id, lease)
    }

    /// Publishes `lease` directly by [`ExternalTextureId`].
    pub fn publish(&self, id: ExternalTextureId, lease: ExternalFrameLease) -> bool {
        self.hub.publish(id, lease)
    }

    /// Acquires the latest buffered camera frame lease for `session_id`, if any.
    #[must_use]
    pub fn acquire_session(&self, session_id: u32) -> Option<ExternalFrameLease> {
        self.hub.acquire_session(session_id)
    }

    /// Marks `session_id` as actively streaming (`true`) or stopped (`false`).
    pub fn set_streaming(&self, session_id: u32, streaming: bool) {
        self.hub.set_active(session_id, streaming);
    }

    /// Returns `true` when `session_id` is currently marked as actively streaming.
    #[must_use]
    pub fn is_streaming(&self, session_id: u32) -> bool {
        self.hub.is_active(session_id)
    }

    /// Removes `session_id`'s buffered frame slot and clears its active streaming mark.
    pub fn remove_session(&self, session_id: u32) -> bool {
        self.hub.remove_session(session_id)
    }

    /// Clears all buffered camera preview frames and active streaming state.
    pub fn clear(&self) {
        self.hub.clear();
    }
}

impl ExternalFrameSource for CameraFrameHub {
    #[inline]
    fn acquire_latest(&self, id: ExternalTextureId) -> Option<ExternalFrameLease> {
        self.hub.acquire_latest(id)
    }
}
