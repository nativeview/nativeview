//! Browser `wasm32` Direct-FFI video playback backend ([`WebVideo`]) & zero-reload SSR/DOM
//! presentation adapter ([`VideoWebSystem`]) for `nve-video` (`0x001C`, `nve.video_player`).

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

pub mod shared;
pub mod system;
#[cfg(target_arch = "wasm32")]
mod wasm;
#[cfg(target_arch = "wasm32")]
pub(crate) use wasm as wasm_impl;

use std::sync::Arc;

use nve_abi::{NveDirectEventSink, NveModStatus, SurfaceToken};
use nve_video::{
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
    pub fn set_event_sink(&self, sink: Option<NveDirectEventSink>) {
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
    fn capabilities(&self, _surface: SurfaceToken) -> Result<VideoCapabilities, NveModStatus> {
        Ok(self.shared.capabilities())
    }

    fn create_session(
        &self,
        surface: SurfaceToken,
        config: VideoPlayerConfig,
    ) -> Result<u32, NveModStatus> {
        self.shared.create_session(surface, config)
    }

    fn close_session(&self, surface: SurfaceToken, session_id: u32) -> Result<(), NveModStatus> {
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
    ) -> Result<(), NveModStatus> {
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

    fn play(&self, surface: SurfaceToken, session_id: u32) -> Result<(), NveModStatus> {
        self.shared
            .mark_state_for_surface(surface, session_id, VideoPlaybackState::Playing)?;
        // MUST run synchronously inside the Direct-FFI call so browser transient user activation
        // is preserved when `play()` is invoked from a click/key handler.
        #[cfg(target_arch = "wasm32")]
        wasm_impl::play_sync(self.shared.instance_id(), session_id, &self.shared);
        Ok(())
    }

    fn pause(&self, surface: SurfaceToken, session_id: u32) -> Result<(), NveModStatus> {
        if !self.shared.has_authorized_session(surface, session_id) {
            return Err(NveModStatus::NotFound);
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
    ) -> Result<(), NveModStatus> {
        let clamped = {
            let mut guard = self
                .shared
                .sessions
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let Some(s) = guard.get_mut(&session_id) else {
                return Err(NveModStatus::NotFound);
            };
            if !matches_surface(s.owner_surface, surface) {
                return Err(NveModStatus::NotFound);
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
    ) -> Result<(), NveModStatus> {
        let v = {
            let mut guard = self
                .shared
                .sessions
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let Some(s) = guard.get_mut(&session_id) else {
                return Err(NveModStatus::NotFound);
            };
            if !matches_surface(s.owner_surface, surface) {
                return Err(NveModStatus::NotFound);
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
    ) -> Result<(), NveModStatus> {
        {
            let mut guard = self
                .shared
                .sessions
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let Some(s) = guard.get_mut(&session_id) else {
                return Err(NveModStatus::NotFound);
            };
            if !matches_surface(s.owner_surface, surface) {
                return Err(NveModStatus::NotFound);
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
    ) -> Result<(), NveModStatus> {
        {
            let mut guard = self
                .shared
                .sessions
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let Some(s) = guard.get_mut(&session_id) else {
                return Err(NveModStatus::NotFound);
            };
            if !matches_surface(s.owner_surface, surface) {
                return Err(NveModStatus::NotFound);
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
    ) -> Result<(), NveModStatus> {
        let r = {
            let mut guard = self
                .shared
                .sessions
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let Some(s) = guard.get_mut(&session_id) else {
                return Err(NveModStatus::NotFound);
            };
            if !matches_surface(s.owner_surface, surface) {
                return Err(NveModStatus::NotFound);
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
    ) -> Result<(), NveModStatus> {
        let mut guard = self
            .shared
            .sessions
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let Some(s) = guard.get_mut(&session_id) else {
            return Err(NveModStatus::NotFound);
        };
        if !matches_surface(s.owner_surface, surface) {
            return Err(NveModStatus::NotFound);
        }
        s.snapshot.allow_background_audio = allow;
        Ok(())
    }

    fn set_progress_interval_ms(
        &self,
        surface: SurfaceToken,
        session_id: u32,
        interval_ms: u32,
    ) -> Result<(), NveModStatus> {
        {
            let mut guard = self
                .shared
                .sessions
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let Some(s) = guard.get_mut(&session_id) else {
                return Err(NveModStatus::NotFound);
            };
            if !matches_surface(s.owner_surface, surface) {
                return Err(NveModStatus::NotFound);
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
    ) -> Result<VideoPlaybackSnapshot, NveModStatus> {
        if !self.shared.has_authorized_session(surface, session_id) {
            return Err(NveModStatus::NotFound);
        }
        #[cfg(target_arch = "wasm32")]
        let live = wasm_impl::read_live_metrics(self.shared.instance_id(), session_id);
        let mut guard = self
            .shared
            .sessions
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let Some(s) = guard.get_mut(&session_id) else {
            return Err(NveModStatus::NotFound);
        };
        if !matches_surface(s.owner_surface, surface) {
            return Err(NveModStatus::NotFound);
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
mod tests {
    use super::*;
    use std::ffi::c_void;
    use std::sync::Mutex;

    use nve_abi::{HostServiceId, SurfaceId};
    use nve_backend_web::WebBackend;
    use nve_engine::StoreBackend;
    use nve_store::{ChangeSet, NodeId, NodeStore, NveTable};
    use nve_video::{VideoEvent, VideoPlayer, VideoResizeMode, NVE_MOD_VIDEO_SERVICE_ID};

    #[test]
    fn ssr_emits_initial_src_only_when_session_id_is_zero_and_validates_urls() {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let ssr_node = tx.create();
        let live_node = tx.create();
        let unsafe_node = tx.create();
        tx.set_children(NodeId::ROOT, &[ssr_node, live_node, unsafe_node]);
        tx.edit::<VideoPlayer>(ssr_node)
            .session_id(0)
            .fit(VideoResizeMode::Cover)
            .controls(true)
            .poster_uri("https://cdn.nve.dev/poster.jpg")
            .initial_src("https://cdn.nve.dev/bootstrap.mp4");
        tx.edit::<VideoPlayer>(live_node)
            .session_id(9)
            .fit(VideoResizeMode::Fill)
            .controls(false)
            .poster_uri("blob:https://cdn.nve.dev/poster-blob")
            .initial_src("https://cdn.nve.dev/should-not-emit.mp4");
        tx.edit::<VideoPlayer>(unsafe_node)
            .session_id(0)
            .poster_uri("javascript:alert(1)")
            .initial_src("data:video/mp4;base64,AAAA");
        let mut changes = ChangeSet::default();
        tx.commit_into(&mut changes);

        let mut web = WebBackend::new();
        let video = WebVideo::headless();
        web.table_registry_mut().register(video.table_system());

        let html = web.render_html(&store);
        assert!(html.contains("src=\"https://cdn.nve.dev/bootstrap.mp4\""));
        assert!(html.contains("poster=\"https://cdn.nve.dev/poster.jpg\""));
        assert!(html.contains("poster=\"blob:https://cdn.nve.dev/poster-blob\""));
        assert!(html.contains("playsinline"));
        assert!(html.contains("object-fit:cover;"));
        assert!(html.contains("object-fit:fill;"));
        assert!(!html.contains("should-not-emit.mp4"));
        assert!(!html.contains("javascript:"));
        assert!(!html.contains("data:video"));
    }

    #[test]
    fn commit_node_never_writes_src_attribute() {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let node = tx.create();
        tx.set_children(NodeId::ROOT, &[node]);
        tx.edit::<VideoPlayer>(node)
            .session_id(0)
            .fit(VideoResizeMode::Contain)
            .controls(true)
            .poster_uri("https://cdn.nve.dev/p.png")
            .initial_src("https://cdn.nve.dev/v.mp4");
        let mut changes = ChangeSet::default();
        tx.commit_into(&mut changes);

        let mut web = WebBackend::new();
        web.renderer_mut().set_track_connected_sync(true);
        let video = WebVideo::headless();
        web.table_registry_mut().register(video.table_system());
        web.commit(&store, &changes).expect("commit");
        let attrs = web.renderer().plugin_attrs(node);
        assert!(
            !attrs.iter().any(|(k, _)| k == "src"),
            "commit_node must never write src: {attrs:?}"
        );
        assert!(attrs
            .iter()
            .any(|(k, v)| k == "poster" && v == "https://cdn.nve.dev/p.png"));
        assert!(attrs.iter().any(|(k, _)| k == "playsinline"));
        assert!(attrs.iter().any(|(k, _)| k == "controls"));
        assert_eq!(
            web.renderer().plugin_inline_css(node),
            Some("object-fit:contain;")
        );
        let syncs = web.renderer_mut().drain_connected_sync_requests();
        assert_eq!(syncs, vec![(VideoPlayer::slot(), node)]);
    }

    #[test]
    fn hydration_decision_adopts_matching_ssr_src_without_reload() {
        assert_eq!(
            compute_hydration_src_action(
                Some("https://cdn.nve.dev/v.mp4"),
                "https://cdn.nve.dev/v.mp4",
                0
            ),
            HydrationSrcAction::AdoptExisting {
                synthesize_ready: false
            }
        );
        assert_eq!(
            compute_hydration_src_action(
                Some("https://cdn.nve.dev/v.mp4"),
                "https://cdn.nve.dev/v.mp4",
                1
            ),
            HydrationSrcAction::AdoptExisting {
                synthesize_ready: true
            }
        );
        assert_eq!(
            compute_hydration_src_action(
                Some("https://cdn.nve.dev/old.mp4"),
                "https://cdn.nve.dev/new.mp4",
                4
            ),
            HydrationSrcAction::AssignDesired
        );
        assert_eq!(
            compute_hydration_src_action(None, "", 0),
            HydrationSrcAction::LeaveEmpty
        );
    }

    #[test]
    fn web_video_auth_null_suppression_validation_events_and_drop() {
        let received: Arc<Mutex<Vec<(SurfaceToken, VideoEvent)>>> = Arc::new(Mutex::new(Vec::new()));
        let recv_ctx = Arc::into_raw(Arc::clone(&received)) as *mut c_void;

        unsafe extern "C" fn capture(
            sink_ctx: *mut c_void,
            target: SurfaceToken,
            service_id: HostServiceId,
            event_id: u32,
            _flags: u32,
            ptr: *const u8,
            len: usize,
        ) -> i32 {
            assert_eq!(service_id, NVE_MOD_VIDEO_SERVICE_ID);
            let slice = if len == 0 {
                &[]
            } else {
                // SAFETY: `ptr` is valid for `len` bytes during emission.
                unsafe { std::slice::from_raw_parts(ptr, len) }
            };
            let ev = VideoEvent::read_direct(event_id, slice).expect("valid video event");
            // SAFETY: `sink_ctx` is live until reclaimed after `WebVideo` drops.
            let list = unsafe { &*(sink_ctx as *const Mutex<Vec<(SurfaceToken, VideoEvent)>>) };
            list.lock().unwrap().push((target, ev));
            NveModStatus::Ok.as_i32()
        }

        let shared_ref = {
            let v1 = WebVideo::headless();
            let v2 = WebVideo::headless();
            assert_ne!(v1.shared().instance_id(), v2.shared().instance_id());
            v1.set_event_sink(Some(NveDirectEventSink {
                sink_ctx: recv_ctx,
                emit_fn: Some(capture),
            }));

            let s1 = SurfaceToken::new(SurfaceId::new(1, 0), 1);
            let s2 = SurfaceToken::new(SurfaceId::new(2, 0), 1);

            let sid1 = v1
                .create_session(
                    s1,
                    VideoPlayerConfig {
                        source_uri: "blob:https://app.local/1".to_owned(),
                        autoplay: true,
                        muted: false,
                        looping: false,
                        allow_background_audio: false,
                        volume: 1.0,
                        playback_rate: 1.0,
                        progress_interval_ms: 0,
                    },
                )
                .unwrap();
            let sid2 = v1
                .create_session(
                    s2,
                    VideoPlayerConfig {
                        source_uri: "https://cdn.nve.dev/bg.mp4".to_owned(),
                        autoplay: true,
                        muted: false,
                        looping: false,
                        allow_background_audio: true,
                        volume: 1.0,
                        playback_rate: 1.0,
                        progress_interval_ms: 250,
                    },
                )
                .unwrap();

            // Null-owner session must suppress sink broadcasts.
            let null_sid = v1
                .create_session(
                    SurfaceToken::NULL,
                    VideoPlayerConfig {
                        source_uri: "https://cdn.nve.dev/null.mp4".to_owned(),
                        autoplay: true,
                        muted: false,
                        looping: false,
                        allow_background_audio: false,
                        volume: 1.0,
                        playback_rate: 1.0,
                        progress_interval_ms: 250,
                    },
                )
                .unwrap();
            v1.shared().record_ready(null_sid, 10_000, 640, 360);
            v1.shared().record_progress(null_sid, 500, 10_000, 1_000);
            v1.shared().record_ended(null_sid);
            v1.shared().record_error(null_sid, -1, "err");
            assert!(
                received.lock().unwrap().iter().all(|(t, _)| !t.is_null()),
                "null-owner broadcasts must be suppressed"
            );

            // Cross-surface authorization oracle (must return NotFound even with invalid args).
            assert_eq!(v1.set_source(s2, sid1, "javascript:alert(1)"), Err(NveModStatus::NotFound));
            assert_eq!(v1.set_volume(s2, sid1, f32::NAN), Err(NveModStatus::NotFound));
            assert_eq!(v1.set_playback_rate(s2, sid1, 0.0), Err(NveModStatus::NotFound));
            assert_eq!(v1.pause(s2, sid1), Err(NveModStatus::NotFound));
            assert_eq!(v1.playback_state(s2, sid1), Err(NveModStatus::NotFound));
            assert_eq!(v1.close_session(s2, sid1), Err(NveModStatus::NotFound));

            // Owner validation errors.
            assert_eq!(v1.set_source(s1, sid1, "javascript:alert(1)"), Err(NveModStatus::InvalidArg));
            assert_eq!(v1.set_volume(s1, sid1, f32::NAN), Err(NveModStatus::InvalidArg));
            assert_eq!(v1.set_volume(s1, sid1, f32::INFINITY), Err(NveModStatus::InvalidArg));
            assert_eq!(v1.set_playback_rate(s1, sid1, -1.0), Err(NveModStatus::InvalidArg));

            // Event sink delivery for valid surface-owned session.
            v1.shared().record_ready(sid2, 30_000, 1280, 720);
            v1.shared().record_progress(sid2, 1_500, 30_000, 5_000);
            v1.shared().record_ended(sid2);
            v1.shared().record_error(sid2, -7, "net");
            assert!(received.lock().unwrap().iter().any(|(t, ev)| *t == s2
                && *ev == VideoEvent::Ready {
                    session_id: sid2,
                    duration_ms: 30_000,
                    width: 1280,
                    height: 720,
                }));

            // Detach auto-pauses when allow_background_audio == false, preserves playing when true.
            assert!(v1.shared().on_view_detach(sid1, Some(4_200)));
            let snap1 = v1.playback_state(s1, sid1).unwrap();
            assert_eq!(snap1.position_ms, 4_200);
            assert_eq!(snap1.state, VideoPlaybackState::Paused);

            v1.play(s2, sid2).unwrap();
            assert!(!v1.shared().on_view_detach(sid2, Some(8_000)));
            let snap2 = v1.playback_state(s2, sid2).unwrap();
            assert_eq!(snap2.position_ms, 8_000);
            assert_eq!(snap2.state, VideoPlaybackState::Playing);

            // Surface teardown closes only s1's session.
            v1.on_surface_teardown(s1);
            assert_eq!(v1.playback_state(s1, sid1), Err(NveModStatus::NotFound));
            assert!(v1.playback_state(s2, sid2).is_ok());

            Arc::clone(v1.shared())
        };
        // `WebVideo::drop` must clear the event sink and close all sessions.
        assert!(shared_ref.event_sink().is_none());
        assert_eq!(shared_ref.session_count(), 0);
        // SAFETY: `recv_ctx` was produced by `Arc::into_raw` above and the sink has been cleared.
        unsafe { drop(Arc::from_raw(recv_ctx as *const Mutex<Vec<(SurfaceToken, VideoEvent)>>)) };
    }
}
