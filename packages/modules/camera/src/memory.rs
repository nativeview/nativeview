//! Deterministic in-memory camera control-plane backend for unit tests, SSR, and headless hosts.

use std::collections::BTreeMap;
use std::sync::Mutex;

use nve_abi::{NveDirectEventSink, SurfaceToken};
use nve_host_services::ServiceError;

use crate::generated::{
    emit_camera_session_state_changed, CameraCapabilities, CameraDeviceInfo, CameraFormatInfo,
    CameraLensKind, CameraPermissionState, CameraPixelFormatKind, CameraPosition,
    CameraSessionConfig, CameraSessionState, CameraStabilizationMode, CameraTorchMode,
    CapturedPhoto, PhotoCaptureOptions, RecordedVideo, RecordingOptions,
};
use crate::negotiate::{
    clamp_exposure_bias, clamp_fps, clamp_zoom, negotiate_format, select_device,
};
use crate::CameraBackend;

#[derive(Debug, Clone)]
pub struct MemorySessionSnapshot {
    pub session_id: u32,
    pub owner_surface: SurfaceToken,
    pub device_id: String,
    pub format_id: u32,
    pub state: CameraSessionState,
    pub active: bool,
    pub zoom: f32,
    pub torch: CameraTorchMode,
    pub exposure_bias: f32,
    pub last_focus_point: Option<(f32, f32)>,
    pub recording_path: Option<String>,
    pub recording_paused: bool,
    pub recording_audio: bool,
    pub effective_fps: f32,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug)]
struct MemoryCameraState {
    capabilities: CameraCapabilities,
    permission: CameraPermissionState,
    audio_permission: CameraPermissionState,
    devices: Vec<CameraDeviceInfo>,
    formats: BTreeMap<String, Vec<CameraFormatInfo>>,
    sessions: BTreeMap<u32, MemorySessionSnapshot>,
    event_sink: Option<NveDirectEventSink>,
    next_session_id: u32,
    photo_seq: u64,
}

/// Deterministic in-memory [`CameraBackend`] with realistic virtual Back/Front devices & formats.
#[derive(Debug)]
pub struct MemoryCameraBackend {
    state: Mutex<MemoryCameraState>,
}

impl Default for MemoryCameraBackend {
    fn default() -> Self {
        Self::new()
    }
}

fn default_devices_and_formats() -> (Vec<CameraDeviceInfo>, BTreeMap<String, Vec<CameraFormatInfo>>)
{
    let devices = vec![
        CameraDeviceInfo {
            id: "mem-back-wide".into(),
            name: "Memory Back Wide".into(),
            position: CameraPosition::Back,
            lens_kind: CameraLensKind::Wide,
            has_flash: true,
            has_torch: true,
            is_multi_cam: false,
            min_zoom: 0.5,
            max_zoom: 10.0,
            neutral_zoom: 1.0,
            min_exposure_bias: -4.0,
            max_exposure_bias: 4.0,
            sensor_orientation_deg: 90,
        },
        CameraDeviceInfo {
            id: "mem-front-truedepth".into(),
            name: "Memory Front TrueDepth".into(),
            position: CameraPosition::Front,
            lens_kind: CameraLensKind::TrueDepth,
            has_flash: false,
            has_torch: false,
            is_multi_cam: false,
            min_zoom: 1.0,
            max_zoom: 3.0,
            neutral_zoom: 1.0,
            min_exposure_bias: -2.0,
            max_exposure_bias: 2.0,
            sensor_orientation_deg: 270,
        },
    ];
    let mut formats = BTreeMap::new();
    formats.insert(
        "mem-back-wide".into(),
        vec![
            CameraFormatInfo {
                format_id: 1,
                photo_width: 4032,
                photo_height: 3024,
                video_width: 1920,
                video_height: 1080,
                min_fps: 15.0,
                max_fps: 60.0,
                supports_video_hdr: true,
                supports_photo_hdr: true,
                supports_low_light_boost: true,
                pixel_format: CameraPixelFormatKind::Nv12,
                supported_stabilization: vec![
                    CameraStabilizationMode::Off,
                    CameraStabilizationMode::Standard,
                    CameraStabilizationMode::Cinematic,
                ],
            },
            CameraFormatInfo {
                format_id: 2,
                photo_width: 4032,
                photo_height: 3024,
                video_width: 3840,
                video_height: 2160,
                min_fps: 24.0,
                max_fps: 60.0,
                supports_video_hdr: true,
                supports_photo_hdr: true,
                supports_low_light_boost: false,
                pixel_format: CameraPixelFormatKind::P010,
                supported_stabilization: vec![
                    CameraStabilizationMode::Off,
                    CameraStabilizationMode::Standard,
                ],
            },
        ],
    );
    formats.insert(
        "mem-front-truedepth".into(),
        vec![CameraFormatInfo {
            format_id: 10,
            photo_width: 3088,
            photo_height: 2316,
            video_width: 1920,
            video_height: 1080,
            min_fps: 15.0,
            max_fps: 60.0,
            supports_video_hdr: false,
            supports_photo_hdr: true,
            supports_low_light_boost: false,
            pixel_format: CameraPixelFormatKind::Nv12,
            supported_stabilization: vec![
                CameraStabilizationMode::Off,
                CameraStabilizationMode::Standard,
            ],
        }],
    );
    (devices, formats)
}

impl MemoryCameraBackend {
    pub fn new() -> Self {
        let (devices, formats) = default_devices_and_formats();
        Self {
            state: Mutex::new(MemoryCameraState {
                capabilities: CameraCapabilities {
                    has_camera: true,
                    supports_photo: true,
                    supports_video_recording: true,
                    supports_torch: true,
                    supports_multi_cam: false,
                    supports_hdr: true,
                    supports_raw: false,
                    max_concurrent_sessions: 2,
                },
                permission: CameraPermissionState::Granted,
                audio_permission: CameraPermissionState::Granted,
                devices,
                formats,
                sessions: BTreeMap::new(),
                event_sink: None,
                next_session_id: 1,
                photo_seq: 0,
            }),
        }
    }

    pub fn set_event_sink(&self, sink: Option<NveDirectEventSink>) {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).event_sink = sink;
    }

    pub fn set_permission(
        &self,
        camera: CameraPermissionState,
        audio: CameraPermissionState,
    ) {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        st.permission = camera;
        st.audio_permission = audio;
    }

    pub fn session(&self, session_id: u32) -> Option<MemorySessionSnapshot> {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .sessions
            .get(&session_id)
            .cloned()
    }

    pub fn session_count(&self) -> usize {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .sessions
            .len()
    }

    fn resolve_session_snapshot(
        st: &MemoryCameraState,
        session_id: u32,
        owner_surface: SurfaceToken,
        config: &CameraSessionConfig,
        preserved_exposure_bias: f32,
    ) -> Result<MemorySessionSnapshot, ServiceError> {
        let dev_idx = select_device(&st.devices, &config.device_id, config.position, config.lens_kind)
            .ok_or(ServiceError::NotFound)?;
        let dev = &st.devices[dev_idx];
        let fmts = st
            .formats
            .get(&dev.id)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let (chosen_fmt, negotiated_fps) = if let Some(fid) = config.format_id {
            let f = fmts
                .iter()
                .find(|f| f.format_id == fid)
                .ok_or(ServiceError::NotFound)?;
            (Some(f), None)
        } else {
            let neg = negotiate_format(fmts, &config.constraints);
            (
                neg.format_index.and_then(|i| fmts.get(i)),
                Some(neg.effective_fps),
            )
        };
        let (format_id, width, height, effective_fps) = match chosen_fmt {
            Some(f) => {
                let fps = if config.target_fps.is_finite() && config.target_fps > 0.0 {
                    clamp_fps(config.target_fps, f)
                } else if let Some(neg_fps) = negotiated_fps {
                    neg_fps
                } else {
                    clamp_fps(config.target_fps, f)
                };
                (f.format_id, f.video_width, f.video_height, fps)
            }
            None => (0, 1280, 720, 30.0),
        };
        let torch = if dev.has_torch {
            config.torch
        } else {
            CameraTorchMode::Off
        };
        Ok(MemorySessionSnapshot {
            session_id,
            owner_surface: owner_surface.canonicalize(),
            device_id: dev.id.clone(),
            format_id,
            state: if config.active {
                CameraSessionState::Active
            } else {
                CameraSessionState::Ready
            },
            active: config.active,
            zoom: clamp_zoom(config.zoom, dev),
            torch,
            exposure_bias: clamp_exposure_bias(preserved_exposure_bias, dev),
            last_focus_point: None,
            recording_path: None,
            recording_paused: false,
            recording_audio: false,
            effective_fps,
            width,
            height,
        })
    }
}

impl CameraBackend for MemoryCameraBackend {
    fn capabilities(&self) -> Result<CameraCapabilities, ServiceError> {
        Ok(self
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .capabilities)
    }

    fn check_permission(&self, include_audio: bool) -> Result<CameraPermissionState, ServiceError> {
        let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if include_audio && st.audio_permission != CameraPermissionState::Granted {
            return Ok(st.audio_permission);
        }
        Ok(st.permission)
    }

    fn request_permission(
        &self,
        include_audio: bool,
    ) -> Result<CameraPermissionState, ServiceError> {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if st.permission == CameraPermissionState::NotDetermined {
            st.permission = CameraPermissionState::Granted;
        }
        if include_audio && st.audio_permission == CameraPermissionState::NotDetermined {
            st.audio_permission = CameraPermissionState::Granted;
        }
        if include_audio && st.audio_permission != CameraPermissionState::Granted {
            return Ok(st.audio_permission);
        }
        Ok(st.permission)
    }

    fn list_devices(&self) -> Result<Vec<CameraDeviceInfo>, ServiceError> {
        Ok(self
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .devices
            .clone())
    }

    fn list_formats(&self, device_id: &str) -> Result<Vec<CameraFormatInfo>, ServiceError> {
        let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        st.formats
            .get(device_id)
            .cloned()
            .ok_or(ServiceError::NotFound)
    }

    fn open_session(&self, config: CameraSessionConfig) -> Result<u32, ServiceError> {
        self.open_session_for_surface(SurfaceToken::NULL, config)
    }

    fn open_session_for_surface(
        &self,
        surface: SurfaceToken,
        config: CameraSessionConfig,
    ) -> Result<u32, ServiceError> {
        let owner_surface = surface.canonicalize();
        let (id, state, sink) = {
            let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if st.permission != CameraPermissionState::Granted {
                return Err(ServiceError::PermissionDenied);
            }
            if st.sessions.len() >= usize::from(st.capabilities.max_concurrent_sessions) {
                return Err(ServiceError::InvalidArg("max concurrent sessions reached".into()));
            }
            let id = st.next_session_id;
            let snap = Self::resolve_session_snapshot(&st, id, owner_surface, &config, 0.0)?;
            let state = snap.state;
            st.next_session_id = st.next_session_id.wrapping_add(1).max(1);
            st.sessions.insert(id, snap);
            (id, state, st.event_sink)
        };
        if let Some(sink) = sink {
            let _ = emit_camera_session_state_changed(sink, owner_surface, id, state);
        }
        Ok(id)
    }

    fn configure_session(
        &self,
        session_id: u32,
        config: CameraSessionConfig,
    ) -> Result<(), ServiceError> {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let prev = st.sessions.get(&session_id).ok_or(ServiceError::NotFound)?;
        if prev.recording_path.is_some() {
            return Err(ServiceError::InvalidArg(
                "cannot reconfigure session while recording is active".into(),
            ));
        }
        let owner_surface = prev.owner_surface;
        let preserved_ev = prev.exposure_bias;
        let snap =
            Self::resolve_session_snapshot(&st, session_id, owner_surface, &config, preserved_ev)?;
        st.sessions.insert(session_id, snap);
        Ok(())
    }

    fn set_active(&self, session_id: u32, active: bool) -> Result<(), ServiceError> {
        let (owner_surface, next_state, sink) = {
            let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let sess = st.sessions.get_mut(&session_id).ok_or(ServiceError::NotFound)?;
            sess.active = active;
            sess.state = if active {
                CameraSessionState::Active
            } else {
                CameraSessionState::Ready
            };
            (sess.owner_surface, sess.state, st.event_sink)
        };
        if let Some(sink) = sink {
            let _ = emit_camera_session_state_changed(sink, owner_surface, session_id, next_state);
        }
        Ok(())
    }

    fn close_session(&self, session_id: u32) -> Result<(), ServiceError> {
        let (owner_surface, sink) = {
            let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let removed = st.sessions.remove(&session_id).ok_or(ServiceError::NotFound)?;
            (removed.owner_surface, st.event_sink)
        };
        if let Some(sink) = sink {
            let _ = emit_camera_session_state_changed(
                sink,
                owner_surface,
                session_id,
                CameraSessionState::Closed,
            );
        }
        Ok(())
    }

    fn on_surface_teardown(&self, surface: SurfaceToken) {
        let surface = surface.canonicalize();
        if surface.is_null() {
            return;
        }
        let (closed_ids, sink) = {
            let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let ids: Vec<u32> = st
                .sessions
                .iter()
                .filter_map(|(&sid, snap)| (snap.owner_surface == surface).then_some(sid))
                .collect();
            for &sid in &ids {
                st.sessions.remove(&sid);
            }
            (ids, st.event_sink)
        };
        if let Some(sink) = sink {
            for sid in closed_ids {
                let _ = emit_camera_session_state_changed(
                    sink,
                    surface,
                    sid,
                    CameraSessionState::Closed,
                );
            }
        }
    }

    fn set_zoom(&self, session_id: u32, zoom: f32) -> Result<(), ServiceError> {
        if !zoom.is_finite() || zoom <= 0.0 {
            return Err(ServiceError::InvalidArg("zoom must be finite and > 0".into()));
        }
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let st = &mut *st;
        let sess = st.sessions.get_mut(&session_id).ok_or(ServiceError::NotFound)?;
        let clamped = st
            .devices
            .iter()
            .find(|d| d.id == sess.device_id)
            .map_or(zoom, |d| clamp_zoom(zoom, d));
        sess.zoom = clamped;
        Ok(())
    }

    fn set_torch(&self, session_id: u32, mode: CameraTorchMode) -> Result<(), ServiceError> {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let st = &mut *st;
        let sess = st.sessions.get_mut(&session_id).ok_or(ServiceError::NotFound)?;
        let has_torch = st
            .devices
            .iter()
            .find(|d| d.id == sess.device_id)
            .is_some_and(|d| d.has_torch);
        if mode != CameraTorchMode::Off && !has_torch {
            return Err(ServiceError::Unsupported);
        }
        sess.torch = mode;
        Ok(())
    }

    fn focus_point(&self, session_id: u32, x: f32, y: f32) -> Result<(), ServiceError> {
        if !x.is_finite() || !y.is_finite() || !(0.0..=1.0).contains(&x) || !(0.0..=1.0).contains(&y)
        {
            return Err(ServiceError::InvalidArg("focus point out of [0, 1] range".into()));
        }
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let sess = st.sessions.get_mut(&session_id).ok_or(ServiceError::NotFound)?;
        sess.last_focus_point = Some((x, y));
        Ok(())
    }

    fn set_exposure_bias(&self, session_id: u32, ev: f32) -> Result<(), ServiceError> {
        if !ev.is_finite() {
            return Err(ServiceError::InvalidArg("exposure bias must be finite".into()));
        }
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let st = &mut *st;
        let sess = st.sessions.get_mut(&session_id).ok_or(ServiceError::NotFound)?;
        let clamped = st
            .devices
            .iter()
            .find(|d| d.id == sess.device_id)
            .map_or(ev, |d| clamp_exposure_bias(ev, d));
        sess.exposure_bias = clamped;
        Ok(())
    }

    fn take_photo(
        &self,
        session_id: u32,
        opts: PhotoCaptureOptions,
    ) -> Result<CapturedPhoto, ServiceError> {
        if opts.quality > 100 {
            return Err(ServiceError::InvalidArg("photo quality must be <= 100".into()));
        }
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let sess = st.sessions.get(&session_id).ok_or(ServiceError::NotFound)?;
        let width = sess.width;
        let height = sess.height;
        st.photo_seq += 1;
        let seq = st.photo_seq;
        let file_path = opts
            .output_path
            .unwrap_or_else(|| format!("/tmp/nve_camera_photo_{seq}.jpg"));
        Ok(CapturedPhoto {
            file_path,
            width,
            height,
            orientation_deg: 0,
            is_mirrored: false,
            timestamp_ns: seq * 1_000_000,
        })
    }

    fn start_recording(
        &self,
        session_id: u32,
        opts: RecordingOptions,
    ) -> Result<(), ServiceError> {
        if opts.output_path.is_empty() {
            return Err(ServiceError::InvalidArg("recording output_path is empty".into()));
        }
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let sess = st.sessions.get_mut(&session_id).ok_or(ServiceError::NotFound)?;
        if sess.recording_path.is_some() {
            return Err(ServiceError::InvalidArg("recording already active".into()));
        }
        sess.recording_path = Some(opts.output_path);
        sess.recording_paused = false;
        sess.recording_audio = opts.enable_audio;
        Ok(())
    }

    fn pause_recording(&self, session_id: u32) -> Result<(), ServiceError> {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let sess = st.sessions.get_mut(&session_id).ok_or(ServiceError::NotFound)?;
        if sess.recording_path.is_none() {
            return Err(ServiceError::InvalidArg("no active recording".into()));
        }
        sess.recording_paused = true;
        Ok(())
    }

    fn resume_recording(&self, session_id: u32) -> Result<(), ServiceError> {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let sess = st.sessions.get_mut(&session_id).ok_or(ServiceError::NotFound)?;
        if sess.recording_path.is_none() {
            return Err(ServiceError::InvalidArg("no active recording".into()));
        }
        sess.recording_paused = false;
        Ok(())
    }

    fn stop_recording(&self, session_id: u32) -> Result<RecordedVideo, ServiceError> {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let sess = st.sessions.get_mut(&session_id).ok_or(ServiceError::NotFound)?;
        let file_path = sess
            .recording_path
            .take()
            .ok_or_else(|| ServiceError::InvalidArg("no active recording".into()))?;
        sess.recording_paused = false;
        Ok(RecordedVideo {
            file_path,
            duration_ms: 1_000,
            bytes_written: 65_536,
            width: sess.width,
            height: sess.height,
            has_audio: sess.recording_audio,
        })
    }
}
