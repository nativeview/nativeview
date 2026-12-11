//! Shared live camera preview frame hub ([`CameraFrameHub`]) consumed by Skia, TUI, and custom
//! renderer leaf adapters.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock, RwLock};

use nativeview_resources::external_frame::{
    ExternalFrameHub, ExternalFrameLease, ExternalFrameSource, ExternalTextureId, FrameWakeFn,
    LatestFrameSlot,
};

/// High-bit namespace tag isolating camera session [`ExternalTextureId`]s from other capabilities.
pub const CAMERA_TEXTURE_ID_TAG: u64 = 0x4341_4D00_0000_0000;

/// Maps a camera `session_id` to its namespaced [`ExternalTextureId`] (`0` → `NONE`).
#[must_use]
#[inline]
pub const fn camera_session_texture_id(session_id: u32) -> ExternalTextureId {
    if session_id == 0 {
        ExternalTextureId::NONE
    } else {
        ExternalTextureId::new(CAMERA_TEXTURE_ID_TAG | (session_id as u64))
    }
}

/// Shared live camera preview frame and streaming-state hub wrapping [`ExternalFrameHub`] and
/// implementing [`ExternalFrameSource`].
#[derive(Debug, Default)]
pub struct CameraFrameHub {
    inner: ExternalFrameHub,
    active_sessions: RwLock<Vec<u32>>,
    state_epoch: AtomicU64,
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
            inner: ExternalFrameHub::with_waker(waker),
            active_sessions: RwLock::new(Vec::new()),
            state_epoch: AtomicU64::new(0),
        }
    }

    /// Returns the underlying [`ExternalFrameHub`].
    #[inline]
    pub fn inner(&self) -> &ExternalFrameHub {
        &self.inner
    }

    /// Replaces or clears the wake callback invoked when new frames arrive or streaming starts.
    pub fn bind_waker(&self, waker: Option<FrameWakeFn>) {
        self.inner.bind_waker(waker);
    }

    /// Monotonic epoch bumped whenever active streaming session membership changes.
    #[inline]
    #[must_use]
    pub fn state_epoch(&self) -> u64 {
        self.state_epoch.load(Ordering::Acquire)
    }

    /// Returns or creates the [`LatestFrameSlot`] for `session_id` (`None` when `session_id == 0`).
    #[must_use]
    pub fn session_slot(&self, session_id: u32) -> Option<Arc<LatestFrameSlot>> {
        self.inner
            .get_or_create_slot(camera_session_texture_id(session_id))
    }

    /// Publishes `lease` for `session_id` (zero heap allocations on a warm session).
    pub fn publish_session(&self, session_id: u32, lease: ExternalFrameLease) -> bool {
        self.inner
            .publish(camera_session_texture_id(session_id), lease)
    }

    /// Publishes `lease` directly by [`ExternalTextureId`].
    pub fn publish(&self, id: ExternalTextureId, lease: ExternalFrameLease) -> bool {
        self.inner.publish(id, lease)
    }

    /// Acquires the latest buffered camera frame lease for `session_id`, if any.
    #[must_use]
    pub fn acquire_session(&self, session_id: u32) -> Option<ExternalFrameLease> {
        self.inner
            .acquire_latest(camera_session_texture_id(session_id))
    }

    /// Marks `session_id` as actively streaming (`true`) or stopped (`false`).
    pub fn set_streaming(&self, session_id: u32, streaming: bool) {
        if session_id == 0 {
            return;
        }
        let changed = {
            let mut sessions = self
                .active_sessions
                .write()
                .unwrap_or_else(|e| e.into_inner());
            let prev_len = sessions.len();
            if streaming {
                if !sessions.contains(&session_id) {
                    sessions.push(session_id);
                }
            } else {
                sessions.retain(|&id| id != session_id);
            }
            sessions.len() != prev_len
        };
        if changed {
            self.state_epoch.fetch_add(1, Ordering::Release);
            if streaming {
                self.inner.wake();
            }
        }
    }

    /// Returns `true` when `session_id` is currently marked as actively streaming.
    #[must_use]
    pub fn is_streaming(&self, session_id: u32) -> bool {
        if session_id == 0 {
            return false;
        }
        self.active_sessions
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .contains(&session_id)
    }

    /// Removes `session_id`'s buffered frame slot and clears its active streaming mark.
    pub fn remove_session(&self, session_id: u32) -> bool {
        self.set_streaming(session_id, false);
        self.inner.remove(camera_session_texture_id(session_id))
    }

    /// Clears all buffered camera preview frames and active streaming state.
    pub fn clear(&self) {
        self.inner.clear();
        let mut sessions = self
            .active_sessions
            .write()
            .unwrap_or_else(|e| e.into_inner());
        if !sessions.is_empty() {
            sessions.clear();
            self.state_epoch.fetch_add(1, Ordering::Release);
        }
    }
}

impl ExternalFrameSource for CameraFrameHub {
    #[inline]
    fn acquire_latest(&self, id: ExternalTextureId) -> Option<ExternalFrameLease> {
        self.inner.acquire_latest(id)
    }
}
