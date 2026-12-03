//! Deterministic in-memory camera control-plane backend for unit tests, SSR, and headless hosts.

use std::collections::BTreeMap;
use std::sync::Mutex;

use nve_abi::{NveDirectEventSink, SurfaceToken};
use nve_host_services::ServiceError;

use crate::spec::{
    emit_camera_session_state_changed, CameraCapabilities, CameraDeviceInfo, CameraFormatInfo,
    CameraPermissionState, CameraSessionConfig, CameraSessionState, CameraTorchMode,
    CameraWhiteBalanceMode, CapturedPhoto, PhotoCaptureFormat, PhotoCaptureOptions, RecordedVideo,
    RecordingOptions,
};
use crate::lifecycle::{
    validate_and_clamp_manual_exposure, validate_and_clamp_white_balance,
    validate_and_clamp_zoom_ramp,
};
use crate::memory_fixtures::default_devices_and_formats;
use crate::memory_session::{resolve_session_snapshot, MemoryCameraState};
use crate::negotiate::{clamp_exposure_bias, clamp_zoom};
use crate::CameraBackend;

pub use crate::memory_session::MemorySessionSnapshot;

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
                    supports_multi_cam: true,
                    supports_hdr: true,
                    supports_raw: true,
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
        self.state.lock().unwrap_or_else(|e| e.into_inner()).sessions.len()
    }

    fn set_recording_paused(&self, session_id: u32, paused: bool) -> Result<(), ServiceError> {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let sess = st.sessions.get_mut(&session_id).ok_or(ServiceError::NotFound)?;
        if sess.recording_path.is_none() {
            return Err(ServiceError::InvalidArg("no active recording".into()));
        }
        sess.recording_paused = paused;
        Ok(())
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
            let snap = resolve_session_snapshot(&st, id, owner_surface, &config, 0.0)?;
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
        let snap = resolve_session_snapshot(&st, session_id, owner_surface, &config, preserved_ev)?;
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
        sess.zoom_ramp_rate = None;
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

    fn ramp_zoom(&self, session_id: u32, zoom: f32, rate: f32) -> Result<(), ServiceError> {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let st = &mut *st;
        let sess = st.sessions.get_mut(&session_id).ok_or(ServiceError::NotFound)?;
        let dev = st
            .devices
            .iter()
            .find(|d| d.id == sess.device_id)
            .ok_or(ServiceError::NotFound)?;
        let clamped = validate_and_clamp_zoom_ramp(zoom, rate, dev)?;
        sess.zoom = clamped.zoom;
        sess.zoom_ramp_rate = Some(clamped.rate);
        Ok(())
    }

    fn cancel_zoom_ramp(&self, session_id: u32) -> Result<(), ServiceError> {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let sess = st.sessions.get_mut(&session_id).ok_or(ServiceError::NotFound)?;
        sess.zoom_ramp_rate = None;
        Ok(())
    }

    fn set_manual_exposure(
        &self,
        session_id: u32,
        iso: f32,
        duration_ns: u64,
    ) -> Result<(), ServiceError> {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let st = &mut *st;
        let sess = st.sessions.get_mut(&session_id).ok_or(ServiceError::NotFound)?;
        let dev = st
            .devices
            .iter()
            .find(|d| d.id == sess.device_id)
            .ok_or(ServiceError::NotFound)?;
        let clamped = validate_and_clamp_manual_exposure(iso, duration_ns, dev)?;
        sess.manual_iso = Some(clamped.iso);
        sess.manual_exposure_duration_ns = Some(clamped.duration_ns);
        sess.lock_ae = true;
        Ok(())
    }

    fn set_white_balance(
        &self,
        session_id: u32,
        mode: CameraWhiteBalanceMode,
        temperature_k: f32,
        tint: f32,
    ) -> Result<(), ServiceError> {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let st = &mut *st;
        let sess = st.sessions.get_mut(&session_id).ok_or(ServiceError::NotFound)?;
        let dev = st
            .devices
            .iter()
            .find(|d| d.id == sess.device_id)
            .ok_or(ServiceError::NotFound)?;
        let clamped = validate_and_clamp_white_balance(mode, temperature_k, tint, dev)?;
        sess.white_balance_mode = clamped.mode;
        if clamped.mode == CameraWhiteBalanceMode::Manual {
            sess.white_balance_temperature_k = clamped.temperature_k;
            sess.white_balance_tint = clamped.tint;
        }
        sess.lock_awb = clamped.mode != CameraWhiteBalanceMode::Auto;
        Ok(())
    }

    fn set_3a_lock(
        &self,
        session_id: u32,
        lock_af: bool,
        lock_ae: bool,
        lock_awb: bool,
    ) -> Result<(), ServiceError> {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let sess = st.sessions.get_mut(&session_id).ok_or(ServiceError::NotFound)?;
        sess.lock_af = lock_af;
        sess.lock_ae = lock_ae;
        if !lock_ae {
            sess.manual_iso = None;
            sess.manual_exposure_duration_ns = None;
        }
        sess.lock_awb = lock_awb;
        if !lock_awb {
            sess.white_balance_mode = CameraWhiteBalanceMode::Auto;
        }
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
        let dev_raw = st
            .devices
            .iter()
            .find(|d| d.id == sess.device_id)
            .is_some_and(|d| d.supports_raw);
        if matches!(
            opts.format,
            PhotoCaptureFormat::RawDng
                | PhotoCaptureFormat::AppleProRaw
                | PhotoCaptureFormat::RawPlusJpeg
        ) && !(st.capabilities.supports_raw && dev_raw)
        {
            return Err(ServiceError::Unsupported);
        }
        let width = sess.photo_width;
        let height = sess.photo_height;
        let iso = sess.manual_iso.unwrap_or(100.0);
        let exposure_duration_ns = sess.manual_exposure_duration_ns.unwrap_or(8_333_333);
        st.photo_seq += 1;
        let seq = st.photo_seq;
        let ext = match opts.format {
            PhotoCaptureFormat::Heif => "heic",
            PhotoCaptureFormat::RawDng | PhotoCaptureFormat::AppleProRaw => "dng",
            PhotoCaptureFormat::Jpeg | PhotoCaptureFormat::RawPlusJpeg => "jpg",
        };
        let mut file_path = opts
            .output_path
            .unwrap_or_else(|| format!("/tmp/nve_camera_photo_{seq}.{ext}"));
        let raw_file_path = match opts.format {
            PhotoCaptureFormat::RawDng | PhotoCaptureFormat::AppleProRaw => Some(file_path.clone()),
            PhotoCaptureFormat::RawPlusJpeg => {
                let p = std::path::Path::new(&file_path);
                let raw = p.with_extension("dng").to_string_lossy().into_owned();
                if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("dng")) {
                    file_path = p.with_extension("jpg").to_string_lossy().into_owned();
                }
                Some(raw)
            }
            PhotoCaptureFormat::Jpeg | PhotoCaptureFormat::Heif => None,
        };
        Ok(CapturedPhoto {
            file_path,
            width,
            height,
            orientation_deg: 0,
            is_mirrored: false,
            timestamp_ns: seq * 1_000_000,
            raw_file_path,
            iso: if opts.preserve_exif { iso } else { 0.0 },
            exposure_duration_ns: if opts.preserve_exif {
                exposure_duration_ns
            } else {
                0
            },
            aperture_f_number: if opts.preserve_exif { 1.8 } else { 0.0 },
            focal_length_mm: if opts.preserve_exif { 26.0 } else { 0.0 },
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
        self.set_recording_paused(session_id, true)
    }

    fn resume_recording(&self, session_id: u32) -> Result<(), ServiceError> {
        self.set_recording_paused(session_id, false)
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
