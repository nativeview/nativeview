//! Shared live video frame hub ([`VideoFrameHub`]) consumed by Skia, TUI, and custom renderer
//! leaf adapters.

use std::sync::{Arc, OnceLock};

use nativeview_resources::external_frame::{
    tagged_session_texture_id, ExternalFrameHub, ExternalFrameLease, ExternalFrameSource,
    ExternalTextureId, FrameWakeFn, LatestFrameSlot, TaggedSessionFrameHub,
};

/// High-bit namespace tag isolating video session [`ExternalTextureId`]s from other capabilities.
pub const VIDEO_TEXTURE_ID_TAG: u64 = 0x5649_4400_0000_0000;

/// Maps a video `session_id` to its namespaced [`ExternalTextureId`] (`0` → `NONE`).
#[must_use]
#[inline]
pub const fn video_session_texture_id(session_id: u32) -> ExternalTextureId {
    tagged_session_texture_id(VIDEO_TEXTURE_ID_TAG, session_id)
}

/// Shared live video frame and playback-state hub wrapping [`TaggedSessionFrameHub`] and
/// implementing [`ExternalFrameSource`].
#[derive(Debug, Default)]
pub struct VideoFrameHub {
    hub: TaggedSessionFrameHub<VIDEO_TEXTURE_ID_TAG>,
}

impl VideoFrameHub {
    /// Returns the process-wide shared [`VideoFrameHub`].
    #[must_use]
    pub fn shared() -> Arc<Self> {
        static SHARED: OnceLock<Arc<VideoFrameHub>> = OnceLock::new();
        Arc::clone(SHARED.get_or_init(|| Arc::new(Self::new())))
    }

    /// Creates an empty [`VideoFrameHub`].
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a [`VideoFrameHub`] wired to `waker` so incoming frames or playback transitions wake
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

    /// Replaces or clears the wake callback invoked when new frames arrive or playback starts.
    pub fn bind_waker(&self, waker: Option<FrameWakeFn>) {
        self.hub.bind_waker(waker);
    }

    /// Monotonic epoch bumped whenever active playing session membership changes.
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

    /// Acquires the latest buffered video frame lease for `session_id`, if any.
    #[must_use]
    pub fn acquire_session(&self, session_id: u32) -> Option<ExternalFrameLease> {
        self.hub.acquire_session(session_id)
    }

    /// Marks `session_id` as actively playing (`true`) or paused/idle (`false`).
    pub fn set_playing(&self, session_id: u32, playing: bool) {
        self.hub.set_active(session_id, playing);
    }

    /// Returns `true` when `session_id` is currently marked as actively playing.
    #[must_use]
    pub fn is_playing(&self, session_id: u32) -> bool {
        self.hub.is_active(session_id)
    }

    /// Removes `session_id`'s buffered frame slot and clears its active playback mark.
    pub fn remove_session(&self, session_id: u32) -> bool {
        self.hub.remove_session(session_id)
    }

    /// Clears all buffered video frames and playback state.
    pub fn clear(&self) {
        self.hub.clear();
    }
}

impl ExternalFrameSource for VideoFrameHub {
    #[inline]
    fn acquire_latest(&self, id: ExternalTextureId) -> Option<ExternalFrameLease> {
        self.hub.acquire_latest(id)
    }
}
