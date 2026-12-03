//! Browser `wasm32` leaf provider & DOM/SSR preview adapter for `nve-camera`
//! (`NVE_MOD_CAMERA_SERVICE_ID = 0x0019`, `nve.camera.preview`).
//!
//! Lives as a thin leaf crate in `packages/modules/camera/web/` so `nve-backend-web` has ZERO
//! dependency on `nve-camera`. All `!Send` JS closures & `MediaStream` objects stay inside
//! `thread_local!` [`nve_host_services::ReentrantSlotSlab`]s keyed by monotonic atomic IDs (zero
//! `unsafe impl Send`, zero cross-surface ID collisions, zero closure or track leaks).

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

mod backend_impls;
pub mod preview;
pub mod types;
#[cfg(target_arch = "wasm32")]
mod wasm;
#[cfg(target_arch = "wasm32")]
mod wasm_capture;
#[cfg(target_arch = "wasm32")]
mod wasm_js;
#[cfg(target_arch = "wasm32")]
mod wasm_js_capture;
#[cfg(target_arch = "wasm32")]
mod wasm_js_controls;
#[cfg(target_arch = "wasm32")]
pub(crate) use wasm as wasm_impl;

pub use preview::CameraWebSystem;
#[doc(hidden)]
pub use types::CancelFilter;
pub use types::{
    default_browser_formats, map_web_camera_error_name, parse_enumerated_devices,
    resolve_web_session_targets, validate_web_session_config, CameraFrameStats, CameraSlabCounts,
    FrameStatsObserver, WebSessionMeta, WebSessionTargets,
};

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use nve_abi::{NveDirectEventSink, NveModStatus, SurfaceToken};
use nve_camera::spec::CameraBackend as GeneratedCameraBackend;
use nve_camera::{
    emit_camera_session_state_changed, CameraCapabilities, CameraDeviceInfo, CameraFormatInfo,
    CameraPermissionState, CameraSessionState, CameraTorchMode, CameraWhiteBalanceMode,
    MAX_ZOOM_RAMP_RATE, MIN_ZOOM_RAMP_RATE,
};

use types::WebCameraShared;

static NEXT_INSTANCE_ID: AtomicU64 = AtomicU64::new(1);

/// Revokes a `blob:` URL previously returned by `take_photo` or `stop_recording` on `wasm32`
/// (and drops it from the instance's tracked blob-URL table). No-op on non-`wasm32` targets.
pub fn revoke_object_url(url: &str) {
    #[cfg(target_arch = "wasm32")]
    wasm_impl::revoke_url(url);
    #[cfg(not(target_arch = "wasm32"))]
    let _ = url;
}

/// Real browser `MediaDevices` camera backend (`Send + Sync`, zero `unsafe impl`).
pub struct WebCamera {
    pub(crate) instance_id: u64,
    pub(crate) shared: Arc<WebCameraShared>,
}

impl Default for WebCamera {
    fn default() -> Self {
        Self::new()
    }
}

impl WebCamera {
    /// Creates a live browser camera service and attaches `devicechange` / `visibilitychange` /
    /// `pagehide` listeners on `wasm32`.
    pub fn new() -> Self {
        let instance_id = NEXT_INSTANCE_ID.fetch_add(1, Ordering::Relaxed);
        let shared = Arc::new(WebCameraShared::new());
        #[cfg(target_arch = "wasm32")]
        wasm_impl::attach_watcher(instance_id, Arc::clone(&shared));
        Self { instance_id, shared }
    }

    /// Creates a deterministic instance without attaching global DOM listeners (for tests).
    pub fn headless() -> Self {
        Self {
            instance_id: NEXT_INSTANCE_ID.fetch_add(1, Ordering::Relaxed),
            shared: Arc::new(WebCameraShared::new()),
        }
    }

    #[inline]
    pub fn instance_id(&self) -> u64 {
        self.instance_id
    }

    /// Binds or clears the Direct-FFI push-event sink (`DeviceListChanged`, `SessionStateChanged`,
    /// `Interrupted`, `RecordingProgress`, `Error`).
    pub fn set_event_sink(&self, sink: Option<NveDirectEventSink>) {
        *self.shared.sink.lock().unwrap_or_else(|e| e.into_inner()) = sink;
    }

    /// Attaches an optional observer notified on live frame-pipeline ticks for `session_id`.
    pub fn set_frame_observer(&self, session_id: u32, observer: Option<FrameStatsObserver>) {
        self.shared.set_frame_observer(session_id, observer);
    }

    /// Records a frame-pipeline tick through the backpressure gate (used by live browser frame
    /// loops and native unit tests verifying observer delivery).
    pub fn record_frame_tick(&self, session_id: u32, width: u32, height: u32, timestamp_ns: u64) {
        self.shared.on_live_frame_tick(session_id, width, height, timestamp_ns);
    }

    /// Returns live frame-pipeline counters for `session_id`.
    pub fn frame_stats(&self, session_id: u32) -> CameraFrameStats {
        self.shared.frame_stats(session_id)
    }

    /// Seeds a deterministic headless session entry on non-`wasm32` hosts for isolation tests.
    #[cfg(not(target_arch = "wasm32"))]
    #[doc(hidden)]
    pub fn insert_headless_session(&self, meta: WebSessionMeta) {
        self.shared.upsert_session(meta);
    }

    /// Simulates the `on_interrupted` browser watcher callback on non-`wasm32` hosts for tests.
    #[cfg(not(target_arch = "wasm32"))]
    #[doc(hidden)]
    pub fn simulate_interrupted(&self, session_id: u32, reason: u32) {
        self.shared.on_interrupted_event(session_id, reason);
    }

    /// Simulates the `on_track` browser listener callback on non-`wasm32` hosts for tests.
    #[cfg(not(target_arch = "wasm32"))]
    #[doc(hidden)]
    pub fn simulate_track_event(&self, session_id: u32, kind: u32) {
        self.shared.on_track_event(session_id, kind);
    }

    /// Simulates the `on_page_hide` browser watcher callback on non-`wasm32` hosts for tests.
    #[cfg(not(target_arch = "wasm32"))]
    #[doc(hidden)]
    pub fn simulate_page_hide(&self, session_id: u32) {
        let removed = self.shared.remove_session(session_id);
        self.shared
            .emit_session_closed_if_owned(session_id, removed.map(|m| m.owner_surface));
    }

    /// Reads the latest preview video frame pixels as `(width, height, rgba8_bytes)` on `wasm32`.
    pub fn read_latest_frame_rgba(&self, session_id: u32) -> Option<(u32, u32, Vec<u8>)> {
        if !self.shared.owns_session(session_id) {
            return None;
        }
        #[cfg(target_arch = "wasm32")]
        {
            wasm_capture::read_frame_rgba(self.instance_id, session_id)
        }
        #[cfg(not(target_arch = "wasm32"))]
        None
    }

    /// Revokes a `blob:` URL created by photo or video capture.
    pub fn revoke_object_url(url: &str) {
        revoke_object_url(url);
    }

    /// Cancels all in-flight async browser camera Promises owned by this instance.
    pub fn cancel_pending(&self) {
        #[cfg(target_arch = "wasm32")]
        wasm_impl::cancel_ops(types::CancelFilter::Instance(self.instance_id));
    }

    /// Closes every active camera session owned by `surface` (and cancels in-flight async ops
    /// belonging to that surface on `wasm32`), leaving other surfaces' sessions untouched.
    pub fn close_sessions_for_surface(&self, surface: SurfaceToken) -> usize {
        let surface = surface.canonicalize();
        if surface.is_null() {
            return 0;
        }
        #[cfg(target_arch = "wasm32")]
        wasm_impl::cancel_ops(types::CancelFilter::InstanceSurface(
            self.instance_id,
            surface,
        ));
        let ids: Vec<u32> = self
            .shared
            .sessions
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .filter_map(|(&sid, meta)| (meta.owner_surface == surface).then_some(sid))
            .collect();
        let count = ids.len();
        for sid in ids {
            let _ = GeneratedCameraBackend::close_session(self, surface, sid);
        }
        count
    }

    /// Closes every active camera session owned by this instance, stopping all `MediaStreamTrack`s.
    pub fn close_all_sessions(&self) {
        let ids: Vec<u32> = self
            .shared
            .sessions
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .keys()
            .copied()
            .collect();
        for sid in ids {
            let _ = GeneratedCameraBackend::close_session(self, SurfaceToken::NULL, sid);
        }
        #[cfg(target_arch = "wasm32")]
        wasm_impl::close_sessions_for_instance(self.instance_id);
    }

    /// Reaps deferred `wasm-bindgen` closures for settled Promises/listeners.
    pub fn reap_settled_closures() {
        #[cfg(target_arch = "wasm32")]
        wasm_impl::reap_settled();
    }

    fn apply_session_control(
        &self,
        surface: SurfaceToken,
        session_id: u32,
        kind: u32,
        v1: f64,
        v2: f64,
        v3: f64,
    ) -> Result<(), NveModStatus> {
        if !self.shared.owns_session_for_surface(surface, session_id) {
            return Err(NveModStatus::NotFound);
        }
        #[cfg(target_arch = "wasm32")]
        {
            wasm_impl::apply_control(self.instance_id, session_id, kind, v1, v2, v3)
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = (kind, v1, v2, v3);
            Err(NveModStatus::Unsupported)
        }
    }

    /// Returns raw Rust and JS camera slab counts for leak verification.
    pub fn debug_slab_counts() -> CameraSlabCounts {
        #[cfg(target_arch = "wasm32")]
        {
            wasm_impl::debug_slab_counts()
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            CameraSlabCounts::default()
        }
    }
}

impl Drop for WebCamera {
    fn drop(&mut self) {
        self.cancel_pending();
        self.close_all_sessions();
        #[cfg(target_arch = "wasm32")]
        wasm_impl::detach_watcher(self.instance_id);
    }
}

impl GeneratedCameraBackend for WebCamera {
    fn capabilities(&self, _surface: SurfaceToken) -> Result<CameraCapabilities, NveModStatus> {
        #[cfg(target_arch = "wasm32")]
        {
            Ok(wasm_impl::query_capabilities(self.instance_id, &self.shared))
        }
        #[cfg(not(target_arch = "wasm32"))]
        Ok(CameraCapabilities::default())
    }

    fn check_permission(
        &self,
        _surface: SurfaceToken,
        include_audio: bool,
    ) -> Result<CameraPermissionState, NveModStatus> {
        #[cfg(target_arch = "wasm32")]
        {
            Ok(wasm_impl::check_permission(include_audio))
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = include_audio;
            Ok(CameraPermissionState::NotDetermined)
        }
    }

    fn list_devices(&self, _surface: SurfaceToken) -> Result<Vec<CameraDeviceInfo>, NveModStatus> {
        Ok(self.shared.devices.lock().unwrap_or_else(|e| e.into_inner()).clone())
    }

    fn list_formats(
        &self,
        _surface: SurfaceToken,
        device_id: &str,
    ) -> Result<Vec<CameraFormatInfo>, NveModStatus> {
        let known_device = device_id.is_empty()
            || self
                .shared
                .devices
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .iter()
                .any(|d| d.id == device_id);
        let active_meta = self
            .shared
            .sessions
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .values()
            .find(|s| device_id.is_empty() || s.device_id == device_id)
            .cloned();
        if !known_device && active_meta.is_none() {
            return Err(NveModStatus::NotFound);
        }
        Ok(default_browser_formats(active_meta.as_ref()))
    }

    fn set_active(
        &self,
        surface: SurfaceToken,
        session_id: u32,
        active: bool,
    ) -> Result<(), NveModStatus> {
        if !self.shared.owns_session_for_surface(surface, session_id) {
            return Err(NveModStatus::NotFound);
        }
        #[cfg(target_arch = "wasm32")]
        if !wasm_impl::set_active(self.instance_id, session_id, active) {
            return Err(NveModStatus::NotFound);
        }
        let next_state = if active { CameraSessionState::Active } else { CameraSessionState::Ready };
        let owner_surface = {
            let mut guard = self.shared.sessions.lock().unwrap_or_else(|e| e.into_inner());
            let Some(s) = guard.get_mut(&session_id) else {
                return Err(NveModStatus::NotFound);
            };
            s.active = active;
            s.state = next_state;
            s.owner_surface
        };
        if !owner_surface.is_null()
            && let Some(sink) = self.shared.event_sink()
        {
            let _ = emit_camera_session_state_changed(sink, owner_surface, session_id, next_state);
        }
        Ok(())
    }

    fn close_session(&self, surface: SurfaceToken, session_id: u32) -> Result<(), NveModStatus> {
        let Some(removed) = self.shared.remove_session_for_surface(surface, session_id) else {
            return Err(NveModStatus::NotFound);
        };
        #[cfg(target_arch = "wasm32")]
        let _ = wasm_impl::close_session(self.instance_id, session_id);
        self.shared
            .emit_session_closed_if_owned(session_id, Some(removed.owner_surface));
        Ok(())
    }

    fn set_zoom(
        &self,
        surface: SurfaceToken,
        session_id: u32,
        zoom: f32,
    ) -> Result<(), NveModStatus> {
        if !zoom.is_finite() || zoom <= 0.0 {
            return Err(NveModStatus::InvalidArg);
        }
        self.apply_session_control(surface, session_id, 1, f64::from(zoom), 0.0, 0.0)
    }

    fn ramp_zoom(
        &self,
        surface: SurfaceToken,
        session_id: u32,
        zoom: f32,
        rate: f32,
    ) -> Result<(), NveModStatus> {
        if !zoom.is_finite() || zoom <= 0.0 || !rate.is_finite() || rate <= 0.0 {
            return Err(NveModStatus::InvalidArg);
        }
        let clamped_rate = rate.clamp(MIN_ZOOM_RAMP_RATE, MAX_ZOOM_RAMP_RATE);
        self.apply_session_control(surface, session_id, 5, f64::from(zoom), f64::from(clamped_rate), 0.0)
    }

    fn cancel_zoom_ramp(
        &self,
        surface: SurfaceToken,
        session_id: u32,
    ) -> Result<(), NveModStatus> {
        self.apply_session_control(surface, session_id, 6, 0.0, 0.0, 0.0)
    }

    fn set_torch(
        &self,
        surface: SurfaceToken,
        session_id: u32,
        mode: CameraTorchMode,
    ) -> Result<(), NveModStatus> {
        self.apply_session_control(surface, session_id, 2, f64::from(mode as u8), 0.0, 0.0)
    }

    fn focus_point(
        &self,
        surface: SurfaceToken,
        session_id: u32,
        x: f32,
        y: f32,
    ) -> Result<(), NveModStatus> {
        if !x.is_finite() || !y.is_finite() || !(0.0..=1.0).contains(&x) || !(0.0..=1.0).contains(&y)
        {
            return Err(NveModStatus::InvalidArg);
        }
        self.apply_session_control(surface, session_id, 3, f64::from(x), f64::from(y), 0.0)
    }

    fn set_exposure_bias(
        &self,
        surface: SurfaceToken,
        session_id: u32,
        ev: f32,
    ) -> Result<(), NveModStatus> {
        if !ev.is_finite() {
            return Err(NveModStatus::InvalidArg);
        }
        self.apply_session_control(surface, session_id, 4, f64::from(ev), 0.0, 0.0)
    }

    fn set_manual_exposure(
        &self,
        surface: SurfaceToken,
        session_id: u32,
        iso: f32,
        duration_ns: u64,
    ) -> Result<(), NveModStatus> {
        if !iso.is_finite() || iso <= 0.0 || duration_ns == 0 {
            return Err(NveModStatus::InvalidArg);
        }
        let exposure_time_100us = (duration_ns as f64) / 100_000.0;
        self.apply_session_control(surface, session_id, 7, f64::from(iso), exposure_time_100us, 0.0)
    }

    fn set_white_balance(
        &self,
        surface: SurfaceToken,
        session_id: u32,
        mode: CameraWhiteBalanceMode,
        temperature_k: f32,
        tint: f32,
    ) -> Result<(), NveModStatus> {
        if !temperature_k.is_finite()
            || !tint.is_finite()
            || (mode == CameraWhiteBalanceMode::Manual && temperature_k <= 0.0)
        {
            return Err(NveModStatus::InvalidArg);
        }
        self.apply_session_control(
            surface,
            session_id,
            8,
            f64::from(mode as u8),
            f64::from(temperature_k),
            f64::from(tint),
        )
    }

    fn set_3a_lock(
        &self,
        surface: SurfaceToken,
        session_id: u32,
        lock_af: bool,
        lock_ae: bool,
        lock_awb: bool,
    ) -> Result<(), NveModStatus> {
        let mask = u8::from(lock_af) | (u8::from(lock_ae) << 1) | (u8::from(lock_awb) << 2);
        self.apply_session_control(surface, session_id, 9, f64::from(mask), 0.0, 0.0)
    }

    fn pause_recording(&self, surface: SurfaceToken, session_id: u32) -> Result<(), NveModStatus> {
        if !self.shared.owns_session_for_surface(surface, session_id) {
            return Err(NveModStatus::NotFound);
        }
        #[cfg(target_arch = "wasm32")]
        {
            wasm_capture::pause_recording(self.instance_id, session_id)
        }
        #[cfg(not(target_arch = "wasm32"))]
        Err(NveModStatus::Unsupported)
    }

    fn resume_recording(
        &self,
        surface: SurfaceToken,
        session_id: u32,
    ) -> Result<(), NveModStatus> {
        if !self.shared.owns_session_for_surface(surface, session_id) {
            return Err(NveModStatus::NotFound);
        }
        #[cfg(target_arch = "wasm32")]
        {
            wasm_capture::resume_recording(self.instance_id, session_id)
        }
        #[cfg(not(target_arch = "wasm32"))]
        Err(NveModStatus::Unsupported)
    }

    fn get_video_effects(
        &self,
        surface: SurfaceToken,
        session_id: u32,
    ) -> Result<nve_camera::CameraVideoEffectsState, NveModStatus> {
        if session_id != 0 && !self.shared.owns_session_for_surface(surface, session_id) {
            return Err(NveModStatus::NotFound);
        }
        Ok(nve_camera::CameraVideoEffectsState::default())
    }

    fn set_video_effect_enabled(
        &self,
        _surface: SurfaceToken,
        _session_id: u32,
        _effect: nve_camera::CameraVideoEffectKind,
        _enabled: bool,
    ) -> Result<(), NveModStatus> {
        Err(NveModStatus::Unsupported)
    }

    fn set_video_effect_intensity(
        &self,
        _surface: SurfaceToken,
        _session_id: u32,
        _effect: nve_camera::CameraVideoEffectKind,
        _value: f32,
    ) -> Result<(), NveModStatus> {
        Err(NveModStatus::Unsupported)
    }

    fn set_background_replacement_url(
        &self,
        _surface: SurfaceToken,
        _session_id: u32,
        _url: &str,
    ) -> Result<(), NveModStatus> {
        Err(NveModStatus::Unsupported)
    }

    fn perform_reaction(
        &self,
        _surface: SurfaceToken,
        _session_id: u32,
        _reaction: nve_camera::CameraReactionKind,
    ) -> Result<(), NveModStatus> {
        Err(NveModStatus::Unsupported)
    }

    fn show_system_video_effects_ui(&self, _surface: SurfaceToken) -> Result<(), NveModStatus> {
        Err(NveModStatus::Unsupported)
    }

    fn on_surface_teardown(&self, surface: SurfaceToken) {
        let _ = self.close_sessions_for_surface(surface);
    }
}
