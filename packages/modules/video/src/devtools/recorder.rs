//! Optional telemetry recorder and bounded playback log for `"nv.video"`.

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex};

use nativeview_abi::NodeId;

use crate::{
    ImageSampling, MemoryVideo, VideoEvent, VideoEventKind, VideoPlaybackSnapshot,
    VideoPlaybackState, VideoResizeMode, VideoSessionId,
};

/// Default bounded ring-buffer capacity for recorded video playback events.
pub const DEFAULT_VIDEO_LOG_CAPACITY: usize = 256;

impl VideoEventKind {
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ready => "ready",
            Self::StateChanged => "state_changed",
            Self::Progress => "progress",
            Self::Ended => "ended",
            Self::Error => "error",
            Self::PipChanged => "pip_changed",
        }
    }

    #[inline]
    pub const fn badge_label(self) -> &'static str {
        match self {
            Self::Ready => "READY",
            Self::StateChanged => "STATE",
            Self::Progress => "PROGRESS",
            Self::Ended => "ENDED",
            Self::Error => "ERROR",
            Self::PipChanged => "PIP",
        }
    }
}

/// One playback lifecycle/progress/error entry in [`VideoDevToolsRecorder`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VideoLogEntry {
    pub seq: u64,
    pub session_id: VideoSessionId,
    pub kind: VideoEventKind,
    pub detail: String,
}

/// Live control-plane playback telemetry for a single video session.
#[derive(Debug, Clone, PartialEq)]
pub struct VideoSessionTelemetry {
    pub session_id: VideoSessionId,
    pub source_uri: String,
    pub snapshot: VideoPlaybackSnapshot,
    pub last_error: Option<String>,
}

/// Merged inspection entry for one live [`crate::VideoPlayer`] table row in `NodeStore`.
#[derive(Debug, Clone, PartialEq)]
pub struct VideoPlayerInspectEntry {
    pub node_id: NodeId,
    pub session_id: VideoSessionId,
    pub source_uri: String,
    pub poster_uri: String,
    pub fit: VideoResizeMode,
    pub controls: bool,
    pub sampling: ImageSampling,
    pub playback: Option<VideoPlaybackSnapshot>,
    pub last_error: Option<String>,
}

#[derive(Debug)]
struct RecorderInner {
    capacity: usize,
    next_seq: u64,
    revision: u64,
    sessions: BTreeMap<u32, VideoSessionTelemetry>,
    log: VecDeque<VideoLogEntry>,
}

impl nativeview_abi::RevDequeState for RecorderInner {
    type Entry = VideoLogEntry;
    fn deque_and_rev_mut(&mut self) -> (&mut VecDeque<VideoLogEntry>, &mut u64) {
        (&mut self.log, &mut self.revision)
    }
}

/// Optional thread-safe telemetry recorder for video playback sessions and events.
#[derive(Debug, Clone)]
pub struct VideoDevToolsRecorder {
    inner: Arc<Mutex<RecorderInner>>,
}

impl Default for VideoDevToolsRecorder {
    fn default() -> Self {
        Self::new()
    }
}

impl VideoDevToolsRecorder {
    /// Creates a recorder with [`DEFAULT_VIDEO_LOG_CAPACITY`].
    #[must_use]
    pub fn new() -> Self {
        Self::with_capacity(DEFAULT_VIDEO_LOG_CAPACITY)
    }

    /// Creates a recorder retaining at most `capacity` (clamped to `>= 1`) log entries.
    #[must_use]
    pub fn with_capacity(capacity: usize) -> Self {
        let cap = capacity.max(1);
        Self {
            inner: Arc::new(Mutex::new(RecorderInner {
                capacity: cap,
                next_seq: 1,
                revision: 1,
                sessions: BTreeMap::new(),
                log: VecDeque::with_capacity(cap.min(64)),
            })),
        }
    }

    /// Upserts playback telemetry for `session_id`.
    pub fn update_session(
        &self,
        session_id: u32,
        source_uri: impl Into<String>,
        snapshot: VideoPlaybackSnapshot,
    ) {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let src = source_uri.into();
        guard
            .sessions
            .entry(session_id)
            .and_modify(|s| {
                if !src.is_empty() {
                    s.source_uri = src.clone();
                }
                s.snapshot = snapshot;
                if snapshot.state != VideoPlaybackState::Failed {
                    s.last_error = None;
                }
            })
            .or_insert_with(|| VideoSessionTelemetry {
                session_id: VideoSessionId(session_id),
                source_uri: src,
                snapshot,
                last_error: None,
            });
        guard.revision = guard.revision.wrapping_add(1);
    }

    /// Pulls live session metadata and playback snapshot from [`MemoryVideo`].
    pub fn sync_from_memory(&self, backend: &MemoryVideo, session_id: u32) -> bool {
        let Some(info) = backend.session_info(session_id) else {
            return false;
        };
        self.update_session(session_id, info.source_uri, info.snapshot);
        true
    }

    /// Removes telemetry for a closed `session_id`.
    pub fn remove_session(&self, session_id: u32) {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if guard.sessions.remove(&session_id).is_some() {
            guard.revision = guard.revision.wrapping_add(1);
        }
    }

    /// Records a [`VideoEvent`], updating matching session telemetry and appending to the log.
    pub fn record_event(&self, event: &VideoEvent) -> u64 {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let seq = guard.next_seq;
        guard.next_seq = guard.next_seq.wrapping_add(1).max(1);

        let (session_id, kind, detail) = match event {
            VideoEvent::Ready {
                session_id,
                duration_ms,
                width,
                height,
            } => {
                if let Some(s) = guard.sessions.get_mut(session_id) {
                    s.snapshot.duration_ms = *duration_ms;
                    s.snapshot.video_width = *width;
                    s.snapshot.video_height = *height;
                }
                (
                    *session_id,
                    VideoEventKind::Ready,
                    format!("{width}x{height} · duration={duration_ms}ms"),
                )
            }
            VideoEvent::StateChanged { session_id, state } => {
                if let Some(s) = guard.sessions.get_mut(session_id) {
                    s.snapshot.state = *state;
                }
                (
                    *session_id,
                    VideoEventKind::StateChanged,
                    format!("state={}", playback_state_str(*state)),
                )
            }
            VideoEvent::Progress {
                session_id,
                position_ms,
                duration_ms,
                buffered_ms,
            } => {
                if let Some(s) = guard.sessions.get_mut(session_id) {
                    s.snapshot.position_ms = *position_ms;
                    s.snapshot.duration_ms = *duration_ms;
                    s.snapshot.buffered_ms = *buffered_ms;
                }
                (
                    *session_id,
                    VideoEventKind::Progress,
                    format!("pos={position_ms}ms / {duration_ms}ms (buf={buffered_ms}ms)"),
                )
            }
            VideoEvent::Ended { session_id } => {
                if let Some(s) = guard.sessions.get_mut(session_id) {
                    s.snapshot.state = VideoPlaybackState::Ended;
                }
                (*session_id, VideoEventKind::Ended, "playback ended".to_owned())
            }
            VideoEvent::Error {
                session_id,
                code,
                message,
            } => {
                if let Some(s) = guard.sessions.get_mut(session_id) {
                    s.snapshot.state = VideoPlaybackState::Failed;
                    s.last_error = Some(format!("[{code}] {message}"));
                }
                (
                    *session_id,
                    VideoEventKind::Error,
                    format!("code={code}: {message}"),
                )
            }
            VideoEvent::PipChanged {
                session_id,
                active,
                rejected,
                request_gen,
            } => (
                *session_id,
                VideoEventKind::PipChanged,
                format!("pip active={active} rejected={rejected} gen={request_gen}"),
            ),
        };

        if guard.log.len() == guard.capacity {
            guard.log.pop_front();
        }
        guard.log.push_back(VideoLogEntry {
            seq,
            session_id: VideoSessionId(session_id),
            kind,
            detail,
        });
        guard.revision = guard.revision.wrapping_add(1);
        seq
    }

    /// Returns telemetry for `session_id`, if tracked.
    pub fn session(&self, session_id: u32) -> Option<VideoSessionTelemetry> {
        nativeview_abi::lock_unpoison(&self.inner).sessions.get(&session_id).cloned()
    }

    /// Returns all tracked sessions in `session_id` order.
    pub fn sessions(&self) -> Vec<VideoSessionTelemetry> {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .sessions
            .values()
            .cloned()
            .collect()
    }

    /// Returns all retained log entries in oldest-to-newest order.
    pub fn log(&self) -> Vec<VideoLogEntry> {
        nativeview_abi::clone_deque_entries(&nativeview_abi::lock_unpoison(&self.inner).log)
    }

    /// Clears the playback event log while preserving active session snapshots.
    pub fn clear_log(&self) {
        nativeview_abi::clear_rev_mutex(&self.inner);
    }

    /// Monotonic revision bumped on recorder mutations.
    pub fn revision(&self) -> u64 {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .revision
    }
}

pub(super) fn playback_state_str(state: VideoPlaybackState) -> &'static str {
    match state {
        VideoPlaybackState::Idle => "idle",
        VideoPlaybackState::Loading => "loading",
        VideoPlaybackState::Ready => "ready",
        VideoPlaybackState::Playing => "playing",
        VideoPlaybackState::Paused => "paused",
        VideoPlaybackState::Buffering => "buffering",
        VideoPlaybackState::Ended => "ended",
        VideoPlaybackState::Failed => "failed",
    }
}

pub(super) fn sampling_str(sampling: ImageSampling) -> &'static str {
    match sampling {
        ImageSampling::Auto => "auto",
        ImageSampling::Linear => "linear",
        ImageSampling::Nearest => "nearest",
        ImageSampling::High => "high",
    }
}
