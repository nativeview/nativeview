//! Deterministic in-memory camera control-plane backend for unit tests, SSR, and headless hosts.

use std::collections::BTreeMap;
use std::sync::Mutex;

use nativeview_abi::{NvDirectEventSink, SurfaceToken};
use nativeview_host_services::ServiceError;

use crate::spec::{
    emit_camera_session_state_changed, emit_camera_video_effects_changed, CameraCapabilities,
    CameraDeviceInfo, CameraFormatInfo, CameraPermissionState, CameraPosition, CameraReactionKind,
    CameraSessionConfig, CameraSessionState, CameraTorchMode, CameraVideoEffectKind,
    CameraVideoEffectsState, CameraWhiteBalanceMode, CapturedPhoto, PhotoCaptureFormat,
    PhotoCaptureOptions, RecordedVideo, RecordingOptions, SnapshotOptions,
};
use crate::lifecycle::{
    validate_and_clamp_manual_exposure, validate_and_clamp_white_balance,
    validate_and_clamp_zoom_ramp,
};
mod fixtures;
mod session;
mod spec_impl;

use self::fixtures::{build_memory_photo, build_memory_snapshot, default_devices_and_formats};
use self::session::{
    default_memory_video_effects, resolve_session_snapshot, snapshot_memory_video_effects,
    MemoryCameraState,
};
use crate::negotiate::{clamp_exposure_bias, clamp_zoom};

pub use self::session::MemorySessionSnapshot;

/// Deterministic in-memory [`crate::CameraBackend`] with realistic virtual Back/Front devices & formats.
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
                video_effects: default_memory_video_effects(),
                last_reaction: None,
                system_effects_ui_opens: 0,
                event_sink: None,
                next_session_id: 1,
                photo_seq: 0,
            }),
        }
    }

    pub fn last_reaction(&self) -> Option<CameraReactionKind> {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).last_reaction
    }
    pub fn system_effects_ui_opens(&self) -> u32 {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).system_effects_ui_opens
    }

    pub fn set_event_sink(&self, sink: Option<NvDirectEventSink>) {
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

    fn mutate_video_effects(
        &self,
        session_id: u32,
        f: impl FnOnce(&mut CameraVideoEffectsState) -> Result<(), ServiceError>,
    ) -> Result<(), ServiceError> {
        let (sink, target, snap) = {
            let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let _ = snapshot_memory_video_effects(&st, session_id)?;
            f(&mut st.video_effects)?;
            let (target, snap) = snapshot_memory_video_effects(&st, session_id)?;
            (st.event_sink, target, snap)
        };
        if let Some(s) = sink {
            let _ = emit_camera_video_effects_changed(s, target, session_id, snap);
        }
        Ok(())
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

impl MemoryCameraBackend {
    pub fn capabilities(&self) -> Result<CameraCapabilities, ServiceError> {
        Ok(self
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .capabilities)
    }

    pub fn check_permission(&self, include_audio: bool) -> Result<CameraPermissionState, ServiceError> {
        let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if include_audio && st.audio_permission != CameraPermissionState::Granted {
            return Ok(st.audio_permission);
        }
        Ok(st.permission)
    }

    pub fn request_permission(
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

    pub fn list_devices(&self) -> Result<Vec<CameraDeviceInfo>, ServiceError> {
        Ok(self
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .devices
            .clone())
    }

    pub fn list_formats(&self, device_id: &str) -> Result<Vec<CameraFormatInfo>, ServiceError> {
        let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        st.formats
            .get(device_id)
            .cloned()
            .ok_or(ServiceError::NotFound)
    }

    pub fn open_session(&self, config: CameraSessionConfig) -> Result<u32, ServiceError> {
        self.open_session_for_surface(SurfaceToken::NULL, config)
    }

    pub fn open_session_for_surface(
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

    pub fn configure_session(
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

    pub fn set_active(&self, session_id: u32, active: bool) -> Result<(), ServiceError> {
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

    pub fn close_session(&self, session_id: u32) -> Result<(), ServiceError> {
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

    pub fn on_surface_teardown(&self, surface: SurfaceToken) {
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

    pub fn set_zoom(&self, session_id: u32, zoom: f32) -> Result<(), ServiceError> {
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

    pub fn set_torch(&self, session_id: u32, mode: CameraTorchMode) -> Result<(), ServiceError> {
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

    pub fn focus_point(&self, session_id: u32, x: f32, y: f32) -> Result<(), ServiceError> {
        if !x.is_finite() || !y.is_finite() || !(0.0..=1.0).contains(&x) || !(0.0..=1.0).contains(&y)
        {
            return Err(ServiceError::InvalidArg("focus point out of [0, 1] range".into()));
        }
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let sess = st.sessions.get_mut(&session_id).ok_or(ServiceError::NotFound)?;
        sess.last_focus_point = Some((x, y));
        Ok(())
    }

    pub fn set_exposure_bias(&self, session_id: u32, ev: f32) -> Result<(), ServiceError> {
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

    pub fn ramp_zoom(&self, session_id: u32, zoom: f32, rate: f32) -> Result<(), ServiceError> {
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

    pub fn cancel_zoom_ramp(&self, session_id: u32) -> Result<(), ServiceError> {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let sess = st.sessions.get_mut(&session_id).ok_or(ServiceError::NotFound)?;
        sess.zoom_ramp_rate = None;
        Ok(())
    }

    pub fn set_manual_exposure(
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

    pub fn set_white_balance(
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

    pub fn set_3a_lock(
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

    pub fn take_photo(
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
        Ok(build_memory_photo(
            opts,
            width,
            height,
            iso,
            exposure_duration_ns,
            seq,
        ))
    }

    pub fn take_snapshot(
        &self,
        session_id: u32,
        opts: SnapshotOptions,
    ) -> Result<CapturedPhoto, ServiceError> {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let sess = st.sessions.get(&session_id).ok_or(ServiceError::NotFound)?;
        if !sess.active {
            return Err(ServiceError::InvalidArg(
                "camera session is not active".into(),
            ));
        }
        let width = sess.width;
        let height = sess.height;
        let dev = st.devices.iter().find(|d| d.id == sess.device_id);
        let orientation_deg = dev.map_or(0, |d| d.sensor_orientation_deg);
        let is_mirrored = dev.is_some_and(|d| d.position == CameraPosition::Front);
        st.photo_seq += 1;
        let seq = st.photo_seq;
        build_memory_snapshot(opts, width, height, orientation_deg, is_mirrored, seq)
    }

    pub fn start_recording(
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

    pub fn pause_recording(&self, session_id: u32) -> Result<(), ServiceError> {
        self.set_recording_paused(session_id, true)
    }

    pub fn resume_recording(&self, session_id: u32) -> Result<(), ServiceError> {
        self.set_recording_paused(session_id, false)
    }

    pub fn stop_recording(&self, session_id: u32) -> Result<RecordedVideo, ServiceError> {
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

    pub fn get_video_effects(&self, session_id: u32) -> Result<CameraVideoEffectsState, ServiceError> {
        let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        Ok(snapshot_memory_video_effects(&st, session_id)?.1)
    }

    pub fn set_video_effect_enabled(
        &self,
        session_id: u32,
        effect: CameraVideoEffectKind,
        enabled: bool,
    ) -> Result<(), ServiceError> {
        self.mutate_video_effects(session_id, |fx| {
            match effect {
                CameraVideoEffectKind::CenterStage => fx.center_stage_enabled = enabled,
                CameraVideoEffectKind::Portrait => fx.portrait_enabled = enabled,
                CameraVideoEffectKind::StudioLight => fx.studio_light_enabled = enabled,
                CameraVideoEffectKind::BackgroundReplacement => fx.background_replacement_enabled = enabled,
                CameraVideoEffectKind::Reactions => fx.reactions_enabled = enabled,
                CameraVideoEffectKind::ReactionGestures => fx.reaction_gestures_enabled = enabled,
            }
            Ok(())
        })
    }

    pub fn set_video_effect_intensity(
        &self,
        session_id: u32,
        effect: CameraVideoEffectKind,
        value: f32,
    ) -> Result<(), ServiceError> {
        if !value.is_finite() {
            return Err(ServiceError::InvalidArg("intensity must be finite".into()));
        }
        self.mutate_video_effects(session_id, |fx| match effect {
            CameraVideoEffectKind::Portrait => {
                fx.portrait_aperture = value.clamp(fx.portrait_aperture_min, fx.portrait_aperture_max);
                Ok(())
            }
            CameraVideoEffectKind::StudioLight => {
                fx.studio_light_intensity = value.clamp(0.0, 1.0);
                Ok(())
            }
            _ => Err(ServiceError::Unsupported),
        })
    }

    pub fn set_background_replacement_url(&self, session_id: u32, url: &str) -> Result<(), ServiceError> {
        self.mutate_video_effects(session_id, |fx| {
            fx.background_replacement_url = url.to_owned();
            Ok(())
        })
    }

    pub fn perform_reaction(
        &self,
        session_id: u32,
        reaction: CameraReactionKind,
    ) -> Result<(), ServiceError> {
        if session_id == 0 {
            return Err(ServiceError::InvalidArg("session_id must be non-zero".into()));
        }
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let sess = st.sessions.get(&session_id).ok_or(ServiceError::NotFound)?;
        if !sess.active {
            return Err(ServiceError::InvalidArg("camera session is not active".into()));
        }
        if !st.video_effects.reactions_enabled {
            return Err(ServiceError::Unsupported);
        }
        st.last_reaction = Some(reaction);
        Ok(())
    }

    pub fn show_system_video_effects_ui(&self) -> Result<(), ServiceError> {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        st.system_effects_ui_opens += 1;
        Ok(())
    }
}
