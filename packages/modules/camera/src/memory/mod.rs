//! Deterministic in-memory camera control-plane backend for unit tests, SSR, and headless hosts.

use std::collections::BTreeMap;
use std::sync::Mutex;

use nativeview_abi::{NvDirectEventSink, SurfaceToken};
use nativeview_host_services::ServiceError;

use crate::spec::{
    emit_camera_barcode_detected, emit_camera_session_state_changed,
    emit_camera_video_effects_changed, BarcodeDetected, CameraCapabilities, CameraDeviceInfo,
    CameraFormatInfo, CameraPermissionState, CameraReactionKind, CameraSessionConfig,
    CameraSessionState, CameraVideoEffectsState,
};
mod capture;
mod controls;
mod fixtures;
mod session;
mod spec_impl;

use self::fixtures::default_devices_and_formats;
use self::session::{
    default_memory_video_effects, resolve_session_snapshot, snapshot_memory_video_effects,
    MemoryCameraState,
};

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
}
