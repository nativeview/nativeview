//! Reactive state signals, lifecycle guards, Direct-FFI invocation, and capture output paths.

use std::ops::Deref;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use nativeview_abi::{LocalAsyncTable, NvDirectHostEnv};
use nativeview_app::DirectHostHandle;
use nativeview_camera::{
    CameraCapabilities, CameraDeviceInfo, CameraDimensions, CameraFlashMode, CameraFormatInfo,
    CameraLensKind, CameraMirrorMode, CameraOrientationLock, CameraPermissionState,
    CameraPhotoQualityPrioritization, CameraPosition, CameraResizeMode, CameraSessionConfig,
    CameraSessionState, CameraStabilizationMode, CameraThermalState, CameraTorchMode,
    CameraVideoEffectsState, CameraWhiteBalanceMode, DirectCameraClient, ImageSampling,
    PhotoCaptureFormat,
};
use nativeview_reactive::{SharedReadGuard, SharedSignal, SharedSignalHandle, use_shared_signal};

#[cfg(not(target_arch = "wasm32"))]
use crate::format::photo_extension;

static OUTPUT_SEQ: AtomicU64 = AtomicU64::new(1);

/// UI-thread reactive handle paired with its `Send + Sync` [`SharedSignal<T>`] backing store so
/// UI closures subscribe finely while Direct-FFI `+ Send` callbacks write safely cross-thread.
#[derive(Clone)]
pub struct ReactiveShared<T: Send + Sync + 'static> {
    raw: SharedSignal<T>,
    handle: SharedSignalHandle<T>,
}

impl<T: Send + Sync + 'static> ReactiveShared<T> {
    pub fn new(initial: T) -> Self {
        let raw = SharedSignal::new(initial);
        let handle = use_shared_signal(&raw);
        Self { raw, handle }
    }

    #[inline]
    pub fn raw(&self) -> SharedSignal<T> {
        self.raw.clone()
    }

    #[inline]
    pub fn read(&self) -> SharedReadGuard<'_, T> {
        self.handle.read()
    }

    #[inline]
    pub fn with<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        self.handle.with(f)
    }

    #[inline]
    pub fn get(&self) -> T
    where
        T: Clone,
    {
        self.handle.get()
    }

    #[inline]
    pub fn peek(&self) -> T
    where
        T: Clone,
    {
        self.raw.get()
    }

    #[inline]
    pub fn set(&self, value: T) {
        let _ = self.handle.set(value);
    }

    #[inline]
    pub fn with_mut<R>(&self, f: impl FnOnce(&mut T) -> R) -> R {
        self.handle.with_mut(f)
    }
}

type SavedDirectEnv = (NvDirectHostEnv, Arc<LocalAsyncTable>);

/// Shared lifecycle guards owned across async camera callbacks and `on_cleanup` teardown.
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
            *self.last_host_env.lock().unwrap_or_else(|e| e.into_inner()) =
                Some((env, Arc::clone(host.local_async())));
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

/// `Send + Sync` signal writers for Direct-FFI async completion callbacks.
pub struct CameraDemoWritersInner {
    pub capabilities: SharedSignal<Option<CameraCapabilities>>,
    pub permission: SharedSignal<CameraPermissionState>,
    pub devices: SharedSignal<Vec<CameraDeviceInfo>>,
    pub formats: SharedSignal<Vec<CameraFormatInfo>>,
    pub selected_device_idx: SharedSignal<usize>,
    pub selected_format_id: SharedSignal<Option<u32>>,
    pub selected_max_photo_dims: SharedSignal<Option<CameraDimensions>>,
    pub photo_quality_prioritization: SharedSignal<CameraPhotoQualityPrioritization>,
    pub photo_quality: SharedSignal<u8>,
    pub session_id: SharedSignal<u32>,
    pub session_state: SharedSignal<CameraSessionState>,
    pub stream_paused: SharedSignal<bool>,
    pub is_recording: SharedSignal<bool>,
    pub recording_paused: SharedSignal<bool>,
    pub recording_starting: SharedSignal<bool>,
    pub recording_stopping: SharedSignal<bool>,
    pub recording_hdr: SharedSignal<bool>,
    pub recording_audio: SharedSignal<bool>,
    pub photo_format: SharedSignal<PhotoCaptureFormat>,
    pub photo_flash: SharedSignal<CameraFlashMode>,
    pub preserve_exif: SharedSignal<bool>,
    pub zoom_factor: SharedSignal<f32>,
    pub zoom_ramping: SharedSignal<bool>,
    pub torch_mode: SharedSignal<CameraTorchMode>,
    pub exposure_ev: SharedSignal<f32>,
    pub wb_mode: SharedSignal<CameraWhiteBalanceMode>,
    pub wb_label: SharedSignal<String>,
    pub locked_3a: SharedSignal<bool>,
    pub fit_mode: SharedSignal<CameraResizeMode>,
    pub mirror_mode: SharedSignal<CameraMirrorMode>,
    pub orientation_lock: SharedSignal<CameraOrientationLock>,
    pub sampling_mode: SharedSignal<ImageSampling>,
    pub thermal_state: SharedSignal<CameraThermalState>,
    pub video_effects: SharedSignal<CameraVideoEffectsState>,
    pub status_line: SharedSignal<String>,
    pub event_line: SharedSignal<String>,
    pub photo_summary: SharedSignal<String>,
    pub recording_summary: SharedSignal<String>,
}

/// Cheap `Arc`-backed `Send + Sync` handle to all camera demo [`SharedSignal`]s.
#[derive(Clone)]
pub struct CameraDemoWriters(Arc<CameraDemoWritersInner>);

impl Deref for CameraDemoWriters {
    type Target = CameraDemoWritersInner;

    #[inline]
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

/// The device at `idx` wrapped around `list`, or `None` when no device is enumerated.
fn device_at(list: &[CameraDeviceInfo], idx: usize) -> Option<CameraDeviceInfo> {
    (!list.is_empty()).then(|| list[idx % list.len()].clone())
}

impl CameraDemoWriters {
    pub fn active_device(&self) -> Option<CameraDeviceInfo> {
        device_at(&self.devices.read(), self.selected_device_idx.get())
    }

    pub fn set_status(&self, msg: impl Into<String>) {
        let _ = self.status_line.set(msg.into());
    }

    pub fn set_event(&self, msg: impl Into<String>) {
        let _ = self.event_line.set(msg.into());
    }

    pub fn reset_transient_session_flags(&self) {
        let _ = self.stream_paused.set(false);
        let _ = self.is_recording.set(false);
        let _ = self.recording_paused.set(false);
        let _ = self.recording_starting.set(false);
        let _ = self.recording_stopping.set(false);
        let _ = self.zoom_ramping.set(false);
    }
}

/// Complete fine-grained reactive state bundle for [`crate::CameraDemoApp`].
pub struct CameraDemoSignalsInner {
    pub capabilities: ReactiveShared<Option<CameraCapabilities>>,
    pub permission: ReactiveShared<CameraPermissionState>,
    pub devices: ReactiveShared<Vec<CameraDeviceInfo>>,
    pub formats: ReactiveShared<Vec<CameraFormatInfo>>,
    pub selected_device_idx: ReactiveShared<usize>,
    pub selected_format_id: ReactiveShared<Option<u32>>,
    pub selected_max_photo_dims: ReactiveShared<Option<CameraDimensions>>,
    pub photo_quality_prioritization: ReactiveShared<CameraPhotoQualityPrioritization>,
    pub photo_quality: ReactiveShared<u8>,
    pub session_id: ReactiveShared<u32>,
    pub session_state: ReactiveShared<CameraSessionState>,
    pub stream_paused: ReactiveShared<bool>,
    pub is_recording: ReactiveShared<bool>,
    pub recording_paused: ReactiveShared<bool>,
    pub recording_starting: ReactiveShared<bool>,
    pub recording_stopping: ReactiveShared<bool>,
    pub recording_hdr: ReactiveShared<bool>,
    pub recording_audio: ReactiveShared<bool>,
    pub photo_format: ReactiveShared<PhotoCaptureFormat>,
    pub photo_flash: ReactiveShared<CameraFlashMode>,
    pub preserve_exif: ReactiveShared<bool>,
    pub zoom_factor: ReactiveShared<f32>,
    pub zoom_ramping: ReactiveShared<bool>,
    pub torch_mode: ReactiveShared<CameraTorchMode>,
    pub exposure_ev: ReactiveShared<f32>,
    pub wb_mode: ReactiveShared<CameraWhiteBalanceMode>,
    pub wb_label: ReactiveShared<String>,
    pub locked_3a: ReactiveShared<bool>,
    pub fit_mode: ReactiveShared<CameraResizeMode>,
    pub mirror_mode: ReactiveShared<CameraMirrorMode>,
    pub orientation_lock: ReactiveShared<CameraOrientationLock>,
    pub sampling_mode: ReactiveShared<ImageSampling>,
    pub thermal_state: ReactiveShared<CameraThermalState>,
    pub video_effects: ReactiveShared<CameraVideoEffectsState>,
    pub status_line: ReactiveShared<String>,
    pub event_line: ReactiveShared<String>,
    pub photo_summary: ReactiveShared<String>,
    pub recording_summary: ReactiveShared<String>,
    writers: CameraDemoWriters,
}

/// Cheap `Rc`-backed handle to the reactive camera demo state.
#[derive(Clone)]
pub struct CameraDemoSignals(Rc<CameraDemoSignalsInner>);

impl Deref for CameraDemoSignals {
    type Target = CameraDemoSignalsInner;

    #[inline]
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl CameraDemoSignals {
    pub fn use_init() -> Self {
        let capabilities = ReactiveShared::new(None);
        let permission = ReactiveShared::new(CameraPermissionState::NotDetermined);
        let devices = ReactiveShared::new(Vec::new());
        let formats = ReactiveShared::new(Vec::new());
        let selected_device_idx = ReactiveShared::new(0);
        let selected_format_id = ReactiveShared::new(None);
        let selected_max_photo_dims = ReactiveShared::new(None);
        let photo_quality_prioritization =
            ReactiveShared::new(CameraPhotoQualityPrioritization::Balanced);
        let photo_quality = ReactiveShared::new(92);
        let session_id = ReactiveShared::new(0);
        let session_state = ReactiveShared::new(CameraSessionState::Idle);
        let stream_paused = ReactiveShared::new(false);
        let is_recording = ReactiveShared::new(false);
        let recording_paused = ReactiveShared::new(false);
        let recording_starting = ReactiveShared::new(false);
        let recording_stopping = ReactiveShared::new(false);
        let recording_hdr = ReactiveShared::new(false);
        let recording_audio = ReactiveShared::new(true);
        let photo_format = ReactiveShared::new(PhotoCaptureFormat::Jpeg);
        let photo_flash = ReactiveShared::new(CameraFlashMode::Auto);
        let preserve_exif = ReactiveShared::new(true);
        let zoom_factor = ReactiveShared::new(1.0);
        let zoom_ramping = ReactiveShared::new(false);
        let torch_mode = ReactiveShared::new(CameraTorchMode::Off);
        let exposure_ev = ReactiveShared::new(0.0);
        let wb_mode = ReactiveShared::new(CameraWhiteBalanceMode::Auto);
        let wb_label = ReactiveShared::new("WB: Auto".to_owned());
        let locked_3a = ReactiveShared::new(false);
        let fit_mode = ReactiveShared::new(CameraResizeMode::Cover);
        let mirror_mode = ReactiveShared::new(CameraMirrorMode::Auto);
        let orientation_lock = ReactiveShared::new(CameraOrientationLock::Auto);
        let sampling_mode = ReactiveShared::new(ImageSampling::Auto);
        let thermal_state = ReactiveShared::new(CameraThermalState::Nominal);
        let video_effects = ReactiveShared::new(CameraVideoEffectsState::default());
        let status_line =
            ReactiveShared::new("Idle — press Start Camera to begin live preview".to_owned());
        let event_line = ReactiveShared::new(
            "Events: listening for session, thermal, interruption & error telemetry".to_owned(),
        );
        let photo_summary = ReactiveShared::new("Photo: none captured yet".to_owned());
        let recording_summary = ReactiveShared::new("Video: idle".to_owned());

        let writers = CameraDemoWriters(Arc::new(CameraDemoWritersInner {
            capabilities: capabilities.raw(),
            permission: permission.raw(),
            devices: devices.raw(),
            formats: formats.raw(),
            selected_device_idx: selected_device_idx.raw(),
            selected_format_id: selected_format_id.raw(),
            selected_max_photo_dims: selected_max_photo_dims.raw(),
            photo_quality_prioritization: photo_quality_prioritization.raw(),
            photo_quality: photo_quality.raw(),
            session_id: session_id.raw(),
            session_state: session_state.raw(),
            stream_paused: stream_paused.raw(),
            is_recording: is_recording.raw(),
            recording_paused: recording_paused.raw(),
            recording_starting: recording_starting.raw(),
            recording_stopping: recording_stopping.raw(),
            recording_hdr: recording_hdr.raw(),
            recording_audio: recording_audio.raw(),
            photo_format: photo_format.raw(),
            photo_flash: photo_flash.raw(),
            preserve_exif: preserve_exif.raw(),
            zoom_factor: zoom_factor.raw(),
            zoom_ramping: zoom_ramping.raw(),
            torch_mode: torch_mode.raw(),
            exposure_ev: exposure_ev.raw(),
            wb_mode: wb_mode.raw(),
            wb_label: wb_label.raw(),
            locked_3a: locked_3a.raw(),
            fit_mode: fit_mode.raw(),
            mirror_mode: mirror_mode.raw(),
            orientation_lock: orientation_lock.raw(),
            sampling_mode: sampling_mode.raw(),
            thermal_state: thermal_state.raw(),
            video_effects: video_effects.raw(),
            status_line: status_line.raw(),
            event_line: event_line.raw(),
            photo_summary: photo_summary.raw(),
            recording_summary: recording_summary.raw(),
        }));

        Self(Rc::new(CameraDemoSignalsInner {
            capabilities,
            permission,
            devices,
            formats,
            selected_device_idx,
            selected_format_id,
            selected_max_photo_dims,
            photo_quality_prioritization,
            photo_quality,
            session_id,
            session_state,
            stream_paused,
            is_recording,
            recording_paused,
            recording_starting,
            recording_stopping,
            recording_hdr,
            recording_audio,
            photo_format,
            photo_flash,
            preserve_exif,
            zoom_factor,
            zoom_ramping,
            torch_mode,
            exposure_ev,
            wb_mode,
            wb_label,
            locked_3a,
            fit_mode,
            mirror_mode,
            orientation_lock,
            sampling_mode,
            thermal_state,
            video_effects,
            status_line,
            event_line,
            photo_summary,
            recording_summary,
            writers,
        }))
    }

    #[inline]
    pub fn writers(&self) -> CameraDemoWriters {
        self.writers.clone()
    }

    pub fn active_device(&self) -> Option<CameraDeviceInfo> {
        device_at(&self.devices.read(), self.selected_device_idx.get())
    }

    pub fn set_status(&self, msg: impl Into<String>) {
        self.status_line.set(msg.into());
    }

    pub fn set_event(&self, msg: impl Into<String>) {
        self.event_line.set(msg.into());
    }

    pub fn reset_transient_session_flags(&self) {
        self.stream_paused.set(false);
        self.is_recording.set(false);
        self.recording_paused.set(false);
        self.recording_starting.set(false);
        self.recording_stopping.set(false);
        self.zoom_ramping.set(false);
    }
}

pub fn invoke_camera<R>(
    host: &DirectHostHandle,
    op: impl FnOnce(&DirectCameraClient) -> R,
) -> Option<R> {
    let env = host.peek_env()?;
    let local_async = Arc::clone(host.local_async());
    // SAFETY: `env` stays valid while bound by the active host runtime.
    let client = unsafe { DirectCameraClient::from_env(env, local_async) }?;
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
    nativeview_camera_web::revoke_object_url(url);
    #[cfg(not(feature = "web"))]
    let _ = url;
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
        let path = std::env::temp_dir().join(format!(
            "nv-camera-photo-{ts}-{seq}.{}",
            photo_extension(fmt)
        ));
        Some(path.to_string_lossy().into_owned())
    }
}

pub fn next_video_output_path() -> String {
    #[cfg(target_arch = "wasm32")]
    {
        let seq = OUTPUT_SEQ.fetch_add(1, Ordering::Relaxed);
        format!("nv-camera-demo-{seq}.webm")
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let seq = OUTPUT_SEQ.fetch_add(1, Ordering::Relaxed);
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis());
        std::env::temp_dir()
            .join(format!("nv-camera-demo-{ts}-{seq}.mp4"))
            .to_string_lossy()
            .into_owned()
    }
}

pub fn build_session_config(
    device: Option<&CameraDeviceInfo>,
    writers: &CameraDemoWriters,
) -> CameraSessionConfig {
    let selected_fmt_id = writers.selected_format_id.get();
    let target_fps = selected_fmt_id
        .and_then(|id| {
            writers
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
        enable_audio: writers.recording_audio.get(),
        enable_frame_processor: true,
        target_fps,
        zoom: writers.zoom_factor.get(),
        torch: writers.torch_mode.get(),
        stabilization: CameraStabilizationMode::Auto,
        active: true,
        enable_hdr: writers.recording_hdr.get(),
        enable_multi_cam: false,
        photo_quality_prioritization: writers.photo_quality_prioritization.get(),
        max_photo_dimensions: writers.selected_max_photo_dims.get(),
    }
}
