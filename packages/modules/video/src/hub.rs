//! Shared live video frame hub ([`VideoFrameHub`]) consumed by Skia, TUI, and custom renderer
//! leaf adapters.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock, RwLock};

use nativeview_resources::external_frame::{
    ExternalFrameHub, ExternalFrameLease, ExternalFrameSource, ExternalTextureId, FrameWakeFn,
    LatestFrameSlot,
};

/// High-bit namespace tag isolating video session [`ExternalTextureId`]s from other capabilities.
pub const VIDEO_TEXTURE_ID_TAG: u64 = 0x5649_4400_0000_0000;

/// Maps a video `session_id` to its namespaced [`ExternalTextureId`] (`0` → `NONE`).
#[must_use]
#[inline]
pub const fn video_session_texture_id(session_id: u32) -> ExternalTextureId {
    if session_id == 0 {
        ExternalTextureId::NONE
    } else {
        ExternalTextureId::new(VIDEO_TEXTURE_ID_TAG | (session_id as u64))
    }
}

/// Shared live video frame and playback-state hub wrapping [`ExternalFrameHub`] and implementing
/// [`ExternalFrameSource`].
#[derive(Debug, Default)]
pub struct VideoFrameHub {
    inner: ExternalFrameHub,
    playing_sessions: RwLock<Vec<u32>>,
    state_epoch: AtomicU64,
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
            inner: ExternalFrameHub::with_waker(waker),
            playing_sessions: RwLock::new(Vec::new()),
            state_epoch: AtomicU64::new(0),
        }
    }

    /// Returns the underlying [`ExternalFrameHub`].
    #[inline]
    pub fn inner(&self) -> &ExternalFrameHub {
        &self.inner
    }

    /// Replaces or clears the wake callback invoked when new frames arrive or playback starts.
    pub fn bind_waker(&self, waker: Option<FrameWakeFn>) {
        self.inner.bind_waker(waker);
    }

    /// Monotonic epoch bumped whenever active playing session membership changes.
    #[inline]
    #[must_use]
    pub fn state_epoch(&self) -> u64 {
        self.state_epoch.load(Ordering::Acquire)
    }

    /// Returns or creates the [`LatestFrameSlot`] for `session_id` (`None` when `session_id == 0`).
    #[must_use]
    pub fn session_slot(&self, session_id: u32) -> Option<Arc<LatestFrameSlot>> {
        self.inner
            .get_or_create_slot(video_session_texture_id(session_id))
    }

    /// Publishes `lease` for `session_id` (zero heap allocations on a warm session).
    pub fn publish_session(&self, session_id: u32, lease: ExternalFrameLease) -> bool {
        self.inner
            .publish(video_session_texture_id(session_id), lease)
    }

    /// Publishes `lease` directly by [`ExternalTextureId`].
    pub fn publish(&self, id: ExternalTextureId, lease: ExternalFrameLease) -> bool {
        self.inner.publish(id, lease)
    }

    /// Acquires the latest buffered video frame lease for `session_id`, if any.
    #[must_use]
    pub fn acquire_session(&self, session_id: u32) -> Option<ExternalFrameLease> {
        self.inner
            .acquire_latest(video_session_texture_id(session_id))
    }

    /// Marks `session_id` as actively playing (`true`) or paused/idle (`false`).
    pub fn set_playing(&self, session_id: u32, playing: bool) {
        if session_id == 0 {
            return;
        }
        let changed = {
            let mut list = self
                .playing_sessions
                .write()
                .unwrap_or_else(|e| e.into_inner());
            let pos = list.iter().position(|&id| id == session_id);
            match (playing, pos) {
                (true, None) => {
                    list.push(session_id);
                    true
                }
                (false, Some(idx)) => {
                    list.swap_remove(idx);
                    true
                }
                _ => false,
            }
        };
        if changed {
            self.state_epoch.fetch_add(1, Ordering::Release);
            if playing {
                self.inner.wake();
            }
        }
    }

    /// Returns `true` when `session_id` is currently marked as actively playing.
    #[must_use]
    pub fn is_playing(&self, session_id: u32) -> bool {
        if session_id == 0 {
            return false;
        }
        let list = self
            .playing_sessions
            .read()
            .unwrap_or_else(|e| e.into_inner());
        list.contains(&session_id)
    }

    /// Removes `session_id`'s buffered frame slot and clears its active playback mark.
    pub fn remove_session(&self, session_id: u32) -> bool {
        self.set_playing(session_id, false);
        self.inner.remove(video_session_texture_id(session_id))
    }

    /// Clears all buffered video frames and playback state.
    pub fn clear(&self) {
        self.inner.clear();
        let mut list = self
            .playing_sessions
            .write()
            .unwrap_or_else(|e| e.into_inner());
        if !list.is_empty() {
            list.clear();
            self.state_epoch.fetch_add(1, Ordering::Release);
        }
    }
}

impl ExternalFrameSource for VideoFrameHub {
    #[inline]
    fn acquire_latest(&self, id: ExternalTextureId) -> Option<ExternalFrameLease> {
        self.inner.acquire_latest(id)
    }
}
