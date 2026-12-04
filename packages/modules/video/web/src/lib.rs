//! Browser `wasm32` Direct-FFI video playback backend ([`WebVideo`]) & zero-reload SSR/DOM
//! presentation adapter ([`VideoWebSystem`]) for `nativeview-video` (`0x001C`, `nv.video_player`).

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

pub mod shared;
pub mod system;
#[cfg(target_arch = "wasm32")]
mod wasm;
#[cfg(target_arch = "wasm32")]
pub(crate) use wasm as wasm_impl;

use std::sync::Arc;

use nativeview_abi::{NvDirectEventSink, NvModStatus, SurfaceToken};
use nativeview_video::{
    validate_playback_rate, validate_volume, VideoBackend, VideoCapabilities,
    VideoPlaybackSnapshot, VideoPlaybackState, VideoPlayerConfig,
};

use shared::matches_surface;
pub use shared::{
    compute_hydration_src_action, HydrationSrcAction, WebVideoSessionState, WebVideoShared,
};
pub use system::VideoWebSystem;

/// Browser `HTMLVideoElement` Direct-FFI video backend (`Send + Sync`, zero `unsafe impl`).
///
/// Shares a per-surface [`WebVideoShared`] registry with [`VideoWebSystem`] created via
/// [`WebVideo::table_system`], enforcing strict multi-surface isolation
/// (`[INV:web-multi-surface-isolation]`).
pub struct WebVideo {
    shared: Arc<WebVideoShared>,
}

impl Default for WebVideo {
    fn default() -> Self {
        Self::new()
    }
}

impl WebVideo {
    #[must_use]
    pub fn new() -> Self {
        Self {
            shared: Arc::new(WebVideoShared::new()),
        }
    }

    #[must_use]
    pub fn headless() -> Self {
        Self::new()
    }

    #[must_use]
    #[inline]
    pub fn shared(&self) -> &Arc<WebVideoShared> {
        &self.shared
    }

    /// Creates a [`VideoWebSystem`] sharing this surface's session registry.
    #[must_use]
    pub fn table_system(&self) -> VideoWebSystem {
        VideoWebSystem::new(Arc::clone(&self.shared))
    }

    /// Binds or clears the Direct-FFI push-event sink (`ready`, `state_changed`, `progress`,
    /// `ended`, `error`).
    pub fn set_event_sink(&self, sink: Option<NvDirectEventSink>) {
        self.shared.set_event_sink(sink);
    }

    /// Closes every active video session owned by `surface`.
    pub fn close_sessions_for_surface(&self, surface: SurfaceToken) -> usize {
        let ids = self.shared.session_ids_for_surface(surface);
        let count = ids.len();
        for sid in ids {
            let _ = VideoBackend::close_session(self, surface, sid);
        }
        count
    }

    /// Closes every active video session owned by this backend.
    pub fn close_all_sessions(&self) {
        for sid in self.shared.all_session_ids() {
            let _ = VideoBackend::close_session(self, SurfaceToken::NULL, sid);
        }
        #[cfg(target_arch = "wasm32")]
        wasm_impl::close_all_dom(self.shared.instance_id());
    }
}

impl Drop for WebVideo {
    fn drop(&mut self) {
        self.shared.set_event_sink(None);
        self.close_all_sessions();
    }
}

impl VideoBackend for WebVideo {
    #[inline]
    fn capabilities(&self, _surface: SurfaceToken) -> Result<VideoCapabilities, NvModStatus> {
        Ok(self.shared.capabilities())
    }

    fn create_session(
        &self,
        surface: SurfaceToken,
        config: VideoPlayerConfig,
    ) -> Result<u32, NvModStatus> {
        self.shared.create_session(surface, config)
    }

    fn close_session(&self, surface: SurfaceToken, session_id: u32) -> Result<(), NvModStatus> {
        let _ = self.shared.close_session(surface, session_id)?;
        #[cfg(target_arch = "wasm32")]
        wasm_impl::close_session_dom(self.shared.instance_id(), session_id);
        Ok(())
    }

    fn set_source(
        &self,
        surface: SurfaceToken,
        session_id: u32,
        uri: &str,
    ) -> Result<(), NvModStatus> {
        let (valid, autoplay) = self.shared.set_source(surface, session_id, uri)?;
        #[cfg(target_arch = "wasm32")]
        wasm_impl::set_source_sync(
            self.shared.instance_id(),
            session_id,
            &valid,
            autoplay,
            &self.shared,
        );
        #[cfg(not(target_arch = "wasm32"))]
        let _ = (valid, autoplay);
        Ok(())
    }

    fn play(&self, surface: SurfaceToken, session_id: u32) -> Result<(), NvModStatus> {
        self.shared
            .mark_state_for_surface(surface, session_id, VideoPlaybackState::Playing)?;
        // MUST run synchronously inside the Direct-FFI call so browser transient user activation
        // is preserved when `play()` is invoked from a click/key handler.
        #[cfg(target_arch = "wasm32")]
        wasm_impl::play_sync(self.shared.instance_id(), session_id, &self.shared);
        Ok(())
    }

    fn pause(&self, surface: SurfaceToken, session_id: u32) -> Result<(), NvModStatus> {
        if !self.shared.has_authorized_session(surface, session_id) {
            return Err(NvModStatus::NotFound);
        }
        #[cfg(target_arch = "wasm32")]
        if let Some(pos_ms) = wasm_impl::pause_sync(self.shared.instance_id(), session_id)
            && let Some(s) = self
                .shared
                .sessions
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .get_mut(&session_id)
            && matches_surface(s.owner_surface, surface)
        {
            s.snapshot.position_ms = pos_ms;
        }
        self.shared
            .mark_state_for_surface(surface, session_id, VideoPlaybackState::Paused)
    }

    fn seek_ms(
        &self,
        surface: SurfaceToken,
        session_id: u32,
        position_ms: u64,
    ) -> Result<(), NvModStatus> {
        let clamped = {
            let mut guard = self
                .shared
                .sessions
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let Some(s) = guard.get_mut(&session_id) else {
                return Err(NvModStatus::NotFound);
            };
            if !matches_surface(s.owner_surface, surface) {
                return Err(NvModStatus::NotFound);
            }
            let clamped = if s.snapshot.duration_ms > 0 {
                position_ms.min(s.snapshot.duration_ms)
            } else {
                position_ms
            };
            s.snapshot.position_ms = clamped;
            clamped
        };
        #[cfg(target_arch = "wasm32")]
        wasm_impl::seek_sync(self.shared.instance_id(), session_id, clamped);
        #[cfg(not(target_arch = "wasm32"))]
        let _ = clamped;
        Ok(())
    }

    fn set_volume(
        &self,
        surface: SurfaceToken,
        session_id: u32,
        volume: f32,
    ) -> Result<(), NvModStatus> {
        let v = {
            let mut guard = self
                .shared
                .sessions
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let Some(s) = guard.get_mut(&session_id) else {
                return Err(NvModStatus::NotFound);
            };
            if !matches_surface(s.owner_surface, surface) {
                return Err(NvModStatus::NotFound);
            }
            let v = validate_volume(volume)?;
            s.snapshot.volume = v;
            v
        };
        #[cfg(target_arch = "wasm32")]
        wasm_impl::set_volume_sync(self.shared.instance_id(), session_id, v);
        #[cfg(not(target_arch = "wasm32"))]
        let _ = v;
        Ok(())
    }

    fn set_muted(
        &self,
        surface: SurfaceToken,
        session_id: u32,
        muted: bool,
    ) -> Result<(), NvModStatus> {
        {
            let mut guard = self
                .shared
                .sessions
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let Some(s) = guard.get_mut(&session_id) else {
                return Err(NvModStatus::NotFound);
            };
            if !matches_surface(s.owner_surface, surface) {
                return Err(NvModStatus::NotFound);
            }
            s.snapshot.muted = muted;
        }
        #[cfg(target_arch = "wasm32")]
        wasm_impl::set_muted_sync(self.shared.instance_id(), session_id, muted);
        Ok(())
    }

    fn set_looping(
        &self,
        surface: SurfaceToken,
        session_id: u32,
        looping: bool,
    ) -> Result<(), NvModStatus> {
        {
            let mut guard = self
                .shared
                .sessions
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let Some(s) = guard.get_mut(&session_id) else {
                return Err(NvModStatus::NotFound);
            };
            if !matches_surface(s.owner_surface, surface) {
                return Err(NvModStatus::NotFound);
            }
            s.snapshot.looping = looping;
        }
        #[cfg(target_arch = "wasm32")]
        wasm_impl::set_looping_sync(self.shared.instance_id(), session_id, looping);
        Ok(())
    }

    fn set_playback_rate(
        &self,
        surface: SurfaceToken,
        session_id: u32,
        rate: f32,
    ) -> Result<(), NvModStatus> {
        let r = {
            let mut guard = self
                .shared
                .sessions
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let Some(s) = guard.get_mut(&session_id) else {
                return Err(NvModStatus::NotFound);
            };
            if !matches_surface(s.owner_surface, surface) {
                return Err(NvModStatus::NotFound);
            }
            let r = validate_playback_rate(rate)?;
            s.snapshot.playback_rate = r;
            r
        };
        #[cfg(target_arch = "wasm32")]
        wasm_impl::set_playback_rate_sync(self.shared.instance_id(), session_id, r);
        #[cfg(not(target_arch = "wasm32"))]
        let _ = r;
        Ok(())
    }

    fn set_allow_background_audio(
        &self,
        surface: SurfaceToken,
        session_id: u32,
        allow: bool,
    ) -> Result<(), NvModStatus> {
        let mut guard = self
            .shared
            .sessions
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let Some(s) = guard.get_mut(&session_id) else {
            return Err(NvModStatus::NotFound);
        };
        if !matches_surface(s.owner_surface, surface) {
            return Err(NvModStatus::NotFound);
        }
        s.snapshot.allow_background_audio = allow;
        Ok(())
    }

    fn set_progress_interval_ms(
        &self,
        surface: SurfaceToken,
        session_id: u32,
        interval_ms: u32,
    ) -> Result<(), NvModStatus> {
        {
            let mut guard = self
                .shared
                .sessions
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let Some(s) = guard.get_mut(&session_id) else {
                return Err(NvModStatus::NotFound);
            };
            if !matches_surface(s.owner_surface, surface) {
                return Err(NvModStatus::NotFound);
            }
            s.progress_interval_ms = interval_ms;
        }
        #[cfg(target_arch = "wasm32")]
        wasm_impl::sync_progress_listener(
            self.shared.instance_id(),
            session_id,
            interval_ms,
            &self.shared,
        );
        Ok(())
    }

    fn playback_state(
        &self,
        surface: SurfaceToken,
        session_id: u32,
    ) -> Result<VideoPlaybackSnapshot, NvModStatus> {
        if !self.shared.has_authorized_session(surface, session_id) {
            return Err(NvModStatus::NotFound);
        }
        #[cfg(target_arch = "wasm32")]
        let live = wasm_impl::read_live_metrics(self.shared.instance_id(), session_id);
        let mut guard = self
            .shared
            .sessions
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let Some(s) = guard.get_mut(&session_id) else {
            return Err(NvModStatus::NotFound);
        };
        if !matches_surface(s.owner_surface, surface) {
            return Err(NvModStatus::NotFound);
        }
        #[cfg(target_arch = "wasm32")]
        if let Some((pos, dur, buf, w, h)) = live {
            s.snapshot.position_ms = pos;
            s.snapshot.duration_ms = dur;
            s.snapshot.buffered_ms = buf;
            s.snapshot.video_width = w;
            s.snapshot.video_height = h;
        }
        Ok(s.snapshot)
    }

    fn on_surface_teardown(&self, surface: SurfaceToken) {
        let _ = self.close_sessions_for_surface(surface);
    }
}

#[cfg(test)]
mod tests;
