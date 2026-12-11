//! Camera lifecycle rules that behave the same on Apple, Android, Web, Windows, and Linux:
//! lowering frame rate when the device runs hot, pausing and resuming when the OS interrupts the
//! camera, checking free disk space for recordings, and validating manual exposure,
//! white-balance, and zoom-ramp values.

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
    /// Highest frame rate to run at, in frames per second, e.g. `30.0`. Never above the current
    /// frame rate.
    pub max_fps: f32,
    /// `true` if HDR should be turned off.
    pub disable_hdr: bool,
    /// `true` if multi-camera capture should be turned off.
    pub disable_multi_cam: bool,
    /// `true` if an active video recording should be paused.
    pub pause_recording: bool,
    /// `true` if the app should tell the user the device is getting hot.
    pub emit_warning: bool,
}

/// Frame-rate caps applied as the device heats up (`Nominal`, `Fair`, `Serious`, `Critical`).
/// Caps never increase as the state gets worse. A cap that is not a positive finite number falls
/// back to its default.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ThermalDegradationPolicy {
    /// Frame-rate cap in `Fair` state, in frames per second. Default `60.0`.
    pub fair_max_fps: f32,
    /// Frame-rate cap in `Serious` state, in frames per second. Default `30.0`.
    pub serious_max_fps: f32,
    /// Frame-rate cap in `Critical` state, in frames per second. Default `15.0`.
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
    /// Creates a policy with the given caps in frames per second, e.g. `new(60.0, 30.0, 15.0)`.
    #[must_use]
    #[inline]
    pub const fn new(fair_max_fps: f32, serious_max_fps: f32, critical_max_fps: f32) -> Self {
        Self {
            fair_max_fps,
            serious_max_fps,
            critical_max_fps,
        }
    }

    /// Returns what to change for thermal `state`. `current_fps` is the frame rate now (a value
    /// that is not positive and finite counts as `30.0`); the result never raises it.
    /// `hdr_enabled`, `multi_cam_enabled` and `recording` say what is currently on.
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
    /// Session state after the transition.
    pub next_state: CameraSessionState,
    /// `true` if the app should stop capturing frames now.
    pub pause_capture: bool,
    /// `true` if the app should start capturing frames again.
    pub resume_capture: bool,
    /// `true` if the app should pause the video recording.
    pub pause_recording: bool,
    /// `true` if the app should resume the video recording.
    pub resume_recording: bool,
    /// `true` if the app should release the camera device, e.g. after it was unplugged or the
    /// session closed.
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

/// Tracks a camera session through OS interruptions (phone call, app in background, camera
/// unplugged) and tells you when to pause and resume capture and recording.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InterruptionStateMachine {
    state: CameraSessionState,
    recording: bool,
    was_active_before_interrupt: bool,
    was_recording_before_interrupt: bool,
    last_reason: Option<CameraInterruptionReason>,
}

impl InterruptionStateMachine {
    /// Creates a tracker. `active` is `true` if the session is already capturing (starts as
    /// `Active`), `false` for `Ready`.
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

    /// Current session state.
    #[must_use]
    #[inline]
    pub const fn state(&self) -> CameraSessionState {
        self.state
    }

    /// `true` while a video recording is in progress (and not dropped by an interruption).
    #[must_use]
    #[inline]
    pub const fn is_recording(&self) -> bool {
        self.recording
    }

    /// Why the session was last interrupted, or `None` if it is not interrupted.
    #[must_use]
    #[inline]
    pub const fn last_reason(&self) -> Option<CameraInterruptionReason> {
        self.last_reason
    }

    /// Records that capture started (`true`) or stopped (`false`) and returns the new state.
    /// While interrupted or closed the state does not change; during an interruption the value
    /// is remembered for when it ends.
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

    /// Records that a video recording started (`true`) or stopped (`false`). Ignored once the
    /// session is closed.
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

    /// Moves into `Interrupted` and remembers whether capture and recording were running. A repeated
    /// interruption keeps what was remembered the first time.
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

    /// Ends an interruption and resumes whatever was running before it. After
    /// `DeviceDisconnected` nothing resumes and the state becomes `Ready`; reopen the camera
    /// yourself. Does nothing if the session is not interrupted.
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

    /// Closes the session for good. The action asks you to pause anything running and release
    /// the camera.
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
    /// Keep recording.
    Continue,
    /// Stop: free space fell below the stop threshold.
    StopDiskFull,
    /// Stop: the file reached the maximum file size.
    StopMaxFileSize,
}

/// Free-space limits for video recording: how much is needed to start, when to stop, and an
/// optional file size cap.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiskSpacePolicy {
    /// Free bytes needed to start a recording, e.g. `100 * 1024 * 1024`.
    pub min_start_bytes: u64,
    /// A running recording stops when free bytes drop below this, e.g. `50 * 1024 * 1024`.
    pub min_stop_bytes: u64,
    /// Largest recording file in bytes. `0` means no limit.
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
    /// Creates a policy. If `min_start_bytes` is below `min_stop_bytes` it is raised to match.
    /// Pass `0` for `max_file_size_bytes` for no file size limit.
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

    /// Checks before starting a recording that `available_bytes` of free space is enough.
    /// Returns `Err(CameraErrorCode::DiskFull)` if it is not.
    #[inline]
    pub const fn can_start_recording(&self, available_bytes: u64) -> Result<(), CameraErrorCode> {
        if available_bytes < self.min_start_bytes {
            Err(CameraErrorCode::DiskFull)
        } else {
            Ok(())
        }
    }

    /// Checks a running recording: `available_bytes` is the free space left and `bytes_written`
    /// the size of the file so far. Low free space is checked before the file size limit.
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

    /// Estimates how many milliseconds can still be recorded before reaching the stop threshold,
    /// given the video and audio bitrates in bits per second, e.g. `8_000_000` and `128_000`.
    /// Returns `None` if both bitrates are `0`.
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

/// Manual exposure values adjusted to what the device supports.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClampedManualExposure {
    /// Sensor sensitivity (ISO), e.g. `400.0`.
    pub iso: f32,
    /// Shutter time in nanoseconds, e.g. `8_333_333` for 1/120 s.
    pub duration_ns: u64,
}

/// White-balance settings adjusted to the supported ranges.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClampedWhiteBalance {
    /// White-balance mode as requested.
    pub mode: CameraWhiteBalanceMode,
    /// Color temperature in Kelvin, e.g. `5600.0`.
    pub temperature_k: f32,
    /// Green/magenta tint offset, e.g. `0.0` for neutral.
    pub tint: f32,
}

/// Smooth zoom settings adjusted to what the device supports.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClampedZoomRamp {
    /// Target zoom factor, e.g. `2.0`.
    pub zoom: f32,
    /// How fast to zoom, in powers of two per second, e.g. `1.0`.
    pub rate: f32,
}

/// Checks manual ISO and shutter time and clamps them to `device`'s supported ranges. Fails with
/// `InvalidArg` if `iso` or `duration_ns` is not positive and finite, and with `Unsupported` if
/// the device has no manual exposure.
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

/// Checks white-balance values and clamps temperature and tint to the supported ranges. Fails
/// with `InvalidArg` for non-finite values (or a non-positive temperature in `Manual` mode), and
/// with `Unsupported` if `Manual` is requested on a device without white-balance gains.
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

/// Checks a smooth zoom request. `zoom` is clamped to `device`'s zoom range and `rate` to
/// [`MIN_ZOOM_RAMP_RATE`]..=[`MAX_ZOOM_RAMP_RATE`]. Fails with `InvalidArg` if either is not
/// positive and finite.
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
