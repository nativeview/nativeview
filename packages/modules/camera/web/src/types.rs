//! Shared types, error mapping, device/format parsing, and thread-safe state for `nve-camera-web`.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use nve_abi::{NveDirectEventSink, NveModStatus, SurfaceToken};
use nve_camera::{
    CameraDeviceInfo, CameraFormatInfo, CameraLensKind, CameraPermissionState,
    CameraPixelFormatKind, CameraPosition, CameraSessionState, CameraStabilizationMode,
    CapturedPhoto, FrameBackpressureGate, RecordedVideo,
};

pub(crate) type AsyncPermDone = Box<dyn FnOnce(Result<CameraPermissionState, NveModStatus>) + Send>;
pub(crate) type AsyncOpenDone = Box<dyn FnOnce(Result<u32, NveModStatus>) + Send>;
pub(crate) type AsyncUnitDone = Box<dyn FnOnce(Result<(), NveModStatus>) + Send>;
pub(crate) type AsyncPhotoDone = Box<dyn FnOnce(Result<CapturedPhoto, NveModStatus>) + Send>;
pub(crate) type AsyncVideoDone = Box<dyn FnOnce(Result<RecordedVideo, NveModStatus>) + Send>;

#[cfg(target_arch = "wasm32")]
pub(crate) enum PendingCameraCallback {
    Permission(AsyncPermDone),
    OpenSession(AsyncOpenDone),
    ConfigureSession(AsyncUnitDone),
    TakePhoto(AsyncPhotoDone),
    StopRecording(AsyncVideoDone),
}

#[cfg(target_arch = "wasm32")]
impl PendingCameraCallback {
    pub(crate) fn cancel(self) {
        match self {
            Self::Permission(cb) => cb(Err(NveModStatus::Cancelled)),
            Self::OpenSession(cb) => cb(Err(NveModStatus::Cancelled)),
            Self::ConfigureSession(cb) => cb(Err(NveModStatus::Cancelled)),
            Self::TakePhoto(cb) => cb(Err(NveModStatus::Cancelled)),
            Self::StopRecording(cb) => cb(Err(NveModStatus::Cancelled)),
        }
    }
}

/// Snapshot of live Rust & JS camera slab counts (for leak regression verification).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CameraSlabCounts {
    pub pending_ops: usize,
    pub session_listeners: usize,
    pub recording_progress: usize,
    pub watchers: usize,
    pub js_pending_ops: usize,
    pub js_sessions: usize,
    pub js_previews: usize,
    pub js_watchers: usize,
    pub js_blob_urls: usize,
}

/// Observable frame-pipeline telemetry for a live browser camera session.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CameraFrameStats {
    pub frame_seq: u64,
    pub dropped_frames: u64,
    pub width: u32,
    pub height: u32,
    pub last_timestamp_ns: u64,
}

/// Synchronized metadata snapshot for an open browser camera session.
#[derive(Debug, Clone)]
pub struct WebSessionMeta {
    pub session_id: u32,
    pub owner_surface: SurfaceToken,
    pub device_id: String,
    pub position: CameraPosition,
    pub width: u32,
    pub height: u32,
    pub fps: f32,
    pub is_front: bool,
    pub has_torch: bool,
    pub min_zoom: f32,
    pub max_zoom: f32,
    pub min_ev: f32,
    pub max_ev: f32,
    pub active: bool,
    pub state: CameraSessionState,
    pub enable_frame_processor: bool,
}

/// Optional callback notified whenever the frame pipeline processes a live frame tick.
pub type FrameStatsObserver = Arc<dyn Fn(CameraFrameStats) + Send + Sync>;

#[derive(Default)]
struct SessionFramePipeline {
    gate: FrameBackpressureGate,
    stats: CameraFrameStats,
    observer: Option<FrameStatsObserver>,
}

pub(crate) struct WebCameraShared {
    pub(crate) devices: Mutex<Vec<CameraDeviceInfo>>,
    pub(crate) sessions: Mutex<BTreeMap<u32, WebSessionMeta>>,
    frames: Mutex<BTreeMap<u32, SessionFramePipeline>>,
    pub(crate) sink: Mutex<Option<NveDirectEventSink>>,
}

impl WebCameraShared {
    pub(crate) fn new() -> Self {
        Self {
            devices: Mutex::new(Vec::new()),
            sessions: Mutex::new(BTreeMap::new()),
            frames: Mutex::new(BTreeMap::new()),
            sink: Mutex::new(None),
        }
    }

    pub(crate) fn event_sink(&self) -> Option<NveDirectEventSink> {
        *self.sink.lock().unwrap_or_else(|e| e.into_inner())
    }

    #[inline]
    pub(crate) fn owns_session(&self, session_id: u32) -> bool {
        self.sessions
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains_key(&session_id)
    }

    #[cfg(target_arch = "wasm32")]
    #[inline]
    pub(crate) fn session_owner(&self, session_id: u32) -> SurfaceToken {
        self.sessions
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&session_id)
            .map_or(SurfaceToken::NULL, |s| s.owner_surface)
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn update_devices(&self, devices: Vec<CameraDeviceInfo>) {
        *self.devices.lock().unwrap_or_else(|e| e.into_inner()) = devices;
    }

    pub(crate) fn upsert_session(&self, meta: WebSessionMeta) {
        let sid = meta.session_id;
        self.sessions
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(sid, meta);
        self.frames
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entry(sid)
            .or_default();
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn mark_session_state(&self, session_id: u32, state: CameraSessionState) {
        if let Some(s) = self
            .sessions
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get_mut(&session_id)
        {
            s.state = state;
            s.active = state == CameraSessionState::Active;
        }
    }

    pub(crate) fn remove_session(&self, session_id: u32) -> Option<WebSessionMeta> {
        self.frames
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&session_id);
        self.sessions
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&session_id)
    }

    pub(crate) fn set_frame_observer(
        &self,
        session_id: u32,
        observer: Option<FrameStatsObserver>,
    ) {
        self.frames
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entry(session_id)
            .or_default()
            .observer = observer;
    }

    pub(crate) fn frame_stats(&self, session_id: u32) -> CameraFrameStats {
        self.frames
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&session_id)
            .map_or_default(|p| p.stats)
    }

    pub(crate) fn on_live_frame_tick(&self, session_id: u32, w: u32, h: u32, timestamp_ns: u64) {
        let notify = {
            let mut guard = self.frames.lock().unwrap_or_else(|e| e.into_inner());
            let pipe = guard.entry(session_id).or_default();
            if let Some(_permit) = pipe.gate.try_acquire() {
                pipe.stats.frame_seq = pipe.stats.frame_seq.saturating_add(1);
                pipe.stats.width = w;
                pipe.stats.height = h;
                pipe.stats.last_timestamp_ns = timestamp_ns;
                pipe.stats.dropped_frames = pipe.gate.dropped_frames();
                pipe.observer.clone().map(|obs| (obs, pipe.stats))
            } else {
                pipe.stats.dropped_frames = pipe.gate.dropped_frames();
                None
            }
        };
        if let Some((obs, stats)) = notify {
            obs(stats);
        }
    }
}

/// Maps a browser `DOMException.name` from `MediaDevices` / `ImageCapture` / `MediaRecorder`
/// into [`NveModStatus`].
#[inline]
pub fn map_web_camera_error_name(name: &str) -> NveModStatus {
    if name.eq_ignore_ascii_case("NotAllowedError")
        || name.eq_ignore_ascii_case("SecurityError")
        || name.eq_ignore_ascii_case("PermissionDeniedError")
    {
        NveModStatus::PermissionDenied
    } else if name.eq_ignore_ascii_case("NotFoundError")
        || name.eq_ignore_ascii_case("DevicesNotFoundError")
    {
        NveModStatus::NotFound
    } else if name.eq_ignore_ascii_case("OverconstrainedError")
        || name.eq_ignore_ascii_case("TypeError")
    {
        NveModStatus::InvalidArg
    } else if name.eq_ignore_ascii_case("NotSupportedError") {
        NveModStatus::Unsupported
    } else if name.eq_ignore_ascii_case("AbortError") {
        NveModStatus::Cancelled
    } else {
        NveModStatus::IoError
    }
}

/// Parses tab/newline-encoded `enumerateDevices()` videoinput rows into [`CameraDeviceInfo`]s.
pub fn parse_enumerated_devices(encoded: &str) -> Vec<CameraDeviceInfo> {
    let mut out = Vec::new();
    for line in encoded.lines() {
        if line.is_empty() {
            continue;
        }
        let mut parts = line.split('\t');
        let id = parts.next().unwrap_or("").trim();
        let name = parts.next().unwrap_or("").trim();
        let hint: u8 = parts.next().and_then(|s| s.parse().ok()).unwrap_or(3);
        if id.is_empty() {
            continue;
        }
        let position = CameraPosition::from_u8(hint).unwrap_or(CameraPosition::Unknown);
        out.push(CameraDeviceInfo {
            id: id.to_owned(),
            name: if name.is_empty() {
                id.to_owned()
            } else {
                name.to_owned()
            },
            position,
            lens_kind: if position == CameraPosition::External {
                CameraLensKind::External
            } else {
                CameraLensKind::Wide
            },
            has_flash: false,
            has_torch: false,
            is_multi_cam: false,
            min_zoom: 1.0,
            max_zoom: 1.0,
            neutral_zoom: 1.0,
            min_exposure_bias: 0.0,
            max_exposure_bias: 0.0,
            sensor_orientation_deg: 0,
        });
    }
    out
}

/// Standard browser format presets derived from active session capabilities or webcam defaults.
pub fn default_browser_formats(active_meta: Option<&WebSessionMeta>) -> Vec<CameraFormatInfo> {
    let mut formats = Vec::with_capacity(4);
    let mk = |format_id, w, h, max_fps| CameraFormatInfo {
        format_id,
        photo_width: w,
        photo_height: h,
        video_width: w,
        video_height: h,
        min_fps: 15.0,
        max_fps,
        supports_video_hdr: false,
        supports_photo_hdr: false,
        supports_low_light_boost: false,
        pixel_format: CameraPixelFormatKind::Rgba8,
        supported_stabilization: vec![CameraStabilizationMode::Off],
    };
    if let Some(m) = active_meta {
        formats.push(mk(1, m.width, m.height, m.fps.max(30.0)));
    }
    for (id, w, h) in [(10, 1920, 1080), (11, 1280, 720), (12, 640, 480)] {
        if active_meta.is_some_and(|m| m.width == w && m.height == h) {
            continue;
        }
        formats.push(mk(id, w, h, 30.0));
    }
    formats
}
