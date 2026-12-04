//! Shared types, error mapping, device/format parsing, and thread-safe state for `nativeview-camera-web`.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use nativeview_abi::{NvDirectEventSink, NvModStatus, ReprEnum, SurfaceToken};
use nativeview_camera::{
    emit_camera_interrupted, emit_camera_session_state_changed, CameraConstraintKind,
    CameraDeviceInfo, CameraDimensions, CameraFormatInfo, CameraInterruptionReason,
    CameraLensKind, CameraPermissionState, CameraPixelFormatKind, CameraPosition,
    CameraSessionConfig, CameraSessionState, CameraStabilizationMode, CapturedPhoto,
    FrameBackpressureGate, RecordedVideo,
};

/// Filter selecting pending browser camera operations to cancel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CancelFilter {
    Instance(u64),
    InstanceToken(u64, u64),
    InstanceSession(u64, u32),
    InstanceSurface(u64, SurfaceToken),
}

impl CancelFilter {
    #[inline]
    pub fn matches(
        self,
        instance_id: u64,
        token: u64,
        session_id: u32,
        owner_surface: SurfaceToken,
    ) -> bool {
        match self {
            Self::Instance(inst) => instance_id == inst,
            Self::InstanceToken(inst, wanted) => instance_id == inst && token == wanted,
            Self::InstanceSession(inst, sid) => instance_id == inst && session_id == sid,
            Self::InstanceSurface(inst, surf) => {
                let target = surf.canonicalize();
                !target.is_null() && instance_id == inst && owner_surface.canonicalize() == target
            }
        }
    }
}

pub(crate) type AsyncPermDone = Box<dyn FnOnce(Result<CameraPermissionState, NvModStatus>) + Send>;
pub(crate) type AsyncOpenDone = Box<dyn FnOnce(Result<u32, NvModStatus>) + Send>;
pub(crate) type AsyncUnitDone = Box<dyn FnOnce(Result<(), NvModStatus>) + Send>;
pub(crate) type AsyncPhotoDone = Box<dyn FnOnce(Result<CapturedPhoto, NvModStatus>) + Send>;
pub(crate) type AsyncVideoDone = Box<dyn FnOnce(Result<RecordedVideo, NvModStatus>) + Send>;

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
            Self::Permission(cb) => cb(Err(NvModStatus::Cancelled)),
            Self::OpenSession(cb) => cb(Err(NvModStatus::Cancelled)),
            Self::ConfigureSession(cb) => cb(Err(NvModStatus::Cancelled)),
            Self::TakePhoto(cb) => cb(Err(NvModStatus::Cancelled)),
            Self::StopRecording(cb) => cb(Err(NvModStatus::Cancelled)),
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
    pub(crate) sink: Mutex<Option<NvDirectEventSink>>,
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

    pub(crate) fn event_sink(&self) -> Option<NvDirectEventSink> {
        *self.sink.lock().unwrap_or_else(|e| e.into_inner())
    }

    #[inline]
    pub(crate) fn owns_session(&self, session_id: u32) -> bool {
        self.sessions
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains_key(&session_id)
    }

    #[inline]
    pub(crate) fn owns_session_for_surface(
        &self,
        surface: SurfaceToken,
        session_id: u32,
    ) -> bool {
        let caller = surface.canonicalize();
        self.sessions
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&session_id)
            .is_some_and(|meta| {
                let owner = meta.owner_surface.canonicalize();
                caller.is_null() || owner.is_null() || caller == owner
            })
    }

    #[cfg(target_arch = "wasm32")]
    #[inline]
    pub(crate) fn session_owner(&self, session_id: u32) -> Option<SurfaceToken> {
        self.sessions
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&session_id)
            .map(|s| s.owner_surface.canonicalize())
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn update_devices(&self, devices: Vec<CameraDeviceInfo>) {
        *self.devices.lock().unwrap_or_else(|e| e.into_inner()) = devices;
    }

    pub(crate) fn upsert_session(&self, mut meta: WebSessionMeta) {
        meta.owner_surface = meta.owner_surface.canonicalize();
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

    pub(crate) fn mark_session_state(
        &self,
        session_id: u32,
        state: CameraSessionState,
    ) -> Option<SurfaceToken> {
        let mut guard = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
        let s = guard.get_mut(&session_id)?;
        s.state = state;
        s.active = state == CameraSessionState::Active;
        Some(s.owner_surface)
    }

    pub(crate) fn on_interrupted_event(&self, session_id: u32, reason: u32) {
        let Some(owner) = self
            .mark_session_state(session_id, CameraSessionState::Interrupted)
            .filter(|t| !t.is_null())
        else {
            return;
        };
        if let Some(sink) = self.event_sink() {
            let r = u8::try_from(reason)
                .ok()
                .and_then(CameraInterruptionReason::try_from_u8)
                .unwrap_or(CameraInterruptionReason::Unknown);
            let _ = emit_camera_interrupted(sink, owner, session_id, r);
            let _ = emit_camera_session_state_changed(
                sink,
                owner,
                session_id,
                CameraSessionState::Interrupted,
            );
        }
    }

    pub(crate) fn on_track_event(&self, session_id: u32, kind: u32) {
        #[repr(u8)]
        #[derive(Debug, Clone, Copy, PartialEq, Eq, ReprEnum)]
        enum WebTrackEvent {
            Ended = 1,
            Muted = 2,
            Unmuted = 3,
        }
        let Some(ev) = u8::try_from(kind).ok().and_then(WebTrackEvent::try_from_u8) else {
            return;
        };
        let next_state = match ev {
            WebTrackEvent::Ended | WebTrackEvent::Muted => CameraSessionState::Interrupted,
            WebTrackEvent::Unmuted => CameraSessionState::Active,
        };
        let Some(owner) = self
            .mark_session_state(session_id, next_state)
            .filter(|t| !t.is_null())
        else {
            return;
        };
        let Some(sink) = self.event_sink() else {
            return;
        };
        match ev {
            WebTrackEvent::Ended => {
                let _ = emit_camera_interrupted(
                    sink,
                    owner,
                    session_id,
                    CameraInterruptionReason::DeviceDisconnected,
                );
                let _ = emit_camera_session_state_changed(
                    sink,
                    owner,
                    session_id,
                    CameraSessionState::Interrupted,
                );
            }
            WebTrackEvent::Muted => {
                let _ = emit_camera_interrupted(
                    sink,
                    owner,
                    session_id,
                    CameraInterruptionReason::InUseByAnotherClient,
                );
            }
            WebTrackEvent::Unmuted => {
                let _ = emit_camera_session_state_changed(
                    sink,
                    owner,
                    session_id,
                    CameraSessionState::Active,
                );
            }
        }
    }

    pub(crate) fn emit_session_closed_if_owned(
        &self,
        session_id: u32,
        owner: Option<SurfaceToken>,
    ) {
        let Some(owner) = owner.map(SurfaceToken::canonicalize).filter(|t| !t.is_null()) else {
            return;
        };
        if let Some(sink) = self.event_sink() {
            let _ = emit_camera_session_state_changed(
                sink,
                owner,
                session_id,
                CameraSessionState::Closed,
            );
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

    pub(crate) fn remove_session_for_surface(
        &self,
        surface: SurfaceToken,
        session_id: u32,
    ) -> Option<WebSessionMeta> {
        let caller = surface.canonicalize();
        let removed = {
            let mut guard = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
            let allowed = guard.get(&session_id).is_some_and(|meta| {
                let owner = meta.owner_surface.canonicalize();
                caller.is_null() || owner.is_null() || caller == owner
            });
            if !allowed {
                return None;
            }
            guard.remove(&session_id)
        };
        if removed.is_some() {
            self.frames
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&session_id);
        }
        removed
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
/// into [`NvModStatus`].
#[inline]
pub fn map_web_camera_error_name(name: &str) -> NvModStatus {
    if name.eq_ignore_ascii_case("NotAllowedError")
        || name.eq_ignore_ascii_case("SecurityError")
        || name.eq_ignore_ascii_case("PermissionDeniedError")
    {
        NvModStatus::PermissionDenied
    } else if name.eq_ignore_ascii_case("NotFoundError")
        || name.eq_ignore_ascii_case("DevicesNotFoundError")
    {
        NvModStatus::NotFound
    } else if name.eq_ignore_ascii_case("OverconstrainedError")
        || name.eq_ignore_ascii_case("TypeError")
    {
        NvModStatus::InvalidArg
    } else if name.eq_ignore_ascii_case("NotSupportedError") {
        NvModStatus::Unsupported
    } else if name.eq_ignore_ascii_case("AbortError") {
        NvModStatus::Cancelled
    } else {
        NvModStatus::IoError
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
        let position = CameraPosition::try_from_u8(hint).unwrap_or(CameraPosition::Unknown);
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
            min_iso: 0.0,
            max_iso: 0.0,
            min_exposure_duration_ns: 0,
            max_exposure_duration_ns: 0,
            supports_manual_3a: false,
            supports_wb_gains: false,
            supports_raw: false,
            virtual_switch_over_zoom_factors: Vec::new(),
        });
    }
    out
}

/// Resolved video stream & still-photo dimension targets for browser `getUserMedia` / `ImageCapture`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WebSessionTargets {
    pub video_w: u32,
    pub video_h: u32,
    pub fps: f32,
    pub max_photo_w: u32,
    pub max_photo_h: u32,
}

/// Validates cross-platform session configuration invariants before opening or reconfiguring a session.
pub fn validate_web_session_config(config: &CameraSessionConfig) -> Result<(), NvModStatus> {
    if let Some(dims) = config.max_photo_dimensions
        && (dims.width == 0 || dims.height == 0)
    {
        return Err(NvModStatus::InvalidArg);
    }
    Ok(())
}

/// Standard browser format presets with stable IDs (`10` = 1080p, `11` = 720p, `12` = 480p),
/// optionally augmented with ID `1` when an active session negotiated a non-preset resolution.
pub fn default_browser_formats(active_meta: Option<&WebSessionMeta>) -> Vec<CameraFormatInfo> {
    let mut formats = Vec::with_capacity(4);
    let mk = |format_id, w, h, max_fps| CameraFormatInfo {
        format_id,
        photo_width: w,
        photo_height: h,
        supported_photo_dimensions: vec![CameraDimensions { width: w, height: h }],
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
    const PRESETS: [(u32, u32, u32); 3] = [(10, 1920, 1080), (11, 1280, 720), (12, 640, 480)];
    if let Some(m) = active_meta
        && m.width > 0
        && m.height > 0
        && !PRESETS.iter().any(|&(_, w, h)| m.width == w && m.height == h)
    {
        formats.push(mk(1, m.width, m.height, m.fps.max(30.0)));
    }
    for (id, w, h) in PRESETS {
        let max_fps = active_meta
            .filter(|m| m.width == w && m.height == h)
            .map_or(30.0, |m| m.fps.max(30.0));
        formats.push(mk(id, w, h, max_fps));
    }
    formats
}

/// Resolves browser `getUserMedia` ideal dimensions/FPS and `ImageCapture` still targets from
/// `format_id`, `constraints`, and `max_photo_dimensions`. Returns `Err(NvModStatus::NotFound)`
/// when an explicit `format_id` does not exist in `default_browser_formats(active_meta)`.
pub fn resolve_web_session_targets(
    config: &CameraSessionConfig,
    active_meta: Option<&WebSessionMeta>,
) -> Result<WebSessionTargets, NvModStatus> {
    validate_web_session_config(config)?;
    let mut video_w = 0u32;
    let mut video_h = 0u32;
    let mut photo_w = 0u32;
    let mut photo_h = 0u32;
    let mut fps = if config.target_fps.is_finite() && config.target_fps > 0.0 {
        config.target_fps
    } else {
        0.0
    };

    if let Some(fid) = config.format_id {
        let fmts = default_browser_formats(active_meta);
        let Some(matched) = fmts.into_iter().find(|f| f.format_id == fid) else {
            return Err(NvModStatus::NotFound);
        };
        video_w = matched.video_width;
        video_h = matched.video_height;
        if fps == 0.0 {
            fps = matched.max_fps;
        }
    } else {
        for c in &config.constraints {
            match c.kind {
                CameraConstraintKind::VideoResolution
                    if video_w == 0 && c.target_width > 0 && c.target_height > 0 =>
                {
                    video_w = c.target_width;
                    video_h = c.target_height;
                }
                CameraConstraintKind::PhotoResolution
                    if photo_w == 0 && c.target_width > 0 && c.target_height > 0 =>
                {
                    photo_w = c.target_width;
                    photo_h = c.target_height;
                }
                CameraConstraintKind::Fps
                    if fps == 0.0 && c.target_fps.is_finite() && c.target_fps > 0.0 =>
                {
                    fps = c.target_fps;
                }
                _ => {}
            }
        }
    }

    let (max_photo_w, max_photo_h) = if let Some(d) = config.max_photo_dimensions {
        (d.width, d.height)
    } else {
        (photo_w, photo_h)
    };

    if video_w == 0 || video_h == 0 {
        if photo_w > 0 && photo_h > 0 {
            video_w = photo_w;
            video_h = photo_h;
        } else if let Some(d) = config.max_photo_dimensions {
            video_w = d.width;
            video_h = d.height;
        } else {
            video_w = 1920;
            video_h = 1080;
        }
    }

    Ok(WebSessionTargets {
        video_w,
        video_h,
        fps,
        max_photo_w,
        max_photo_h,
    })
}
