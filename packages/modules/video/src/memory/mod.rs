//! Deterministic in-memory [`VideoBackend`] for tests, SSR, and headless harnesses.

use std::collections::BTreeMap;
use std::sync::atomic::AtomicU32;
use std::sync::Mutex;

use nativeview_abi::{lock_unpoison, NvDirectEventSink, NvModStatus, SurfaceToken};

use crate::policy::{
    validate_media_uri, validate_playback_rate, validate_volume, MediaUriSchemePolicy,
};
use crate::spec::{
    emit_video_state_changed, VideoBackend, VideoCapabilities, VideoPlaybackSnapshot,
    VideoPlaybackState, VideoPlayerConfig,
};
use crate::VideoEvent;

mod simulate;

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
        lock_unpoison(&self.inner).sink = sink;
    }

    /// Drains all recorded `(owner_surface, VideoEvent)` tuples for in-process test assertions.
    pub fn take_events(&self) -> Vec<(SurfaceToken, VideoEvent)> {
        std::mem::take(&mut lock_unpoison(&self.inner).recorded_events)
    }

    /// Returns a cloned snapshot of `session_id`'s full metadata, if present.
    pub fn session_info(&self, session_id: u32) -> Option<MemoryVideoSession> {
        lock_unpoison(&self.inner).sessions.get(&session_id).cloned()
    }

    /// Returns the number of live sessions currently open.
    pub fn session_count(&self) -> usize {
        lock_unpoison(&self.inner).sessions.len()
    }

    fn alloc_session_id(&self) -> u32 {
        nativeview_abi::alloc_nonzero_u32(&self.next_session_id)
    }

    #[inline]
    fn with_session_mut<R>(
        &self,
        surface: SurfaceToken,
        session_id: u32,
        f: impl FnOnce(&mut MemoryVideoSession) -> Result<R, NvModStatus>,
    ) -> Result<R, NvModStatus> {
        let mut guard = lock_unpoison(&self.inner);
        let session = guard.sessions.get_mut(&session_id).ok_or(NvModStatus::NotFound)?;
        if !matches_surface(session.owner_surface, surface) {
            return Err(NvModStatus::NotFound);
        }
        f(session)
    }

    fn set_playback_state(
        &self,
        surface: SurfaceToken,
        session_id: u32,
        next_state: VideoPlaybackState,
    ) -> Result<(), NvModStatus> {
        let (owner, sink, changed) = {
            let mut guard = lock_unpoison(&self.inner);
            let Some(s) = guard.sessions.get_mut(&session_id) else {
                return Err(NvModStatus::NotFound);
            };
            if !matches_surface(s.owner_surface, surface) {
                return Err(NvModStatus::NotFound);
            }
            let changed = s.snapshot.state != next_state;
            s.snapshot.state = next_state;
            let owner = s.owner_surface;
            if changed {
                guard.recorded_events.push((
                    owner,
                    VideoEvent::StateChanged { session_id, state: next_state },
                ));
            }
            (owner, guard.sink, changed)
        };
        if changed && !owner.is_null() && let Some(sink) = sink {
            let _ = emit_video_state_changed(sink, owner, session_id, next_state);
        }
        Ok(())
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
            let mut guard = lock_unpoison(&self.inner);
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
        let mut guard = lock_unpoison(&self.inner);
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
            let mut guard = lock_unpoison(&self.inner);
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
                VideoEvent::StateChanged { session_id, state: next_state },
            ));
            (owner, guard.sink, next_state)
        };
        if !owner.is_null() && let Some(sink) = sink {
            let _ = emit_video_state_changed(sink, owner, session_id, next_state);
        }
        Ok(())
    }

    fn play(&self, surface: SurfaceToken, session_id: u32) -> Result<(), NvModStatus> {
        self.set_playback_state(surface, session_id, VideoPlaybackState::Playing)
    }

    fn pause(&self, surface: SurfaceToken, session_id: u32) -> Result<(), NvModStatus> {
        self.set_playback_state(surface, session_id, VideoPlaybackState::Paused)
    }

    #[inline]
    fn seek_ms(
        &self,
        surface: SurfaceToken,
        session_id: u32,
        position_ms: u64,
    ) -> Result<(), NvModStatus> {
        self.with_session_mut(surface, session_id, |s| {
            s.snapshot.position_ms = if s.snapshot.duration_ms > 0 {
                position_ms.min(s.snapshot.duration_ms)
            } else {
                position_ms
            };
            Ok(())
        })
    }

    #[inline]
    fn set_volume(
        &self,
        surface: SurfaceToken,
        session_id: u32,
        volume: f32,
    ) -> Result<(), NvModStatus> {
        self.with_session_mut(surface, session_id, |s| {
            s.snapshot.volume = validate_volume(volume)?;
            Ok(())
        })
    }

    #[inline]
    fn set_muted(
        &self,
        surface: SurfaceToken,
        session_id: u32,
        muted: bool,
    ) -> Result<(), NvModStatus> {
        self.with_session_mut(surface, session_id, |s| {
            s.snapshot.muted = muted;
            Ok(())
        })
    }

    #[inline]
    fn set_looping(
        &self,
        surface: SurfaceToken,
        session_id: u32,
        looping: bool,
    ) -> Result<(), NvModStatus> {
        self.with_session_mut(surface, session_id, |s| {
            s.snapshot.looping = looping;
            Ok(())
        })
    }

    #[inline]
    fn set_playback_rate(
        &self,
        surface: SurfaceToken,
        session_id: u32,
        rate: f32,
    ) -> Result<(), NvModStatus> {
        self.with_session_mut(surface, session_id, |s| {
            s.snapshot.playback_rate = validate_playback_rate(rate)?;
            Ok(())
        })
    }

    #[inline]
    fn set_allow_background_audio(
        &self,
        surface: SurfaceToken,
        session_id: u32,
        allow: bool,
    ) -> Result<(), NvModStatus> {
        self.with_session_mut(surface, session_id, |s| {
            s.snapshot.allow_background_audio = allow;
            Ok(())
        })
    }

    #[inline]
    fn set_progress_interval_ms(
        &self,
        surface: SurfaceToken,
        session_id: u32,
        interval_ms: u32,
    ) -> Result<(), NvModStatus> {
        self.with_session_mut(surface, session_id, |s| {
            s.progress_interval_ms = nativeview_abi::DurationMs(interval_ms);
            Ok(())
        })
    }

    #[inline]
    fn playback_state(
        &self,
        surface: SurfaceToken,
        session_id: u32,
    ) -> Result<VideoPlaybackSnapshot, NvModStatus> {
        let guard = lock_unpoison(&self.inner);
        let s = guard.sessions.get(&session_id).ok_or(NvModStatus::NotFound)?;
        if !matches_surface(s.owner_surface, surface) {
            return Err(NvModStatus::NotFound);
        }
        Ok(s.snapshot)
    }

    fn on_surface_teardown(&self, surface: SurfaceToken) {
        let canonical = surface.canonicalize();
        if !canonical.is_null() {
            lock_unpoison(&self.inner)
                .sessions
                .retain(|_, session| session.owner_surface != canonical);
        }
    }
}
