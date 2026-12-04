//! Pure-Rust L4 camera lifecycle policies: thermal degradation, interruption pause/resume state
//! machine, disk-space preflight/auto-stop math, structured error codes, and manual 3A / zoom-ramp
//! validation and clamping.
//!
//! Single source of truth across Apple, Android, Web, Windows, and Linux backends — zero heap
//! allocations on every policy evaluation hot path.

use nativeview_host_services::ServiceError;

use crate::spec::{
    CameraDeviceInfo, CameraErrorCode, CameraInterruptionReason, CameraSessionState,
    CameraThermalState, CameraWhiteBalanceMode,
};
use crate::negotiate::clamp_zoom;
use crate::policy::{
    CAMERA_DEFAULT_SNAPSHOT_QUALITY, CAMERA_MAX_WB_TEMPERATURE_K, CAMERA_MAX_WB_TINT_ABS,
    CAMERA_MAX_ZOOM_RAMP_RATE_TENTHS, CAMERA_MIN_START_DISK_BYTES, CAMERA_MIN_STOP_DISK_BYTES,
    CAMERA_MIN_WB_TEMPERATURE_K, CAMERA_MIN_ZOOM_RAMP_RATE_TENTHS,
};

/// Recommended session adjustments for a given [`CameraThermalState`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ThermalDegradationAction {
    pub max_fps: f32,
    pub disable_hdr: bool,
    pub disable_multi_cam: bool,
    pub pause_recording: bool,
    pub emit_warning: bool,
}

/// Configurable monotonic thermal degradation policy (`Nominal` -> `Fair` -> `Serious` -> `Critical`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ThermalDegradationPolicy {
    pub fair_max_fps: f32,
    pub serious_max_fps: f32,
    pub critical_max_fps: f32,
}

impl Default for ThermalDegradationPolicy {
    #[inline]
    fn default() -> Self {
        Self {
            fair_max_fps: 60.0,
            serious_max_fps: 30.0,
            critical_max_fps: 15.0,
        }
    }
}

impl ThermalDegradationPolicy {
    #[must_use]
    #[inline]
    pub const fn new(fair_max_fps: f32, serious_max_fps: f32, critical_max_fps: f32) -> Self {
        Self {
            fair_max_fps,
            serious_max_fps,
            critical_max_fps,
        }
    }

    /// Evaluates the monotonic degradation action for `state` without ever raising `current_fps`.
    #[must_use]
    #[inline]
    pub fn evaluate(
        &self,
        state: CameraThermalState,
        current_fps: f32,
        hdr_enabled: bool,
        multi_cam_enabled: bool,
        recording: bool,
    ) -> ThermalDegradationAction {
        let safe_fps = if current_fps.is_finite() && current_fps > 0.0 {
            current_fps
        } else {
            30.0
        };
        let fair_cap = if self.fair_max_fps.is_finite() && self.fair_max_fps > 0.0 {
            self.fair_max_fps
        } else {
            60.0
        };
        let serious_cap = if self.serious_max_fps.is_finite() && self.serious_max_fps > 0.0 {
            self.serious_max_fps.min(fair_cap)
        } else {
            30.0f32.min(fair_cap)
        };
        let critical_cap = if self.critical_max_fps.is_finite() && self.critical_max_fps > 0.0 {
            self.critical_max_fps.min(serious_cap)
        } else {
            15.0f32.min(serious_cap)
        };

        match state {
            CameraThermalState::Nominal => ThermalDegradationAction {
                max_fps: safe_fps,
                disable_hdr: false,
                disable_multi_cam: false,
                pause_recording: false,
                emit_warning: false,
            },
            CameraThermalState::Fair => ThermalDegradationAction {
                max_fps: safe_fps.min(fair_cap),
                disable_hdr: false,
                disable_multi_cam: false,
                pause_recording: false,
                emit_warning: false,
            },
            CameraThermalState::Serious => ThermalDegradationAction {
                max_fps: safe_fps.min(serious_cap),
                disable_hdr: hdr_enabled,
                disable_multi_cam: multi_cam_enabled,
                pause_recording: false,
                emit_warning: true,
            },
            CameraThermalState::Critical => ThermalDegradationAction {
                max_fps: safe_fps.min(critical_cap),
                disable_hdr: hdr_enabled,
                disable_multi_cam: multi_cam_enabled,
                pause_recording: recording,
                emit_warning: true,
            },
        }
    }
}

/// Side effects requested by [`InterruptionStateMachine`] on a lifecycle transition.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InterruptionAction {
    pub next_state: CameraSessionState,
    pub pause_capture: bool,
    pub resume_capture: bool,
    pub pause_recording: bool,
    pub resume_recording: bool,
    pub release_hardware: bool,
}

impl InterruptionAction {
    #[inline]
    const fn noop(state: CameraSessionState) -> Self {
        Self {
            next_state: state,
            pause_capture: false,
            resume_capture: false,
            pause_recording: false,
            resume_recording: false,
            release_hardware: false,
        }
    }
}

/// Deterministic pause/resume state machine handling OS camera interruptions cleanly.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InterruptionStateMachine {
    state: CameraSessionState,
    recording: bool,
    was_active_before_interrupt: bool,
    was_recording_before_interrupt: bool,
    last_reason: Option<CameraInterruptionReason>,
}

impl InterruptionStateMachine {
    #[must_use]
    #[inline]
    pub const fn new(active: bool) -> Self {
        Self {
            state: if active {
                CameraSessionState::Active
            } else {
                CameraSessionState::Ready
            },
            recording: false,
            was_active_before_interrupt: active,
            was_recording_before_interrupt: false,
            last_reason: None,
        }
    }

    #[must_use]
    #[inline]
    pub const fn state(&self) -> CameraSessionState {
        self.state
    }

    #[must_use]
    #[inline]
    pub const fn is_recording(&self) -> bool {
        self.recording
    }

    #[must_use]
    #[inline]
    pub const fn last_reason(&self) -> Option<CameraInterruptionReason> {
        self.last_reason
    }

    #[inline]
    pub fn set_active(&mut self, active: bool) -> CameraSessionState {
        if self.state == CameraSessionState::Closed {
            return self.state;
        }
        if self.state == CameraSessionState::Interrupted {
            self.was_active_before_interrupt = active;
            return self.state;
        }
        self.state = if active {
            CameraSessionState::Active
        } else {
            CameraSessionState::Ready
        };
        self.was_active_before_interrupt = active;
        self.state
    }

    #[inline]
    pub fn set_recording(&mut self, recording: bool) {
        if self.state == CameraSessionState::Closed {
            return;
        }
        self.recording = recording;
        if self.state != CameraSessionState::Interrupted {
            self.was_recording_before_interrupt = recording;
        }
    }

    /// Transitions into `Interrupted`, preserving pre-interruption active & recording flags across
    /// duplicate interruption notifications.
    #[must_use]
    pub fn on_interrupted(&mut self, reason: CameraInterruptionReason) -> InterruptionAction {
        if self.state == CameraSessionState::Closed {
            return InterruptionAction::noop(CameraSessionState::Closed);
        }
        let release_hardware = matches!(reason, CameraInterruptionReason::DeviceDisconnected);
        let already_interrupted = self.state == CameraSessionState::Interrupted;
        let was_recording = self.recording;
        if !already_interrupted {
            self.was_active_before_interrupt = self.state == CameraSessionState::Active;
            self.was_recording_before_interrupt = was_recording;
        }
        self.last_reason = Some(reason);
        self.state = CameraSessionState::Interrupted;
        if release_hardware {
            self.recording = false;
            self.was_recording_before_interrupt = false;
        }
        InterruptionAction {
            next_state: CameraSessionState::Interrupted,
            pause_capture: !already_interrupted && self.was_active_before_interrupt,
            resume_capture: false,
            pause_recording: !already_interrupted && was_recording,
            resume_recording: false,
            release_hardware,
        }
    }

    /// Restores pre-interruption capture & recording state (except after `DeviceDisconnected` or
    /// `Closed`, which require explicit re-configuration/re-open).
    #[must_use]
    pub fn on_interruption_ended(&mut self) -> InterruptionAction {
        if self.state != CameraSessionState::Interrupted {
            return InterruptionAction::noop(self.state);
        }
        if matches!(
            self.last_reason,
            Some(CameraInterruptionReason::DeviceDisconnected)
        ) {
            self.state = CameraSessionState::Ready;
            self.was_active_before_interrupt = false;
            self.was_recording_before_interrupt = false;
            self.last_reason = None;
            return InterruptionAction::noop(CameraSessionState::Ready);
        }
        let resume_capture = self.was_active_before_interrupt;
        let resume_recording = self.was_recording_before_interrupt;
        self.state = if resume_capture {
            CameraSessionState::Active
        } else {
            CameraSessionState::Ready
        };
        self.recording = resume_recording;
        self.last_reason = None;
        InterruptionAction {
            next_state: self.state,
            pause_capture: false,
            resume_capture,
            pause_recording: false,
            resume_recording,
            release_hardware: false,
        }
    }

    /// Transitions permanently into `Closed`.
    #[must_use]
    pub fn on_close(&mut self) -> InterruptionAction {
        let was_active = self.state == CameraSessionState::Active;
        let was_rec = self.recording;
        self.state = CameraSessionState::Closed;
        self.recording = false;
        self.was_active_before_interrupt = false;
        self.was_recording_before_interrupt = false;
        InterruptionAction {
            next_state: CameraSessionState::Closed,
            pause_capture: was_active,
            resume_capture: false,
            pause_recording: was_rec,
            resume_recording: false,
            release_hardware: true,
        }
    }
}

/// Default minimum free bytes required to begin a new video recording (100 MiB).
pub const DEFAULT_MIN_START_DISK_BYTES: u64 = CAMERA_MIN_START_DISK_BYTES;
/// Default minimum free bytes below which an active recording auto-stops cleanly (50 MiB).
pub const DEFAULT_MIN_STOP_DISK_BYTES: u64 = CAMERA_MIN_STOP_DISK_BYTES;

/// Decision returned by [`DiskSpacePolicy::should_stop_recording`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiskStopDecision {
    Continue,
    StopDiskFull,
    StopMaxFileSize,
}

/// Pure-Rust disk-space preflight & active-recording auto-stop threshold policy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiskSpacePolicy {
    pub min_start_bytes: u64,
    pub min_stop_bytes: u64,
    pub max_file_size_bytes: u64,
}

impl Default for DiskSpacePolicy {
    #[inline]
    fn default() -> Self {
        Self {
            min_start_bytes: DEFAULT_MIN_START_DISK_BYTES,
            min_stop_bytes: DEFAULT_MIN_STOP_DISK_BYTES,
            max_file_size_bytes: 0,
        }
    }
}

impl DiskSpacePolicy {
    #[must_use]
    #[inline]
    pub const fn new(min_start_bytes: u64, min_stop_bytes: u64, max_file_size_bytes: u64) -> Self {
        let norm_start = if min_start_bytes < min_stop_bytes {
            min_stop_bytes
        } else {
            min_start_bytes
        };
        Self {
            min_start_bytes: norm_start,
            min_stop_bytes,
            max_file_size_bytes,
        }
    }

    /// Preflight check before opening `AVAssetWriter` / `MediaRecorder`.
    #[inline]
    pub const fn can_start_recording(&self, available_bytes: u64) -> Result<(), CameraErrorCode> {
        if available_bytes < self.min_start_bytes {
            Err(CameraErrorCode::DiskFull)
        } else {
            Ok(())
        }
    }

    /// Checks whether an active recording must stop due to low volume space or `max_file_size_bytes`.
    #[must_use]
    #[inline]
    pub const fn should_stop_recording(
        &self,
        available_bytes: u64,
        bytes_written: u64,
    ) -> DiskStopDecision {
        if available_bytes < self.min_stop_bytes {
            return DiskStopDecision::StopDiskFull;
        }
        if self.max_file_size_bytes > 0 && bytes_written >= self.max_file_size_bytes {
            return DiskStopDecision::StopMaxFileSize;
        }
        DiskStopDecision::Continue
    }

    /// Estimates remaining recording duration in milliseconds given combined video+audio bitrate.
    #[must_use]
    #[inline]
    pub const fn estimated_remaining_ms(
        &self,
        available_bytes: u64,
        video_bitrate_bps: u32,
        audio_bitrate_bps: u32,
    ) -> Option<u64> {
        let total_bps = (video_bitrate_bps as u128) + (audio_bitrate_bps as u128);
        if total_bps == 0 {
            return None;
        }
        let usable_bytes = available_bytes.saturating_sub(self.min_stop_bytes) as u128;
        let bits_ms = usable_bytes.saturating_mul(8_000);
        let ms = bits_ms / total_bps;
        Some(if ms > u64::MAX as u128 {
            u64::MAX
        } else {
            ms as u64
        })
    }
}

/// Minimum supported white-balance color temperature in Kelvin.
pub const MIN_WB_TEMPERATURE_K: f32 = CAMERA_MIN_WB_TEMPERATURE_K as f32;
/// Maximum supported white-balance color temperature in Kelvin.
pub const MAX_WB_TEMPERATURE_K: f32 = CAMERA_MAX_WB_TEMPERATURE_K as f32;
/// Minimum supported white-balance green/magenta tint offset.
pub const MIN_WB_TINT: f32 = -(CAMERA_MAX_WB_TINT_ABS as f32);
/// Maximum supported white-balance green/magenta tint offset.
pub const MAX_WB_TINT: f32 = CAMERA_MAX_WB_TINT_ABS as f32;
/// Minimum allowed zoom ramp rate (powers-of-two per second).
pub const MIN_ZOOM_RAMP_RATE: f32 = (CAMERA_MIN_ZOOM_RAMP_RATE_TENTHS as f32) / 10.0;
/// Maximum allowed zoom ramp rate (powers-of-two per second).
pub const MAX_ZOOM_RAMP_RATE: f32 = (CAMERA_MAX_ZOOM_RAMP_RATE_TENTHS as f32) / 10.0;

/// Validated & device-clamped manual exposure pair.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClampedManualExposure {
    pub iso: f32,
    pub duration_ns: u64,
}

/// Validated & clamped white-balance parameters.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClampedWhiteBalance {
    pub mode: CameraWhiteBalanceMode,
    pub temperature_k: f32,
    pub tint: f32,
}

/// Validated & device-clamped smooth zoom ramp parameters.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClampedZoomRamp {
    pub zoom: f32,
    pub rate: f32,
}

/// Validates and clamps manual ISO + shutter duration against `device`'s hardware 3A ranges.
#[inline]
pub fn validate_and_clamp_manual_exposure(
    iso: f32,
    duration_ns: u64,
    device: &CameraDeviceInfo,
) -> Result<ClampedManualExposure, ServiceError> {
    if !iso.is_finite() || iso <= 0.0 || duration_ns == 0 {
        return Err(ServiceError::InvalidArg(
            "manual exposure iso and duration_ns must be finite and > 0".into(),
        ));
    }
    if !device.supports_manual_3a {
        return Err(ServiceError::Unsupported);
    }
    let min_iso = if device.min_iso.is_finite() && device.min_iso > 0.0 {
        device.min_iso
    } else {
        1.0
    };
    let max_iso = if device.max_iso.is_finite() && device.max_iso >= min_iso {
        device.max_iso
    } else {
        min_iso
    };
    let min_dur = device.min_exposure_duration_ns.max(1);
    let max_dur = device.max_exposure_duration_ns.max(min_dur);
    Ok(ClampedManualExposure {
        iso: iso.clamp(min_iso, max_iso),
        duration_ns: duration_ns.clamp(min_dur, max_dur),
    })
}

/// Validates and clamps white-balance mode, Kelvin temperature, and tint against `device`.
#[inline]
pub fn validate_and_clamp_white_balance(
    mode: CameraWhiteBalanceMode,
    temperature_k: f32,
    tint: f32,
    device: &CameraDeviceInfo,
) -> Result<ClampedWhiteBalance, ServiceError> {
    if !temperature_k.is_finite() || !tint.is_finite() {
        return Err(ServiceError::InvalidArg(
            "white balance temperature_k and tint must be finite".into(),
        ));
    }
    if mode == CameraWhiteBalanceMode::Manual {
        if temperature_k <= 0.0 {
            return Err(ServiceError::InvalidArg(
                "manual white balance temperature_k must be > 0".into(),
            ));
        }
        if !device.supports_wb_gains {
            return Err(ServiceError::Unsupported);
        }
    }
    Ok(ClampedWhiteBalance {
        mode,
        temperature_k: temperature_k.clamp(MIN_WB_TEMPERATURE_K, MAX_WB_TEMPERATURE_K),
        tint: tint.clamp(MIN_WB_TINT, MAX_WB_TINT),
    })
}

/// Validates and clamps zoom ramp target and rate against `device` zoom limits.
#[inline]
pub fn validate_and_clamp_zoom_ramp(
    zoom: f32,
    rate: f32,
    device: &CameraDeviceInfo,
) -> Result<ClampedZoomRamp, ServiceError> {
    if !zoom.is_finite() || zoom <= 0.0 || !rate.is_finite() || rate <= 0.0 {
        return Err(ServiceError::InvalidArg(
            "zoom ramp target and rate must be finite and > 0".into(),
        ));
    }
    Ok(ClampedZoomRamp {
        zoom: clamp_zoom(zoom, device),
        rate: rate.clamp(MIN_ZOOM_RAMP_RATE, MAX_ZOOM_RAMP_RATE),
    })
}

/// Default lossy compression quality (`1..=100`) when [`crate::SnapshotOptions::quality`] is `0`.
pub const DEFAULT_SNAPSHOT_QUALITY: u8 = CAMERA_DEFAULT_SNAPSHOT_QUALITY;

/// Normalizes a requested snapshot quality (`0` -> [`DEFAULT_SNAPSHOT_QUALITY`], `> 100` -> `100`).
#[must_use]
#[inline]
pub const fn normalize_snapshot_quality(quality: u8) -> u8 {
    if quality == 0 {
        DEFAULT_SNAPSHOT_QUALITY
    } else if quality > 100 {
        100
    } else {
        quality
    }
}
