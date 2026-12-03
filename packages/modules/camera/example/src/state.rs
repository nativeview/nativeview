//! Reactive state signals, lifecycle guards, and pure formatting/cycling helpers.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use dioxus_signals::{ReadableExt, Signal, SyncStorage, WritableExt};
use nve_abi::{LocalAsyncTable, NveDirectHostEnv};
use nve_camera::{
    CameraCapabilities, CameraDeviceInfo, CameraDimensions, CameraErrorCode, CameraFlashMode,
    CameraFormatInfo, CameraInterruptionReason, CameraLensKind, CameraMirrorMode,
    CameraOrientationLock, CameraPermissionState, CameraPhotoQualityPrioritization,
    CameraPosition, CameraResizeMode, CameraSessionConfig, CameraSessionState,
    CameraStabilizationMode, CameraThermalState, CameraTorchMode, CameraWhiteBalanceMode,
    CapturedPhoto, DirectCameraClient, ImageSampling, PhotoCaptureFormat, RecordedVideo,
};
use nve_dioxus::DirectHostHandle;

static OUTPUT_SEQ: AtomicU64 = AtomicU64::new(1);

pub const RESIZE_RING: [CameraResizeMode; 3] = [
    CameraResizeMode::Cover,
    CameraResizeMode::Contain,
    CameraResizeMode::Fill,
];

pub const MIRROR_RING: [CameraMirrorMode; 3] = [
    CameraMirrorMode::Auto,
    CameraMirrorMode::Always,
    CameraMirrorMode::Never,
];

pub const ORIENTATION_RING: [CameraOrientationLock; 3] = [
    CameraOrientationLock::Auto,
    CameraOrientationLock::Portrait,
    CameraOrientationLock::LandscapeLeft,
];

pub const SAMPLING_RING: [ImageSampling; 4] = [
    ImageSampling::Auto,
    ImageSampling::High,
    ImageSampling::Linear,
    ImageSampling::Nearest,
];

pub const fn sampling_label(mode: ImageSampling) -> &'static str {
    match mode {
        ImageSampling::Auto => "Auto",
        ImageSampling::Nearest => "Nearest",
        ImageSampling::Linear => "Linear",
        ImageSampling::High => "High",
    }
}

pub const PHOTO_FORMAT_RING: [PhotoCaptureFormat; 5] = [
    PhotoCaptureFormat::Jpeg,
    PhotoCaptureFormat::Heif,
    PhotoCaptureFormat::RawDng,
    PhotoCaptureFormat::AppleProRaw,
    PhotoCaptureFormat::RawPlusJpeg,
];

pub const FLASH_RING: [CameraFlashMode; 3] = [
    CameraFlashMode::Auto,
    CameraFlashMode::On,
    CameraFlashMode::Off,
];

pub const TORCH_RING: [CameraTorchMode; 3] = [
    CameraTorchMode::Off,
    CameraTorchMode::On,
    CameraTorchMode::Auto,
];

/// Advances `cur` to the next entry in `ring`, wrapping back to index 0.
pub fn cycle_in_ring<T: Copy + PartialEq>(cur: T, ring: &[T]) -> T {
    let idx = ring.iter().position(|&item| item == cur).unwrap_or(0);
    ring[(idx + 1) % ring.len()]
}

type SavedDirectEnv = (NveDirectHostEnv, Arc<LocalAsyncTable>);

/// Shared lifecycle guards owned across async camera callbacks and `use_drop` teardown.
#[derive(Clone)]
pub struct CameraLifetime {
    pub mounted: Arc<AtomicBool>,
    pub epoch: Arc<AtomicU64>,
    pub active_session_id: Arc<AtomicU32>,
    pub last_host_env: Arc<Mutex<Option<SavedDirectEnv>>>,
    pub pending_requests: Arc<Mutex<Vec<u64>>>,
    pub last_photo_url: Arc<Mutex<Option<String>>>,
    pub last_video_url: Arc<Mutex<Option<String>>>,
}

impl Default for CameraLifetime {
    fn default() -> Self {
        Self::new()
    }
}

impl CameraLifetime {
    pub fn new() -> Self {
        Self {
            mounted: Arc::new(AtomicBool::new(true)),
            epoch: Arc::new(AtomicU64::new(0)),
            active_session_id: Arc::new(AtomicU32::new(0)),
            last_host_env: Arc::new(Mutex::new(None)),
            pending_requests: Arc::new(Mutex::new(Vec::new())),
            last_photo_url: Arc::new(Mutex::new(None)),
            last_video_url: Arc::new(Mutex::new(None)),
        }
    }

    pub fn remember_host(&self, host: &DirectHostHandle) {
        if let Some(env) = host.peek_env() {
            *self
                .last_host_env
                .lock()
                .unwrap_or_else(|e| e.into_inner()) = Some((env, Arc::clone(host.local_async())));
        }
    }

    pub fn set_active_session(&self, sid: u32) {
        self.active_session_id.store(sid, Ordering::Release);
    }

    pub fn active_session(&self) -> u32 {
        self.active_session_id.load(Ordering::Acquire)
    }

    pub fn is_session_current(&self, expected_epoch: u64, expected_sid: u32) -> bool {
        self.mounted.load(Ordering::Acquire)
            && self.epoch.load(Ordering::Acquire) == expected_epoch
            && self.active_session() == expected_sid
    }

    pub fn track_request(&self, req_id: Option<u64>) {
        if let Some(id) = req_id {
            self.pending_requests
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push(id);
        }
    }

    pub fn untrack_request(&self, req_id: u64) {
        self.pending_requests
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .retain(|&id| id != req_id);
    }

    pub fn cancel_all_and_release(&self, host: &DirectHostHandle, signal_sid: u32) {
        self.mounted.store(false, Ordering::Release);
        self.epoch.fetch_add(1, Ordering::AcqRel);
        let active_sid = if signal_sid != 0 {
            self.active_session_id.swap(0, Ordering::AcqRel);
            signal_sid
        } else {
            self.active_session_id.swap(0, Ordering::AcqRel)
        };
        let pending: Vec<u64> = {
            let mut guard = self
                .pending_requests
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            core::mem::take(&mut *guard)
        };
        let env_pair = host
            .peek_env()
            .map(|env| (env, Arc::clone(host.local_async())))
            .or_else(|| {
                self.last_host_env
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .take()
            });
        if let Some((env, local_async)) = env_pair {
            // SAFETY: `env` resolves through generation-safe target lookup and returns `None`
            // cleanly if the host binding has already been deactivated.
            if let Some(client) = unsafe { DirectCameraClient::from_env(env, local_async) } {
                for req_id in pending {
                    client.cancel(req_id);
                }
                if active_sid != 0 {
                    let _ = client.close_session(active_sid);
                }
            }
        }
        swap_blob_slot(&self.last_photo_url, None);
        swap_blob_slot(&self.last_video_url, None);
    }
}

impl PartialEq for CameraLifetime {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.mounted, &other.mounted)
    }
}

/// Complete reactive state bundle for [`crate::CameraDemoApp`].
#[derive(Clone, Copy, PartialEq)]
pub struct CameraDemoSignals {
    pub capabilities: Signal<Option<CameraCapabilities>, SyncStorage>,
    pub permission: Signal<CameraPermissionState, SyncStorage>,
    pub devices: Signal<Vec<CameraDeviceInfo>, SyncStorage>,
    pub formats: Signal<Vec<CameraFormatInfo>, SyncStorage>,
    pub selected_device_idx: Signal<usize, SyncStorage>,
    pub selected_format_id: Signal<Option<u32>, SyncStorage>,
    pub selected_max_photo_dims: Signal<Option<CameraDimensions>, SyncStorage>,
    pub photo_quality_prioritization: Signal<CameraPhotoQualityPrioritization, SyncStorage>,
    pub photo_quality: Signal<u8, SyncStorage>,
    pub session_id: Signal<u32, SyncStorage>,
    pub session_state: Signal<CameraSessionState, SyncStorage>,
    pub stream_paused: Signal<bool, SyncStorage>,
    pub is_recording: Signal<bool, SyncStorage>,
    pub recording_paused: Signal<bool, SyncStorage>,
    pub recording_starting: Signal<bool, SyncStorage>,
    pub recording_stopping: Signal<bool, SyncStorage>,
    pub recording_hdr: Signal<bool, SyncStorage>,
    pub recording_audio: Signal<bool, SyncStorage>,
    pub photo_format: Signal<PhotoCaptureFormat, SyncStorage>,
    pub photo_flash: Signal<CameraFlashMode, SyncStorage>,
    pub preserve_exif: Signal<bool, SyncStorage>,
    pub zoom_factor: Signal<f32, SyncStorage>,
    pub zoom_ramping: Signal<bool, SyncStorage>,
    pub torch_mode: Signal<CameraTorchMode, SyncStorage>,
    pub exposure_ev: Signal<f32, SyncStorage>,
    pub wb_mode: Signal<CameraWhiteBalanceMode, SyncStorage>,
    pub wb_label: Signal<String, SyncStorage>,
    pub locked_3a: Signal<bool, SyncStorage>,
    pub fit_mode: Signal<CameraResizeMode, SyncStorage>,
    pub mirror_mode: Signal<CameraMirrorMode, SyncStorage>,
    pub orientation_lock: Signal<CameraOrientationLock, SyncStorage>,
    pub sampling_mode: Signal<ImageSampling, SyncStorage>,
    pub thermal_state: Signal<CameraThermalState, SyncStorage>,
    pub status_line: Signal<String, SyncStorage>,
    pub event_line: Signal<String, SyncStorage>,
    pub photo_summary: Signal<String, SyncStorage>,
    pub recording_summary: Signal<String, SyncStorage>,
}

fn new_sync<T: Send + Sync + 'static>(val: T) -> Signal<T, SyncStorage> {
    Signal::<T, SyncStorage>::new_maybe_sync(val)
}

impl CameraDemoSignals {
    pub fn use_init() -> Self {
        dioxus_core::use_hook(|| Self {
            capabilities: new_sync(None),
            permission: new_sync(CameraPermissionState::NotDetermined),
            devices: new_sync(Vec::new()),
            formats: new_sync(Vec::new()),
            selected_device_idx: new_sync(0),
            selected_format_id: new_sync(None),
            selected_max_photo_dims: new_sync(None),
            photo_quality_prioritization: new_sync(CameraPhotoQualityPrioritization::Balanced),
            photo_quality: new_sync(92),
            session_id: new_sync(0),
            session_state: new_sync(CameraSessionState::Idle),
            stream_paused: new_sync(false),
            is_recording: new_sync(false),
            recording_paused: new_sync(false),
            recording_starting: new_sync(false),
            recording_stopping: new_sync(false),
            recording_hdr: new_sync(false),
            recording_audio: new_sync(true),
            photo_format: new_sync(PhotoCaptureFormat::Jpeg),
            photo_flash: new_sync(CameraFlashMode::Auto),
            preserve_exif: new_sync(true),
            zoom_factor: new_sync(1.0),
            zoom_ramping: new_sync(false),
            torch_mode: new_sync(CameraTorchMode::Off),
            exposure_ev: new_sync(0.0),
            wb_mode: new_sync(CameraWhiteBalanceMode::Auto),
            wb_label: new_sync("WB: Auto".to_owned()),
            locked_3a: new_sync(false),
            fit_mode: new_sync(CameraResizeMode::Cover),
            mirror_mode: new_sync(CameraMirrorMode::Auto),
            orientation_lock: new_sync(CameraOrientationLock::Auto),
            sampling_mode: new_sync(ImageSampling::Auto),
            thermal_state: new_sync(CameraThermalState::Nominal),
            status_line: new_sync("Idle — press Start Camera to begin live preview".to_owned()),
            event_line: new_sync(
                "Events: listening for session, thermal, interruption & error telemetry".to_owned(),
            ),
            photo_summary: new_sync("Photo: none captured yet".to_owned()),
            recording_summary: new_sync("Video: idle".to_owned()),
        })
    }

    pub fn active_device(&self) -> Option<CameraDeviceInfo> {
        let list = self.devices.read();
        if list.is_empty() {
            return None;
        }
        let idx = (*self.selected_device_idx.read()) % list.len();
        list.get(idx).cloned()
    }

    pub fn set_status(&mut self, msg: impl Into<String>) {
        let _ = self.status_line.try_write().map(|mut w| *w = msg.into());
    }

    pub fn set_event(&mut self, msg: impl Into<String>) {
        let _ = self.event_line.try_write().map(|mut w| *w = msg.into());
    }

    pub fn reset_transient_session_flags(&mut self) {
        let _ = self.stream_paused.try_write().map(|mut w| *w = false);
        let _ = self.is_recording.try_write().map(|mut w| *w = false);
        let _ = self.recording_paused.try_write().map(|mut w| *w = false);
        let _ = self.recording_starting.try_write().map(|mut w| *w = false);
        let _ = self.recording_stopping.try_write().map(|mut w| *w = false);
        let _ = self.zoom_ramping.try_write().map(|mut w| *w = false);
    }
}

pub fn invoke_camera<R>(
    host: &DirectHostHandle,
    op: impl FnOnce(&DirectCameraClient) -> R,
) -> Option<R> {
    let env = host.peek_env()?;
    // SAFETY: `env` stays valid while bound by the active host runtime.
    let client = unsafe { DirectCameraClient::from_env(env, Arc::clone(host.local_async())) }?;
    Some(op(&client))
}

pub fn swap_blob_slot(slot: &Mutex<Option<String>>, next_url: Option<String>) {
    let previous = {
        let mut guard = slot.lock().unwrap_or_else(|e| e.into_inner());
        core::mem::replace(&mut *guard, next_url)
    };
    if let Some(old_url) = previous {
        release_web_url(&old_url);
    }
}

pub fn release_web_url(url: &str) {
    #[cfg(feature = "web")]
    nve_camera_web::revoke_object_url(url);
    #[cfg(not(feature = "web"))]
    let _ = url;
}

pub const fn photo_format_meta(fmt: PhotoCaptureFormat) -> (&'static str, &'static str) {
    match fmt {
        PhotoCaptureFormat::Jpeg => ("JPEG", "jpg"),
        PhotoCaptureFormat::Heif => ("HEIF", "heic"),
        PhotoCaptureFormat::RawDng => ("RAW DNG", "dng"),
        PhotoCaptureFormat::AppleProRaw => ("ProRAW", "dng"),
        PhotoCaptureFormat::RawPlusJpeg => ("RAW+JPEG", "jpg"),
    }
}

pub const fn photo_format_label(fmt: PhotoCaptureFormat) -> &'static str {
    photo_format_meta(fmt).0
}

pub const fn photo_extension(fmt: PhotoCaptureFormat) -> &'static str {
    photo_format_meta(fmt).1
}

pub const fn flash_label(mode: CameraFlashMode) -> &'static str {
    match mode {
        CameraFlashMode::Off => "Off",
        CameraFlashMode::On => "On",
        CameraFlashMode::Auto => "Auto",
    }
}

pub const fn torch_label(mode: CameraTorchMode) -> &'static str {
    match mode {
        CameraTorchMode::Off => "Off",
        CameraTorchMode::On => "On",
        CameraTorchMode::Auto => "Auto",
    }
}

pub const fn orientation_label(lock: CameraOrientationLock) -> &'static str {
    match lock {
        CameraOrientationLock::Auto => "Auto",
        CameraOrientationLock::Portrait => "Portrait",
        CameraOrientationLock::LandscapeLeft | CameraOrientationLock::LandscapeRight => "Landscape",
        CameraOrientationLock::PortraitUpsideDown => "Portrait 180",
    }
}

pub const fn permission_label(state: CameraPermissionState) -> &'static str {
    match state {
        CameraPermissionState::NotDetermined => "Not Determined",
        CameraPermissionState::Granted => "Granted",
        CameraPermissionState::Denied => "Denied",
        CameraPermissionState::Restricted => "Restricted",
    }
}

pub const fn position_label(pos: CameraPosition) -> &'static str {
    match pos {
        CameraPosition::Back => "Back",
        CameraPosition::Front => "Front",
        CameraPosition::External => "External",
        CameraPosition::Unknown => "Unknown",
    }
}

pub const fn lens_label(kind: CameraLensKind) -> &'static str {
    match kind {
        CameraLensKind::Wide => "Wide",
        CameraLensKind::UltraWide => "Ultra-Wide",
        CameraLensKind::Telephoto => "Telephoto",
        CameraLensKind::Dual => "Dual",
        CameraLensKind::DualWide => "Dual Wide",
        CameraLensKind::Triple => "Triple",
        CameraLensKind::TrueDepth => "TrueDepth",
        CameraLensKind::External => "External",
        CameraLensKind::Unknown => "Unknown",
    }
}

pub const fn session_state_label(state: CameraSessionState) -> &'static str {
    match state {
        CameraSessionState::Idle => "Idle",
        CameraSessionState::Ready => "Ready",
        CameraSessionState::Active => "Active",
        CameraSessionState::Interrupted => "Interrupted",
        CameraSessionState::Closed => "Closed",
    }
}

pub const fn interruption_label(reason: CameraInterruptionReason) -> &'static str {
    match reason {
        CameraInterruptionReason::Backgrounded => "Backgrounded",
        CameraInterruptionReason::InUseByAnotherClient => "In Use By Another Client",
        CameraInterruptionReason::AudioDeviceInUse => "Audio Device In Use",
        CameraInterruptionReason::SystemPressure => "System Pressure",
        CameraInterruptionReason::DeviceDisconnected => "Device Disconnected",
        CameraInterruptionReason::Unknown => "Unknown",
    }
}

pub const fn thermal_label(state: CameraThermalState) -> &'static str {
    match state {
        CameraThermalState::Nominal => "Nominal",
        CameraThermalState::Fair => "Fair",
        CameraThermalState::Serious => "Serious",
        CameraThermalState::Critical => "Critical",
    }
}

/// Decodes structured `CameraErrorCode` values (`DiskFull = 1001`, etc.) for status banners.
pub fn format_camera_error(session_id: u32, code: u32, message: &str) -> String {
    let kind = match CameraErrorCode::try_from_u32(code) {
        Some(CameraErrorCode::DiskFull) => "DiskFull(1001)".to_owned(),
        Some(CameraErrorCode::ThermalShutdown) => "ThermalShutdown(1002)".to_owned(),
        Some(CameraErrorCode::HardwareDisconnected) => "HardwareDisconnected(1003)".to_owned(),
        Some(CameraErrorCode::UnsupportedFormat) => "UnsupportedFormat(1004)".to_owned(),
        Some(CameraErrorCode::ManualControlUnsupported) => {
            "ManualControlUnsupported(1005)".to_owned()
        }
        None => format!("Code({code})"),
    };
    format!("Error [session #{session_id}] {kind}: {message}")
}

/// Formats shutter duration in nanoseconds as human-readable `1/120s` or `250ms`.
pub fn format_shutter_ns(ns: u64) -> String {
    if ns == 0 {
        return "auto".to_owned();
    }
    if ns < 500_000_000 {
        let denom = (1_000_000_000u64 / ns.max(1)).max(1);
        format!("1/{denom}s")
    } else {
        format!("{:.2}s", (ns as f64) / 1_000_000_000.0)
    }
}

pub fn format_captured_photo(photo: &CapturedPhoto) -> String {
    let exif = if photo.iso > 0.0 || photo.exposure_duration_ns > 0 {
        format!(
            "ISO {:.0} · {} · f/{:.1} · {:.0}mm",
            photo.iso,
            format_shutter_ns(photo.exposure_duration_ns),
            photo.aperture_f_number,
            photo.focal_length_mm,
        )
    } else {
        "EXIF stripped".to_owned()
    };
    let raw_part = match &photo.raw_file_path {
        Some(raw) if raw != &photo.file_path => format!(" · RAW: {raw}"),
        _ => String::new(),
    };
    format!(
        "Photo: {}x{} · {}° · {} · {}{}",
        photo.width, photo.height, photo.orientation_deg, exif, photo.file_path, raw_part
    )
}

pub struct SnapshotTimer {
    #[cfg(not(target_arch = "wasm32"))]
    started: std::time::Instant,
    #[cfg(target_arch = "wasm32")]
    started_ms: f64,
}

impl SnapshotTimer {
    pub fn start() -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        {
            Self {
                started: std::time::Instant::now(),
            }
        }
        #[cfg(target_arch = "wasm32")]
        {
            Self {
                started_ms: Self::wasm_now_ms(),
            }
        }
    }

    pub fn elapsed_ms(&self) -> f64 {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.started.elapsed().as_secs_f64() * 1000.0
        }
        #[cfg(target_arch = "wasm32")]
        {
            (Self::wasm_now_ms() - self.started_ms).max(0.0)
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn wasm_now_ms() -> f64 {
        #[cfg(feature = "web")]
        {
            web_sys::window()
                .and_then(|w| w.performance())
                .map_or(0.0, |p| p.now())
        }
        #[cfg(not(feature = "web"))]
        {
            0.0
        }
    }
}

pub fn format_captured_snapshot(photo: &CapturedPhoto, elapsed_ms: f64) -> String {
    format!(
        "Snapshot ({elapsed_ms:.1} ms): {}x{} · {}° · {}",
        photo.width, photo.height, photo.orientation_deg, photo.file_path
    )
}

pub fn next_snapshot_output_path(fmt: PhotoCaptureFormat) -> Option<String> {
    #[cfg(target_arch = "wasm32")]
    {
        let _ = fmt;
        None
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let ext = match fmt {
            PhotoCaptureFormat::Heif => "heic",
            _ => "jpg",
        };
        let seq = OUTPUT_SEQ.fetch_add(1, Ordering::Relaxed);
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis());
        let path = std::env::temp_dir().join(format!("nve-camera-snapshot-{ts}-{seq}.{ext}"));
        Some(path.to_string_lossy().into_owned())
    }
}

pub fn format_recorded_video(video: &RecordedVideo) -> String {
    let audio = if video.has_audio { "audio" } else { "silent" };
    format!(
        "Video: {}ms · {} B · {}x{} ({}) · {}",
        video.duration_ms, video.bytes_written, video.width, video.height, audio, video.file_path
    )
}

pub fn next_photo_output_path(fmt: PhotoCaptureFormat) -> Option<String> {
    #[cfg(target_arch = "wasm32")]
    {
        let _ = fmt;
        None
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let seq = OUTPUT_SEQ.fetch_add(1, Ordering::Relaxed);
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis());
        let path = std::env::temp_dir()
            .join(format!("nve-camera-photo-{ts}-{seq}.{}", photo_extension(fmt)));
        Some(path.to_string_lossy().into_owned())
    }
}

pub fn next_video_output_path() -> String {
    #[cfg(target_arch = "wasm32")]
    {
        let seq = OUTPUT_SEQ.fetch_add(1, Ordering::Relaxed);
        format!("nve-camera-demo-{seq}.webm")
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let seq = OUTPUT_SEQ.fetch_add(1, Ordering::Relaxed);
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis());
        std::env::temp_dir()
            .join(format!("nve-camera-demo-{ts}-{seq}.mp4"))
            .to_string_lossy()
            .into_owned()
    }
}

pub fn build_session_config(
    device: Option<&CameraDeviceInfo>,
    signals: CameraDemoSignals,
) -> CameraSessionConfig {
    let selected_fmt_id = *signals.selected_format_id.read();
    let target_fps = selected_fmt_id
        .and_then(|id| {
            signals
                .formats
                .read()
                .iter()
                .find(|f| f.format_id == id)
                .map(|f| f.max_fps)
        })
        .unwrap_or(30.0);
    CameraSessionConfig {
        device_id: device.map(|d| d.id.clone()).unwrap_or_default(),
        position: device.map_or(CameraPosition::Front, |d| d.position),
        lens_kind: device.map_or(CameraLensKind::Wide, |d| d.lens_kind),
        format_id: selected_fmt_id,
        constraints: Vec::new(),
        enable_photo: true,
        enable_video: true,
        enable_audio: *signals.recording_audio.read(),
        enable_frame_processor: true,
        target_fps,
        zoom: *signals.zoom_factor.read(),
        torch: *signals.torch_mode.read(),
        stabilization: CameraStabilizationMode::Auto,
        active: true,
        enable_hdr: *signals.recording_hdr.read(),
        enable_multi_cam: false,
        photo_quality_prioritization: *signals.photo_quality_prioritization.read(),
        max_photo_dimensions: *signals.selected_max_photo_dims.read(),
    }
}
