//! Deterministic in-memory [`VideoBackend`](crate::VideoBackend) for tests, SSR, and headless harnesses.

use std::collections::BTreeMap;
use std::sync::atomic::AtomicU32;
use std::sync::Mutex;

use nativeview_abi::{NvDirectEventSink, NvModStatus, SurfaceToken};

use crate::spec::{
    emit_video_ended, emit_video_error, emit_video_progress, emit_video_ready,
    emit_video_state_changed, VideoBackend, VideoCapabilities, VideoPlaybackSnapshot,
    VideoPlaybackState, VideoPlayerConfig,
};
use crate::policy::{
    validate_media_uri, validate_playback_rate, validate_volume, MediaUriSchemePolicy,
};
use crate::VideoEvent;

#[inline]
fn matches_surface(owner: SurfaceToken, caller: SurfaceToken) -> bool {
    owner.matches_caller(caller)
}

#[repr(transparent)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct VideoSessionId(pub u32);

/// Snapshot of a single session managed by [`MemoryVideo`].
#[derive(Debug, Clone, PartialEq)]
pub struct MemoryVideoSession {
    pub session_id: VideoSessionId,
    pub owner_surface: SurfaceToken,
    pub source_uri: String,
    pub autoplay: bool,
    pub progress_interval_ms: nativeview_abi::DurationMs,
    pub snapshot: VideoPlaybackSnapshot,
}

struct MemoryVideoInner {
    sessions: BTreeMap<u32, MemoryVideoSession>,
    sink: Option<NvDirectEventSink>,
    recorded_events: Vec<(SurfaceToken, VideoEvent)>,
}

/// Deterministic in-memory video playback backend with per-surface ownership, teardown reaping,
/// Direct-FFI push-event emission to `owner_surface`, and zero-allocation POD hot paths.
pub struct MemoryVideo {
    next_session_id: AtomicU32,
    scheme_policy: MediaUriSchemePolicy,
    capabilities: VideoCapabilities,
    inner: Mutex<MemoryVideoInner>,
}

impl Default for MemoryVideo {
    fn default() -> Self {
        Self::new()
    }
}

impl MemoryVideo {
    /// Creates a [`MemoryVideo`] enforcing native URI policy (`https://`, `http://`, `file://`).
    #[must_use]
    pub fn new() -> Self {
        Self::with_policy(MediaUriSchemePolicy::Native)
    }

    /// Creates a [`MemoryVideo`] with an explicit [`MediaUriSchemePolicy`].
    #[must_use]
    pub fn with_policy(scheme_policy: MediaUriSchemePolicy) -> Self {
        Self {
            next_session_id: AtomicU32::new(1),
            scheme_policy,
            capabilities: VideoCapabilities {
                supported: true,
                supports_hardware_decode: true,
                supports_external_texture: true,
                supports_rate_control: true,
                supports_pip: false,
                reserved0: 0,
                reserved1: 0,
                reserved2: 0,
            },
            inner: Mutex::new(MemoryVideoInner {
                sessions: BTreeMap::new(),
                sink: None,
                recorded_events: Vec::new(),
            }),
        }
    }

    /// Overrides the reported [`VideoCapabilities`] flags.
    pub fn set_capabilities(&mut self, capabilities: VideoCapabilities) {
        self.capabilities = capabilities;
    }

    /// Attaches or clears the Direct-FFI push event sink.
    pub fn set_event_sink(&self, sink: Option<NvDirectEventSink>) {
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).sink = sink;
    }

    /// Drains all recorded `(owner_surface, VideoEvent)` tuples for in-process test assertions.
    pub fn take_events(&self) -> Vec<(SurfaceToken, VideoEvent)> {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        std::mem::take(&mut guard.recorded_events)
    }

    /// Returns a cloned snapshot of `session_id`'s full metadata, if present.
    pub fn session_info(&self, session_id: u32) -> Option<MemoryVideoSession> {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .sessions
            .get(&session_id)
            .cloned()
    }

    /// Returns the number of live sessions currently open.
    pub fn session_count(&self) -> usize {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .sessions
            .len()
    }

    /// Simulates media metadata becoming ready for `session_id` and emits `ready` + `state_changed`.
    pub fn simulate_ready(
        &self,
        session_id: u32,
        duration_ms: u64,
        width: u32,
        height: u32,
    ) -> Result<(), NvModStatus> {
        let (owner, sink, next_state) = {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let Some(s) = guard.sessions.get_mut(&session_id) else {
                return Err(NvModStatus::NotFound);
            };
            s.snapshot.duration_ms = duration_ms;
            s.snapshot.video_width = width;
            s.snapshot.video_height = height;
            let next_state = if s.autoplay {
                VideoPlaybackState::Playing
            } else {
                VideoPlaybackState::Ready
            };
            s.snapshot.state = next_state;
            let owner = s.owner_surface;
            guard.recorded_events.push((
                owner,
                VideoEvent::Ready {
                    session_id,
                    duration_ms,
                    width,
                    height,
                },
            ));
            guard.recorded_events.push((
                owner,
                VideoEvent::StateChanged {
                    session_id,
                    state: next_state,
                },
            ));
            (owner, guard.sink, next_state)
        };
        if !owner.is_null() && let Some(sink) = sink {
            let _ = emit_video_ready(sink, owner, session_id, duration_ms, width, height);
            let _ = emit_video_state_changed(sink, owner, session_id, next_state);
        }
        Ok(())
    }

    /// Simulates a periodic progress tick (no-op returning `Ok(false)` if `progress_interval_ms == 0`).
    pub fn simulate_progress(
        &self,
        session_id: u32,
        position_ms: u64,
        buffered_ms: u64,
    ) -> Result<bool, NvModStatus> {
        let (owner, sink, duration_ms) = {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let Some(s) = guard.sessions.get_mut(&session_id) else {
                return Err(NvModStatus::NotFound);
            };
            s.snapshot.position_ms = position_ms;
            s.snapshot.buffered_ms = buffered_ms;
            if s.progress_interval_ms.0 == 0 {
                return Ok(false);
            }
            let owner = s.owner_surface;
            let dur = s.snapshot.duration_ms;
            guard.recorded_events.push((
                owner,
                VideoEvent::Progress {
                    session_id,
                    position_ms,
                    duration_ms: dur,
                    buffered_ms,
                },
            ));
            (owner, guard.sink, dur)
        };
        if !owner.is_null() && let Some(sink) = sink {
            let _ = emit_video_progress(sink, owner, session_id, position_ms, duration_ms, buffered_ms);
        }
        Ok(true)
    }

    /// Simulates end-of-item playback, looping to 0 if `looping == true`, else transitioning to `Ended`.
    pub fn simulate_ended(&self, session_id: u32) -> Result<(), NvModStatus> {
        let (owner, sink, state_transition) = {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let Some(s) = guard.sessions.get_mut(&session_id) else {
                return Err(NvModStatus::NotFound);
            };
            let owner = s.owner_surface;
            let state_transition = if s.snapshot.looping {
                s.snapshot.position_ms = 0;
                s.snapshot.state = VideoPlaybackState::Playing;
                None
            } else {
                s.snapshot.state = VideoPlaybackState::Ended;
                Some(VideoPlaybackState::Ended)
            };
            guard
                .recorded_events
                .push((owner, VideoEvent::Ended { session_id }));
            if let Some(st) = state_transition {
                guard.recorded_events.push((
                    owner,
                    VideoEvent::StateChanged {
                        session_id,
                        state: st,
                    },
                ));
            }
            (owner, guard.sink, state_transition)
        };
        if !owner.is_null() && let Some(sink) = sink {
            let _ = emit_video_ended(sink, owner, session_id);
            if let Some(st) = state_transition {
                let _ = emit_video_state_changed(sink, owner, session_id, st);
            }
        }
        Ok(())
    }

    /// Simulates a playback error, transitioning to `Failed` and emitting `error` + `state_changed`.
    pub fn simulate_error(
        &self,
        session_id: u32,
        code: i32,
        message: impl Into<String>,
    ) -> Result<(), NvModStatus> {
        let msg = message.into();
        let (owner, sink) = {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let Some(s) = guard.sessions.get_mut(&session_id) else {
                return Err(NvModStatus::NotFound);
            };
            s.snapshot.state = VideoPlaybackState::Failed;
            let owner = s.owner_surface;
            guard.recorded_events.push((
                owner,
                VideoEvent::Error {
                    session_id,
                    code,
                    message: msg.clone(),
                },
            ));
            guard.recorded_events.push((
                owner,
                VideoEvent::StateChanged {
                    session_id,
                    state: VideoPlaybackState::Failed,
                },
            ));
            (owner, guard.sink)
        };
        if !owner.is_null() && let Some(sink) = sink {
            let _ = emit_video_error(sink, owner, session_id, code, &msg);
            let _ = emit_video_state_changed(sink, owner, session_id, VideoPlaybackState::Failed);
        }
        Ok(())
    }

    fn alloc_session_id(&self) -> u32 {
        nativeview_abi::alloc_nonzero_u32(&self.next_session_id)
    }
}

impl VideoBackend for MemoryVideo {
    #[inline]
    fn capabilities(&self, _surface: SurfaceToken) -> Result<VideoCapabilities, NvModStatus> {
        Ok(self.capabilities)
    }

    fn create_session(
        &self,
        surface: SurfaceToken,
        config: VideoPlayerConfig,
    ) -> Result<u32, NvModStatus> {
        let source_uri = if config.source_uri.is_empty() {
            String::new()
        } else {
            validate_media_uri(&config.source_uri, self.scheme_policy)?.to_owned()
        };
        let volume = validate_volume(config.volume)?;
        let playback_rate = validate_playback_rate(if config.playback_rate == 0.0 {
            1.0
        } else {
            config.playback_rate
        })?;
        let state = if source_uri.is_empty() {
            VideoPlaybackState::Idle
        } else if config.autoplay {
            VideoPlaybackState::Playing
        } else {
            VideoPlaybackState::Loading
        };
        let owner_surface = surface.canonicalize();
        let session_id = self.alloc_session_id();
        let session = MemoryVideoSession {
            session_id: VideoSessionId(session_id),
            owner_surface,
            source_uri,
            autoplay: config.autoplay,
            progress_interval_ms: nativeview_abi::DurationMs(config.progress_interval_ms),
            snapshot: VideoPlaybackSnapshot {
                position_ms: 0,
                duration_ms: 0,
                buffered_ms: 0,
                volume,
                playback_rate,
                video_width: 0,
                video_height: 0,
                state,
                muted: config.muted,
                looping: config.looping,
                allow_background_audio: config.allow_background_audio,
                reserved: 0,
            },
        };
        let sink = {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            guard.sessions.insert(session_id, session);
            if state != VideoPlaybackState::Idle {
                guard.recorded_events.push((
                    owner_surface,
                    VideoEvent::StateChanged { session_id, state },
                ));
            }
            guard.sink
        };
        if state != VideoPlaybackState::Idle
            && !owner_surface.is_null()
            && let Some(sink) = sink
        {
            let _ = emit_video_state_changed(sink, owner_surface, session_id, state);
        }
        Ok(session_id)
    }

    fn close_session(&self, surface: SurfaceToken, session_id: u32) -> Result<(), NvModStatus> {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let Some(existing) = guard.sessions.get(&session_id) else {
            return Err(NvModStatus::NotFound);
        };
        if !matches_surface(existing.owner_surface, surface) {
            return Err(NvModStatus::NotFound);
        }
        guard.sessions.remove(&session_id);
        Ok(())
    }

    fn set_source(
        &self,
        surface: SurfaceToken,
        session_id: u32,
        uri: &str,
    ) -> Result<(), NvModStatus> {
        let (owner, sink, next_state) = {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let Some(s) = guard.sessions.get_mut(&session_id) else {
                return Err(NvModStatus::NotFound);
            };
            if !matches_surface(s.owner_surface, surface) {
                return Err(NvModStatus::NotFound);
            }
            let valid = validate_media_uri(uri, self.scheme_policy)?.to_owned();
            s.source_uri = valid;
            s.snapshot.position_ms = 0;
            s.snapshot.duration_ms = 0;
            s.snapshot.buffered_ms = 0;
            s.snapshot.video_width = 0;
            s.snapshot.video_height = 0;
            let next_state = if s.autoplay {
                VideoPlaybackState::Playing
            } else {
                VideoPlaybackState::Loading
            };
            s.snapshot.state = next_state;
            let owner = s.owner_surface;
            guard.recorded_events.push((
                owner,
                VideoEvent::StateChanged {
                    session_id,
                    state: next_state,
                },
            ));
            (owner, guard.sink, next_state)
        };
        if !owner.is_null() && let Some(sink) = sink {
            let _ = emit_video_state_changed(sink, owner, session_id, next_state);
        }
        Ok(())
    }

    fn play(&self, surface: SurfaceToken, session_id: u32) -> Result<(), NvModStatus> {
        let (owner, sink, changed) = {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let Some(s) = guard.sessions.get_mut(&session_id) else {
                return Err(NvModStatus::NotFound);
            };
            if !matches_surface(s.owner_surface, surface) {
                return Err(NvModStatus::NotFound);
            }
            let changed = s.snapshot.state != VideoPlaybackState::Playing;
            s.snapshot.state = VideoPlaybackState::Playing;
            let owner = s.owner_surface;
            if changed {
                guard.recorded_events.push((
                    owner,
                    VideoEvent::StateChanged {
                        session_id,
                        state: VideoPlaybackState::Playing,
                    },
                ));
            }
            (owner, guard.sink, changed)
        };
        if changed && !owner.is_null() && let Some(sink) = sink {
            let _ = emit_video_state_changed(sink, owner, session_id, VideoPlaybackState::Playing);
        }
        Ok(())
    }

    fn pause(&self, surface: SurfaceToken, session_id: u32) -> Result<(), NvModStatus> {
        let (owner, sink, changed) = {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let Some(s) = guard.sessions.get_mut(&session_id) else {
                return Err(NvModStatus::NotFound);
            };
            if !matches_surface(s.owner_surface, surface) {
                return Err(NvModStatus::NotFound);
            }
            let changed = s.snapshot.state != VideoPlaybackState::Paused;
            s.snapshot.state = VideoPlaybackState::Paused;
            let owner = s.owner_surface;
            if changed {
                guard.recorded_events.push((
                    owner,
                    VideoEvent::StateChanged {
                        session_id,
                        state: VideoPlaybackState::Paused,
                    },
                ));
            }
            (owner, guard.sink, changed)
        };
        if changed && !owner.is_null() && let Some(sink) = sink {
            let _ = emit_video_state_changed(sink, owner, session_id, VideoPlaybackState::Paused);
        }
        Ok(())
    }

    #[inline]
    fn seek_ms(
        &self,
        surface: SurfaceToken,
        session_id: u32,
        position_ms: u64,
    ) -> Result<(), NvModStatus> {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let Some(s) = guard.sessions.get_mut(&session_id) else {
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
        Ok(())
    }

    #[inline]
    fn set_volume(
        &self,
        surface: SurfaceToken,
        session_id: u32,
        volume: f32,
    ) -> Result<(), NvModStatus> {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let Some(s) = guard.sessions.get_mut(&session_id) else {
            return Err(NvModStatus::NotFound);
        };
        if !matches_surface(s.owner_surface, surface) {
            return Err(NvModStatus::NotFound);
        }
        s.snapshot.volume = validate_volume(volume)?;
        Ok(())
    }

    #[inline]
    fn set_muted(
        &self,
        surface: SurfaceToken,
        session_id: u32,
        muted: bool,
    ) -> Result<(), NvModStatus> {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let Some(s) = guard.sessions.get_mut(&session_id) else {
            return Err(NvModStatus::NotFound);
        };
        if !matches_surface(s.owner_surface, surface) {
            return Err(NvModStatus::NotFound);
        }
        s.snapshot.muted = muted;
        Ok(())
    }

    #[inline]
    fn set_looping(
        &self,
        surface: SurfaceToken,
        session_id: u32,
        looping: bool,
    ) -> Result<(), NvModStatus> {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let Some(s) = guard.sessions.get_mut(&session_id) else {
            return Err(NvModStatus::NotFound);
        };
        if !matches_surface(s.owner_surface, surface) {
            return Err(NvModStatus::NotFound);
        }
        s.snapshot.looping = looping;
        Ok(())
    }

    #[inline]
    fn set_playback_rate(
        &self,
        surface: SurfaceToken,
        session_id: u32,
        rate: f32,
    ) -> Result<(), NvModStatus> {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let Some(s) = guard.sessions.get_mut(&session_id) else {
            return Err(NvModStatus::NotFound);
        };
        if !matches_surface(s.owner_surface, surface) {
            return Err(NvModStatus::NotFound);
        }
        s.snapshot.playback_rate = validate_playback_rate(rate)?;
        Ok(())
    }

    #[inline]
    fn set_allow_background_audio(
        &self,
        surface: SurfaceToken,
        session_id: u32,
        allow: bool,
    ) -> Result<(), NvModStatus> {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let Some(s) = guard.sessions.get_mut(&session_id) else {
            return Err(NvModStatus::NotFound);
        };
        if !matches_surface(s.owner_surface, surface) {
            return Err(NvModStatus::NotFound);
        }
        s.snapshot.allow_background_audio = allow;
        Ok(())
    }

    #[inline]
    fn set_progress_interval_ms(
        &self,
        surface: SurfaceToken,
        session_id: u32,
        interval_ms: u32,
    ) -> Result<(), NvModStatus> {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let Some(s) = guard.sessions.get_mut(&session_id) else {
            return Err(NvModStatus::NotFound);
        };
        if !matches_surface(s.owner_surface, surface) {
            return Err(NvModStatus::NotFound);
        }
        s.progress_interval_ms = nativeview_abi::DurationMs(interval_ms);
        Ok(())
    }

    #[inline]
    fn playback_state(
        &self,
        surface: SurfaceToken,
        session_id: u32,
    ) -> Result<VideoPlaybackSnapshot, NvModStatus> {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let Some(s) = guard.sessions.get(&session_id) else {
            return Err(NvModStatus::NotFound);
        };
        if !matches_surface(s.owner_surface, surface) {
            return Err(NvModStatus::NotFound);
        }
        Ok(s.snapshot)
    }

    fn on_surface_teardown(&self, surface: SurfaceToken) {
        let surface = surface.canonicalize();
        if surface.is_null() {
            return;
        }
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard
            .sessions
            .retain(|_, session| session.owner_surface != surface);
    }
}
