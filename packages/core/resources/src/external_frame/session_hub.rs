//! Reusable namespaced session frame and active-state hub ([`TaggedSessionFrameHub`]) shared by
//! live media capabilities (camera, video, screen streams) over [`ExternalFrameHub`].

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, RwLock};

use super::{
    ExternalFrameHub, ExternalFrameLease, ExternalFrameSource, ExternalTextureId, FrameWakeFn,
    LatestFrameSlot,
};

/// Maps a capability `tag` and `session_id` to a namespaced [`ExternalTextureId`] (`0` → `NONE`).
#[must_use]
#[inline]
pub const fn tagged_session_texture_id(tag: u64, session_id: u32) -> ExternalTextureId {
    if session_id == 0 {
        ExternalTextureId::NONE
    } else {
        ExternalTextureId::new(tag | (session_id as u64))
    }
}

/// Namespaced session frame and active-session state hub over [`ExternalFrameHub`].
///
/// Tracks buffered per-session [`LatestFrameSlot`] leases together with an active-session set
/// (e.g. actively streaming camera sessions or playing video sessions) and a monotonic
/// [`Self::state_epoch`] bumped on membership changes. `Vec::clear()` preserves allocation
/// capacity across repeated [`Self::clear`] calls.
#[derive(Debug, Default)]
pub struct TaggedSessionFrameHub<const TAG: u64> {
    inner: ExternalFrameHub,
    active_sessions: RwLock<Vec<u32>>,
    state_epoch: AtomicU64,
}

impl<const TAG: u64> TaggedSessionFrameHub<TAG> {
    /// Maps `session_id` to its `TAG`-namespaced [`ExternalTextureId`] (`0` → `NONE`).
    #[must_use]
    #[inline]
    pub const fn session_texture_id(session_id: u32) -> ExternalTextureId {
        tagged_session_texture_id(TAG, session_id)
    }

    /// Creates an empty [`TaggedSessionFrameHub`].
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a [`TaggedSessionFrameHub`] wired to `waker` so new frames or active-state
    /// transitions wake the host event loop.
    #[must_use]
    pub fn with_waker(waker: FrameWakeFn) -> Self {
        Self {
            inner: ExternalFrameHub::with_waker(waker),
            active_sessions: RwLock::new(Vec::new()),
            state_epoch: AtomicU64::new(0),
        }
    }

    /// Returns the underlying [`ExternalFrameHub`].
    #[must_use]
    #[inline]
    pub fn inner(&self) -> &ExternalFrameHub {
        &self.inner
    }

    /// Replaces or clears the wake callback invoked when new frames arrive or a session activates.
    pub fn bind_waker(&self, waker: Option<FrameWakeFn>) {
        self.inner.bind_waker(waker);
    }

    /// Monotonic epoch bumped whenever active session membership changes.
    #[must_use]
    #[inline]
    pub fn state_epoch(&self) -> u64 {
        self.state_epoch.load(Ordering::Acquire)
    }

    /// Returns or creates the [`LatestFrameSlot`] for `session_id` (`None` when `session_id == 0`).
    #[must_use]
    pub fn session_slot(&self, session_id: u32) -> Option<Arc<LatestFrameSlot>> {
        self.inner
            .get_or_create_slot(Self::session_texture_id(session_id))
    }

    /// Publishes `lease` for `session_id` (zero heap allocations on a warm session).
    pub fn publish_session(&self, session_id: u32, lease: ExternalFrameLease) -> bool {
        self.inner
            .publish(Self::session_texture_id(session_id), lease)
    }

    /// Publishes `lease` directly by [`ExternalTextureId`].
    pub fn publish(&self, id: ExternalTextureId, lease: ExternalFrameLease) -> bool {
        self.inner.publish(id, lease)
    }

    /// Acquires the latest buffered frame lease for `session_id`, if any.
    #[must_use]
    pub fn acquire_session(&self, session_id: u32) -> Option<ExternalFrameLease> {
        self.inner
            .acquire_latest(Self::session_texture_id(session_id))
    }

    /// Marks `session_id` as active (`true`) or inactive (`false`), bumping [`Self::state_epoch`]
    /// on membership changes and waking the host strictly outside the lock when activated.
    pub fn set_active(&self, session_id: u32, active: bool) {
        if session_id == 0 {
            return;
        }
        let changed = {
            let mut list = self
                .active_sessions
                .write()
                .unwrap_or_else(|e| e.into_inner());
            let pos = list.iter().position(|&id| id == session_id);
            match (active, pos) {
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
            if active {
                self.inner.wake();
            }
        }
    }

    /// Returns `true` when `session_id` is currently marked active.
    #[must_use]
    pub fn is_active(&self, session_id: u32) -> bool {
        if session_id == 0 {
            return false;
        }
        self.active_sessions
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .contains(&session_id)
    }

    /// Removes `session_id`'s buffered frame slot and clears its active mark.
    pub fn remove_session(&self, session_id: u32) -> bool {
        self.set_active(session_id, false);
        self.inner.remove(Self::session_texture_id(session_id))
    }

    /// Clears all buffered frames and active session marks while preserving internal `Vec`
    /// capacity for reuse.
    pub fn clear(&self) {
        self.inner.clear();
        let mut list = self
            .active_sessions
            .write()
            .unwrap_or_else(|e| e.into_inner());
        if !list.is_empty() {
            list.clear();
            self.state_epoch.fetch_add(1, Ordering::Release);
        }
    }
}

impl<const TAG: u64> ExternalFrameSource for TaggedSessionFrameHub<TAG> {
    #[inline]
    fn acquire_latest(&self, id: ExternalTextureId) -> Option<ExternalFrameLease> {
        self.inner.acquire_latest(id)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicUsize;

    use super::*;

    #[test]
    fn tagged_session_hub_tracks_epochs_wakes_and_preserves_capacity_on_clear() {
        const TEST_TAG: u64 = 0x5453_5400_0000_0000;
        let wakes = Arc::new(AtomicUsize::new(0));
        let w = Arc::clone(&wakes);
        let hub = TaggedSessionFrameHub::<TEST_TAG>::with_waker(Arc::new(move || {
            w.fetch_add(1, Ordering::Relaxed);
        }));

        assert_eq!(TaggedSessionFrameHub::<TEST_TAG>::session_texture_id(0), ExternalTextureId::NONE);
        assert_eq!(
            TaggedSessionFrameHub::<TEST_TAG>::session_texture_id(7),
            ExternalTextureId::new(TEST_TAG | 7)
        );
        assert_eq!(hub.state_epoch(), 0);
        hub.set_active(0, true);
        assert_eq!(hub.state_epoch(), 0);

        hub.set_active(1, true);
        hub.set_active(1, true); // idempotent
        assert!(hub.is_active(1));
        assert_eq!(hub.state_epoch(), 1);
        assert_eq!(wakes.load(Ordering::Relaxed), 1);

        hub.set_active(2, true);
        assert_eq!(hub.state_epoch(), 2);
        let cap_before = hub.active_sessions.read().expect("read").capacity();
        assert!(cap_before >= 2);

        hub.clear();
        assert!(!hub.is_active(1));
        assert!(!hub.is_active(2));
        assert_eq!(hub.state_epoch(), 3);
        let cap_after = hub.active_sessions.read().expect("read").capacity();
        assert!(cap_after >= cap_before, "clear must preserve Vec capacity for reuse");

        hub.clear(); // idempotent when already empty
        assert_eq!(hub.state_epoch(), 3);
    }
}
