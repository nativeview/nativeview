//! Deterministic in-memory camera control-plane backend for unit tests, SSR, and headless hosts.

use std::collections::BTreeMap;
use std::sync::Mutex;

use nativeview_abi::{NvDirectEventSink, SurfaceToken};
use nativeview_host_services::ServiceError;

use crate::spec::{
    emit_camera_barcode_detected, emit_camera_session_state_changed,
    emit_camera_video_effects_changed, BarcodeDetected, CameraCapabilities, CameraDeviceInfo,
    CameraFormatInfo, CameraPermissionState, CameraPosition, CameraReactionKind,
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

/// Deterministic in-memory [`crate::CameraBackend`] with realistic virtual Back/Front devices &
/// formats.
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
    /// Creates a backend with fake cameras, camera and microphone permission already granted,
    /// and room for `2` concurrent sessions.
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

    /// The most recent video reaction effect triggered on any session, or `None` if no reaction
    /// has been triggered yet.
    pub fn last_reaction(&self) -> Option<CameraReactionKind> {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).last_reaction
    }
    /// How many times the app has asked to open the system video-effects panel, e.g. `0` before
    /// the first request.
    pub fn system_effects_ui_opens(&self) -> u32 {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).system_effects_ui_opens
    }

    /// Sets where session state-change events are sent, e.g. the host's event sink. `None` stops
    /// sending events.
    pub fn set_event_sink(&self, sink: Option<NvDirectEventSink>) {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).event_sink = sink;
    }

    /// Sets the camera and microphone permission that later calls report, e.g. `Denied` to test the
    /// permission-denied path.
    pub fn set_permission(
        &self,
        camera: CameraPermissionState,
        audio: CameraPermissionState,
    ) {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        st.permission = camera;
        st.audio_permission = audio;
    }

    /// Returns a copy of the session with `session_id`, or `None` if it does not exist or was
    /// closed.
    pub fn session(&self, session_id: u32) -> Option<MemorySessionSnapshot> {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .sessions
            .get(&session_id)
            .cloned()
    }

    /// Number of sessions currently open.
    pub fn session_count(&self) -> usize {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).sessions.len()
    }

    /// Emits a synthetic [`BarcodeDetected`] event for an open session to the attached event sink,
    /// for deterministic tests of QR / barcode flows. Fails with `NotFound` if `barcode.session_id`
    /// is not open.
    pub fn emit_barcode_detected(&self, barcode: BarcodeDetected) -> Result<(), ServiceError> {
        let (sink, owner_surface) = {
            let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let sess = st
                .sessions
                .get(&barcode.session_id)
                .ok_or(ServiceError::NotFound)?;
            (st.event_sink, sess.owner_surface)
        };
        if let Some(sink) = sink {
            let _ = emit_camera_barcode_detected(sink, owner_surface, barcode);
        }
        Ok(())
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
    /// Returns what the fake camera system supports. Every feature is on, with `2` concurrent
    /// sessions.
    pub fn capabilities(&self) -> Result<CameraCapabilities, ServiceError> {
        Ok(self
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .capabilities)
    }

    /// Returns the current permission without asking. With `include_audio` `true`, a microphone
    /// permission that is not granted is returned instead of the camera one.
    pub fn check_permission(&self, include_audio: bool) -> Result<CameraPermissionState, ServiceError> {
        let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if include_audio && st.audio_permission != CameraPermissionState::Granted {
            return Ok(st.audio_permission);
        }
        Ok(st.permission)
    }

    /// Asks for permission. A `NotDetermined` permission becomes `Granted`; a `Denied` one stays
    /// `Denied`. With `include_audio` `true` the microphone is asked too.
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

    /// Lists the fake cameras, e.g. a back and a front camera.
    pub fn list_devices(&self) -> Result<Vec<CameraDeviceInfo>, ServiceError> {
        Ok(self
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .devices
            .clone())
    }

    /// Lists the formats of the camera `device_id`. Fails with `NotFound` for an unknown id.
    pub fn list_formats(&self, device_id: &str) -> Result<Vec<CameraFormatInfo>, ServiceError> {
        let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        st.formats
            .get(device_id)
            .cloned()
            .ok_or(ServiceError::NotFound)
    }

    /// Opens a session that belongs to no surface. Returns its id, which is never `0`. Fails with
    /// `PermissionDenied` if the camera is not granted, and `InvalidArg` when the concurrent
    /// session limit is reached.
    pub fn open_session(&self, config: CameraSessionConfig) -> Result<u32, ServiceError> {
        self.open_session_for_surface(SurfaceToken::NULL, config)
    }

    /// Opens a session tied to `surface`; closing that surface closes the session. Same errors as
    /// `open_session`.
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

    /// Applies a new `config` to an open session. Fails with `NotFound` for an unknown id, and with
    /// `InvalidArg` while a recording is running. Exposure bias is kept.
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

    /// Starts (`true`) or stops (`false`) capturing and moves the session to `Active` or `Ready`.
    /// Sends a state-change event.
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

    /// Closes the session and sends a `Closed` event. Fails with `NotFound` for an unknown id.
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

    /// Closes every session that belongs to `surface` and sends a `Closed` event for each. A null
    /// surface is ignored.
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

    /// Sets the zoom factor, e.g. `2.0`, clamped to the camera's range. Cancels a running zoom
    /// ramp. Fails with `InvalidArg` unless `zoom` is finite and above `0`.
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

    /// Sets the torch (flash light). Any mode other than `Off` fails with `Unsupported` on a camera
    /// without a torch.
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

    /// Focuses on a point of the preview. `x` and `y` run from `0.0` (left/top) to `1.0`
    /// (right/bottom), e.g. `0.5, 0.5` for the center; other values fail with `InvalidArg`.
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

    /// Sets exposure compensation in EV steps, e.g. `-1.0`, clamped to the camera's range. Fails
    /// with `InvalidArg` if `ev` is not finite.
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

    /// Zooms smoothly to `zoom` (e.g. `3.0`) at `rate` powers of two per second, clamped to the
    /// supported ranges. Fails with `InvalidArg` for values that are not positive and finite.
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

    /// Cancels a running smooth zoom. The current zoom stays as it is.
    pub fn cancel_zoom_ramp(&self, session_id: u32) -> Result<(), ServiceError> {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let sess = st.sessions.get_mut(&session_id).ok_or(ServiceError::NotFound)?;
        sess.zoom_ramp_rate = None;
        Ok(())
    }

    /// Sets ISO (e.g. `400.0`) and shutter time in nanoseconds (e.g. `8_333_333`), clamped to the
    /// camera's range, and locks auto exposure. Fails with `Unsupported` if the camera has no
    /// manual controls.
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

    /// Sets the white-balance mode. In `Manual` mode `temperature_k` (Kelvin, e.g. `5600.0`) and
    /// `tint` are applied, clamped. Any mode other than `Auto` locks auto white balance.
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

    /// Locks (`true`) or unlocks (`false`) auto focus, auto exposure and auto white balance.
    /// Unlocking exposure clears the manual ISO and shutter time; unlocking white balance returns
    /// to `Auto`.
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

    /// Takes a photo with fake image data. Fails with `InvalidArg` if `opts.quality` is above
    /// `100`, and with `Unsupported` for RAW formats the camera cannot capture.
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

    /// Grabs a still image of the live preview. Fails with `InvalidArg` unless the session is
    /// active.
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

    /// Starts a video recording to `opts.output_path`. Fails with `InvalidArg` if the path is empty
    /// or a recording is already running.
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

    /// Pauses the running recording.
    pub fn pause_recording(&self, session_id: u32) -> Result<(), ServiceError> {
        self.set_recording_paused(session_id, true)
    }

    /// Resumes a paused recording.
    pub fn resume_recording(&self, session_id: u32) -> Result<(), ServiceError> {
        self.set_recording_paused(session_id, false)
    }

    /// Stops the recording and returns fixed fake results (`1_000` ms, `65_536` bytes). Fails with
    /// `InvalidArg` if nothing is recording.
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

    /// Returns the current state of the video effects of a session.
    pub fn get_video_effects(&self, session_id: u32) -> Result<CameraVideoEffectsState, ServiceError> {
        let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        Ok(snapshot_memory_video_effects(&st, session_id)?.1)
    }

    /// Turns one video effect on or off, e.g. `Portrait`.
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

    /// Sets the strength of `Portrait` (aperture, clamped to its range) or `StudioLight` (`0.0` to
    /// `1.0`). Other effects fail with `Unsupported`; non-finite values with `InvalidArg`.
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

    /// Sets the image shown behind the person when background replacement is on, e.g.
    /// `https://example.com/bg.jpg`.
    pub fn set_background_replacement_url(&self, session_id: u32, url: &str) -> Result<(), ServiceError> {
        self.mutate_video_effects(session_id, |fx| {
            fx.background_replacement_url = url.to_owned();
            Ok(())
        })
    }

    /// Triggers a video reaction such as a thumbs up. Fails with `InvalidArg` unless the session is
    /// active, and with `Unsupported` if reactions are turned off.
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

    /// Pretends to open the system video-effects panel and counts the call; see
    /// `system_effects_ui_opens`.
    pub fn show_system_video_effects_ui(&self) -> Result<(), ServiceError> {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        st.system_effects_ui_opens += 1;
        Ok(())
    }
}
