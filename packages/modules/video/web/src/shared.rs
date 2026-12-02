//! Surface-isolated shared state for [`crate::WebVideo`] and [`crate::VideoWebSystem`].

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::Mutex;

use nve_abi::{NveDirectEventSink, NveModStatus, SurfaceToken};
use nve_video::{
    emit_video_ended, emit_video_error, emit_video_progress, emit_video_ready,
    emit_video_state_changed, validate_media_uri, validate_playback_rate, validate_volume,
    MediaUriSchemePolicy, VideoCapabilities, VideoPlaybackSnapshot, VideoPlaybackState,
    VideoPlayerConfig,
};

static NEXT_INSTANCE_ID: AtomicU64 = AtomicU64::new(1);

#[inline]
pub(crate) fn matches_surface(owner: SurfaceToken, caller: SurfaceToken) -> bool {
    let caller = caller.canonicalize();
    caller.is_null() || owner.is_null() || owner == caller
}

/// Decision computed during `sync_connected` for zero-reload SSR hydration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HydrationSrcAction {
    /// Existing `<video src="...">` matches `desired_src`: keep DOM `src` untouched (zero reload).
    AdoptExisting { synthesize_ready: bool },
    /// DOM `src` differs or is missing and `desired_src` is non-empty: assign `src`.
    AssignDesired,
    /// `desired_src` is empty: do not touch `src`.
    LeaveEmpty,
}

/// Computes the zero-reload SSR hydration action for a `<video>` element.
#[must_use]
#[inline]
pub fn compute_hydration_src_action(
    existing_src: Option<&str>,
    desired_src: &str,
    ready_state: u16,
) -> HydrationSrcAction {
    if desired_src.is_empty() {
        return HydrationSrcAction::LeaveEmpty;
    }
    if existing_src.is_some_and(|s| s.trim_start_matches(' ') == desired_src) {
        HydrationSrcAction::AdoptExisting {
            synthesize_ready: ready_state >= 1,
        }
    } else {
        HydrationSrcAction::AssignDesired
    }
}

/// Per-session state stored inside [`WebVideoShared`].
#[derive(Debug, Clone, PartialEq)]
pub struct WebVideoSessionState {
    pub session_id: u32,
    pub owner_surface: SurfaceToken,
    pub source_uri: String,
    pub autoplay: bool,
    pub progress_interval_ms: u32,
    pub snapshot: VideoPlaybackSnapshot,
}

/// Surface-isolated shared registry (`Send + Sync`, zero `unsafe`) shared between
/// [`crate::WebVideo`] (Direct-FFI control plane) and [`crate::VideoWebSystem`] (DOM presentation).
pub struct WebVideoShared {
    instance_id: u64,
    next_session_id: AtomicU32,
    pub(crate) sessions: Mutex<BTreeMap<u32, WebVideoSessionState>>,
    pub(crate) sink: Mutex<Option<NveDirectEventSink>>,
}

impl Default for WebVideoShared {
    fn default() -> Self {
        Self::new()
    }
}

impl WebVideoShared {
    #[must_use]
    pub fn new() -> Self {
        let instance_id = loop {
            let id = NEXT_INSTANCE_ID.fetch_add(1, Ordering::Relaxed);
            if id != 0 {
                break id;
            }
        };
        Self {
            instance_id,
            next_session_id: AtomicU32::new(1),
            sessions: Mutex::new(BTreeMap::new()),
            sink: Mutex::new(None),
        }
    }

    #[must_use]
    #[inline]
    pub fn instance_id(&self) -> u64 {
        self.instance_id
    }

    pub fn set_event_sink(&self, sink: Option<NveDirectEventSink>) {
        *self.sink.lock().unwrap_or_else(|e| e.into_inner()) = sink;
    }

    #[inline]
    pub fn event_sink(&self) -> Option<NveDirectEventSink> {
        *self.sink.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn capabilities(&self) -> VideoCapabilities {
        VideoCapabilities {
            supported: true,
            supports_hardware_decode: true,
            supports_external_texture: false,
            supports_rate_control: true,
            supports_pip: false,
            reserved0: 0,
            reserved1: 0,
            reserved2: 0,
        }
    }

    fn alloc_session_id(&self) -> u32 {
        loop {
            let id = self.next_session_id.fetch_add(1, Ordering::Relaxed);
            if id != 0 {
                return id;
            }
        }
    }

    pub fn has_authorized_session(&self, surface: SurfaceToken, session_id: u32) -> bool {
        let guard = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
        guard
            .get(&session_id)
            .is_some_and(|s| matches_surface(s.owner_surface, surface))
    }

    pub fn create_session(
        &self,
        surface: SurfaceToken,
        config: VideoPlayerConfig,
    ) -> Result<u32, NveModStatus> {
        let source_uri = if config.source_uri.is_empty() {
            String::new()
        } else {
            validate_media_uri(&config.source_uri, MediaUriSchemePolicy::Web)?.to_owned()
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
        let entry = WebVideoSessionState {
            session_id,
            owner_surface,
            source_uri,
            autoplay: config.autoplay,
            progress_interval_ms: config.progress_interval_ms,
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
        self.sessions
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(session_id, entry);
        if state != VideoPlaybackState::Idle {
            self.emit_state_changed(owner_surface, session_id, state);
        }
        Ok(session_id)
    }

    pub fn close_session(
        &self,
        surface: SurfaceToken,
        session_id: u32,
    ) -> Result<WebVideoSessionState, NveModStatus> {
        let mut guard = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
        let Some(existing) = guard.get(&session_id) else {
            return Err(NveModStatus::NotFound);
        };
        if !matches_surface(existing.owner_surface, surface) {
            return Err(NveModStatus::NotFound);
        }
        guard.remove(&session_id).ok_or(NveModStatus::NotFound)
    }

    pub fn session_clone(&self, session_id: u32) -> Option<WebVideoSessionState> {
        self.sessions
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&session_id)
            .cloned()
    }

    pub fn session_ids_for_surface(&self, surface: SurfaceToken) -> Vec<u32> {
        let surface = surface.canonicalize();
        if surface.is_null() {
            return Vec::new();
        }
        self.sessions
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .filter_map(|(&sid, s)| (s.owner_surface == surface).then_some(sid))
            .collect()
    }

    pub fn all_session_ids(&self) -> Vec<u32> {
        self.sessions
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .keys()
            .copied()
            .collect()
    }

    pub fn session_count(&self) -> usize {
        self.sessions
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .len()
    }

    pub fn set_source(
        &self,
        surface: SurfaceToken,
        session_id: u32,
        uri: &str,
    ) -> Result<(String, bool), NveModStatus> {
        let (owner, valid, next_state, autoplay) = {
            let mut guard = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
            let Some(s) = guard.get_mut(&session_id) else {
                return Err(NveModStatus::NotFound);
            };
            if !matches_surface(s.owner_surface, surface) {
                return Err(NveModStatus::NotFound);
            }
            let valid = validate_media_uri(uri, MediaUriSchemePolicy::Web)?.to_owned();
            s.source_uri = valid.clone();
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
            (s.owner_surface, valid, next_state, s.autoplay)
        };
        self.emit_state_changed(owner, session_id, next_state);
        Ok((valid, autoplay))
    }

    pub fn mark_state_for_surface(
        &self,
        surface: SurfaceToken,
        session_id: u32,
        state: VideoPlaybackState,
    ) -> Result<(), NveModStatus> {
        let (owner, changed) = {
            let mut guard = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
            let Some(s) = guard.get_mut(&session_id) else {
                return Err(NveModStatus::NotFound);
            };
            if !matches_surface(s.owner_surface, surface) {
                return Err(NveModStatus::NotFound);
            }
            let changed = s.snapshot.state != state;
            s.snapshot.state = state;
            (s.owner_surface, changed)
        };
        if changed {
            self.emit_state_changed(owner, session_id, state);
        }
        Ok(())
    }

    pub fn mark_state(&self, session_id: u32, state: VideoPlaybackState) -> Result<(), NveModStatus> {
        self.mark_state_for_surface(SurfaceToken::NULL, session_id, state)
    }

    /// Snapshots `position_ms` on view detach and returns `true` if the DOM element must be
    /// auto-paused (`!allow_background_audio`).
    pub fn on_view_detach(&self, session_id: u32, position_ms: Option<u64>) -> bool {
        let (owner, should_pause, state_changed) = {
            let mut guard = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
            let Some(s) = guard.get_mut(&session_id) else {
                return true;
            };
            if let Some(pos) = position_ms {
                s.snapshot.position_ms = pos;
            }
            let should_pause = !s.snapshot.allow_background_audio;
            let state_changed = should_pause && s.snapshot.state == VideoPlaybackState::Playing;
            if state_changed {
                s.snapshot.state = VideoPlaybackState::Paused;
            }
            (s.owner_surface, should_pause, state_changed)
        };
        if state_changed {
            self.emit_state_changed(owner, session_id, VideoPlaybackState::Paused);
        }
        should_pause
    }

    pub fn record_ready(&self, session_id: u32, duration_ms: u64, width: u32, height: u32) {
        let (owner, next_state) = {
            let mut guard = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
            let Some(s) = guard.get_mut(&session_id) else {
                return;
            };
            s.snapshot.duration_ms = duration_ms;
            s.snapshot.video_width = width;
            s.snapshot.video_height = height;
            let next = if s.snapshot.state == VideoPlaybackState::Loading
                || s.snapshot.state == VideoPlaybackState::Idle
            {
                s.snapshot.state = VideoPlaybackState::Ready;
                Some(VideoPlaybackState::Ready)
            } else {
                None
            };
            (s.owner_surface, next)
        };
        if !owner.is_null() && let Some(sink) = self.event_sink() {
            let _ = emit_video_ready(sink, owner, session_id, duration_ms, width, height);
            if let Some(st) = next_state {
                let _ = emit_video_state_changed(sink, owner, session_id, st);
            }
        }
    }

    pub fn record_progress(
        &self,
        session_id: u32,
        position_ms: u64,
        duration_ms: u64,
        buffered_ms: u64,
    ) {
        let owner = {
            let mut guard = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
            let Some(s) = guard.get_mut(&session_id) else {
                return;
            };
            s.snapshot.position_ms = position_ms;
            s.snapshot.duration_ms = duration_ms;
            s.snapshot.buffered_ms = buffered_ms;
            if s.progress_interval_ms == 0 {
                return;
            }
            s.owner_surface
        };
        if !owner.is_null() && let Some(sink) = self.event_sink() {
            let _ = emit_video_progress(sink, owner, session_id, position_ms, duration_ms, buffered_ms);
        }
    }

    pub fn record_ended(&self, session_id: u32) {
        let (owner, state_changed) = {
            let mut guard = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
            let Some(s) = guard.get_mut(&session_id) else {
                return;
            };
            let state_changed = !s.snapshot.looping && s.snapshot.state != VideoPlaybackState::Ended;
            if state_changed {
                s.snapshot.state = VideoPlaybackState::Ended;
            }
            (s.owner_surface, state_changed)
        };
        if !owner.is_null() && let Some(sink) = self.event_sink() {
            let _ = emit_video_ended(sink, owner, session_id);
            if state_changed {
                let _ = emit_video_state_changed(sink, owner, session_id, VideoPlaybackState::Ended);
            }
        }
    }

    pub fn record_error(&self, session_id: u32, code: i32, message: &str) {
        let owner = {
            let mut guard = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
            let Some(s) = guard.get_mut(&session_id) else {
                return;
            };
            s.snapshot.state = VideoPlaybackState::Failed;
            s.owner_surface
        };
        if !owner.is_null() && let Some(sink) = self.event_sink() {
            let _ = emit_video_error(sink, owner, session_id, code, message);
            let _ = emit_video_state_changed(sink, owner, session_id, VideoPlaybackState::Failed);
        }
    }

    pub fn emit_state_changed(
        &self,
        owner: SurfaceToken,
        session_id: u32,
        state: VideoPlaybackState,
    ) {
        if !owner.is_null() && let Some(sink) = self.event_sink() {
            let _ = emit_video_state_changed(sink, owner, session_id, state);
        }
    }
}
