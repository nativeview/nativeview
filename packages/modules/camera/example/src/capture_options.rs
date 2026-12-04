//! Availability-gated capture option helpers, format hydration, and live session reconfiguration.

use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use dioxus_signals::{ReadableExt, WritableExt};
use nativeview_camera::{
    negotiate_format, CameraCapabilities, CameraDeviceInfo, CameraDimensions, CameraFormatInfo,
    CameraPhotoQualityPrioritization, CapturedPhoto, DirectCameraClient, PhotoCaptureFormat,
};
use nativeview_dioxus::DirectHostHandle;

use crate::state::{build_session_config, CameraDemoSignals, CameraLifetime};

pub const PHOTO_QUALITY_RING: [u8; 5] = [0, 70, 85, 92, 100];

pub const PRIORITIZATION_RING: [CameraPhotoQualityPrioritization; 3] = [
    CameraPhotoQualityPrioritization::Balanced,
    CameraPhotoQualityPrioritization::Speed,
    CameraPhotoQualityPrioritization::Quality,
];

pub const fn prioritization_label(prio: CameraPhotoQualityPrioritization) -> &'static str {
    match prio {
        CameraPhotoQualityPrioritization::Balanced => "Balanced",
        CameraPhotoQualityPrioritization::Speed => "Speed",
        CameraPhotoQualityPrioritization::Quality => "Quality",
    }
}

pub fn photo_quality_label(quality: u8) -> String {
    if quality == 0 {
        "Auto".to_owned()
    } else {
        format!("{quality}%")
    }
}

pub const fn is_raw_only_photo_format(fmt: PhotoCaptureFormat) -> bool {
    matches!(
        fmt,
        PhotoCaptureFormat::RawDng | PhotoCaptureFormat::AppleProRaw
    )
}

/// Snapshot of session-level UI selections used to roll back cleanly if `configure_session` fails.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SessionSelectionSnapshot {
    pub format_id: Option<u32>,
    pub max_photo_dims: Option<CameraDimensions>,
    pub prioritization: CameraPhotoQualityPrioritization,
    pub recording_hdr: bool,
}

impl SessionSelectionSnapshot {
    pub fn capture(signals: CameraDemoSignals) -> Self {
        Self {
            format_id: *signals.selected_format_id.read(),
            max_photo_dims: *signals.selected_max_photo_dims.read(),
            prioritization: *signals.photo_quality_prioritization.read(),
            recording_hdr: *signals.recording_hdr.read(),
        }
    }

    pub fn restore(self, mut signals: CameraDemoSignals) {
        let _ = signals
            .selected_format_id
            .try_write()
            .map(|mut w| *w = self.format_id);
        let _ = signals
            .selected_max_photo_dims
            .try_write()
            .map(|mut w| *w = self.max_photo_dims);
        let _ = signals
            .photo_quality_prioritization
            .try_write()
            .map(|mut w| *w = self.prioritization);
        let _ = signals
            .recording_hdr
            .try_write()
            .map(|mut w| *w = self.recording_hdr);
    }
}

/// Returns only the still photo formats genuinely supported by the host platform, capabilities,
/// and active camera (`Heif` and `AppleProRaw` are Apple-only; Android/Windows/Linux/Web never
/// advertise unsupported Apple-only formats).
pub fn available_photo_formats_for_platform(
    caps: Option<&CameraCapabilities>,
    dev: Option<&CameraDeviceInfo>,
    supports_heif_host: bool,
    supports_proraw_host: bool,
) -> Vec<PhotoCaptureFormat> {
    if caps.is_some_and(|c| !c.supports_photo) {
        return Vec::new();
    }
    let mut out = vec![PhotoCaptureFormat::Jpeg];
    if supports_heif_host {
        out.push(PhotoCaptureFormat::Heif);
    }
    let raw_ok = caps.is_some_and(|c| c.supports_raw) && dev.is_none_or(|d| d.supports_raw);
    if raw_ok {
        out.push(PhotoCaptureFormat::RawDng);
        if supports_proraw_host {
            out.push(PhotoCaptureFormat::AppleProRaw);
        }
        out.push(PhotoCaptureFormat::RawPlusJpeg);
    }
    out
}

/// Returns only the still photo formats supported by the active host capabilities and camera.
pub fn available_photo_formats(
    caps: Option<&CameraCapabilities>,
    dev: Option<&CameraDeviceInfo>,
) -> Vec<PhotoCaptureFormat> {
    let apple_or_mem = cfg!(any(target_os = "macos", target_os = "ios"))
        || dev.is_some_and(|d| d.id.starts_with("mem-"));
    available_photo_formats_for_platform(caps, dev, apple_or_mem, apple_or_mem)
}

/// Resolves the active capture format: explicit `selected_id` when present, otherwise the
/// unconstrained negotiated default from `negotiate_format(formats, &[])`.
pub fn active_format(
    formats: &[CameraFormatInfo],
    selected_id: Option<u32>,
) -> Option<&CameraFormatInfo> {
    if let Some(id) = selected_id
        && let Some(found) = formats.iter().find(|f| f.format_id == id)
    {
        return Some(found);
    }
    negotiate_format(formats, &[])
        .format_index
        .and_then(|idx| formats.get(idx.0))
}

/// Available `max_photo_dimensions` choices for the active format: `[None (Auto), dims...]`.
pub fn available_max_photo_dims(
    active_fmt: Option<&CameraFormatInfo>,
) -> Vec<Option<CameraDimensions>> {
    let mut out = vec![None];
    if let Some(fmt) = active_fmt {
        for &dim in &fmt.supported_photo_dimensions {
            if dim.width > 0 && dim.height > 0 && !out.contains(&Some(dim)) {
                out.push(Some(dim));
            }
        }
    }
    out
}

/// Available `format_id` choices for the active device: `[None (Auto), format_id...]`.
pub fn available_stream_format_ids(formats: &[CameraFormatInfo]) -> Vec<Option<u32>> {
    let mut out = vec![None];
    for f in formats {
        if !out.contains(&Some(f.format_id)) {
            out.push(Some(f.format_id));
        }
    }
    out
}

pub fn format_option_label(formats: &[CameraFormatInfo], selected_id: Option<u32>) -> String {
    if let Some(id) = selected_id
        && let Some(f) = formats.iter().find(|f| f.format_id == id)
    {
        return format!("{}x{} @ {:.0}fps", f.video_width, f.video_height, f.max_fps);
    }
    if let Some(f) = active_format(formats, None) {
        format!("Auto ({}x{} @ {:.0}fps)", f.video_width, f.video_height, f.max_fps)
    } else {
        "Auto".to_owned()
    }
}

pub fn max_photo_dims_label(
    selected: Option<CameraDimensions>,
    active_fmt: Option<&CameraFormatInfo>,
) -> String {
    if let Some(d) = selected {
        return format!("{}x{}", d.width, d.height);
    }
    if let Some(f) = active_fmt
        && f.photo_width > 0
        && f.photo_height > 0
    {
        format!("Auto ({}x{})", f.photo_width, f.photo_height)
    } else {
        "Auto".to_owned()
    }
}

pub fn stream_format_availability(
    formats: &[CameraFormatInfo],
    is_recording: bool,
) -> Result<(), &'static str> {
    if is_recording {
        Err("Stop recording to change stream format")
    } else if formats.is_empty() {
        Err("No capture formats reported by the active camera")
    } else if formats.len() == 1 {
        Err("Active camera exposes only one capture format")
    } else {
        Ok(())
    }
}

pub fn max_photo_dims_availability(
    caps: Option<&CameraCapabilities>,
    active_fmt: Option<&CameraFormatInfo>,
    is_recording: bool,
) -> Result<(), &'static str> {
    if is_recording {
        Err("Stop recording to change max photo dimensions")
    } else if caps.is_some_and(|c| !c.supports_photo) {
        Err("Still photo capture is not supported on this host")
    } else if active_fmt.is_none_or(|f| f.supported_photo_dimensions.len() <= 1) {
        Err("Active capture format exposes only one still photo resolution")
    } else {
        Ok(())
    }
}

pub fn prioritization_availability(
    caps: Option<&CameraCapabilities>,
    has_devices: bool,
    is_recording: bool,
) -> Result<(), &'static str> {
    if is_recording {
        Err("Stop recording to change photo prioritization")
    } else if caps.is_some_and(|c| !c.supports_photo) {
        Err("Still photo capture is not supported on this host")
    } else if !has_devices && caps.is_some_and(|c| !c.has_camera) {
        Err("No camera hardware available")
    } else {
        Ok(())
    }
}

pub fn photo_quality_availability(
    caps: Option<&CameraCapabilities>,
    fmt: PhotoCaptureFormat,
) -> Result<(), &'static str> {
    if caps.is_some_and(|c| !c.supports_photo) {
        Err("Still photo capture is not supported on this host")
    } else if is_raw_only_photo_format(fmt) {
        Err("Compression quality does not apply to RAW-only capture")
    } else {
        Ok(())
    }
}

pub fn photo_format_availability(
    caps: Option<&CameraCapabilities>,
    ring: &[PhotoCaptureFormat],
) -> Result<(), &'static str> {
    if caps.is_some_and(|c| !c.supports_photo) {
        Err("Still photo capture is not supported on this host")
    } else if ring.len() <= 1 {
        Err("Active camera supports only one still photo format")
    } else {
        Ok(())
    }
}

pub fn hdr_availability(
    caps: Option<&CameraCapabilities>,
    formats: &[CameraFormatInfo],
    is_recording: bool,
) -> Result<(), &'static str> {
    if is_recording {
        Err("Stop recording to toggle HDR")
    } else if caps.is_some_and(|c| !c.supports_hdr) {
        Err("HDR capture is not supported on this host")
    } else if !formats.is_empty()
        && !formats
            .iter()
            .any(|f| f.supports_video_hdr || f.supports_photo_hdr)
    {
        Err("Active camera exposes no HDR-capable capture formats")
    } else {
        Ok(())
    }
}

/// Queries `list_formats` for the active device and reconciles selected format, max photo dims,
/// still photo format, and HDR flags against the device's advertised capabilities.
pub fn hydrate_formats_for_active_device(
    client: &DirectCameraClient,
    mut signals: CameraDemoSignals,
) {
    let active_dev = signals.active_device();
    let formats = match active_dev.as_ref() {
        Some(dev) => client.list_formats(&dev.id).unwrap_or_default(),
        None => Vec::new(),
    };

    let selected_fmt_id = {
        let cur = *signals.selected_format_id.read();
        let valid = cur.filter(|id| formats.iter().any(|f| f.format_id == *id));
        if valid != cur {
            let _ = signals
                .selected_format_id
                .try_write()
                .map(|mut w| *w = valid);
        }
        valid
    };

    let active_fmt = active_format(&formats, selected_fmt_id);
    let cur_max_dims = *signals.selected_max_photo_dims.read();
    if let Some(dim) = cur_max_dims {
        let still_valid =
            active_fmt.is_some_and(|f| f.supported_photo_dimensions.contains(&dim));
        if !still_valid {
            let _ = signals
                .selected_max_photo_dims
                .try_write()
                .map(|mut w| *w = None);
        }
    }

    let caps = *signals.capabilities.read();
    let allowed_photo_fmts = available_photo_formats(caps.as_ref(), active_dev.as_ref());
    let cur_photo_fmt = *signals.photo_format.read();
    if !allowed_photo_fmts.is_empty() && !allowed_photo_fmts.contains(&cur_photo_fmt) {
        let _ = signals
            .photo_format
            .try_write()
            .map(|mut w| *w = allowed_photo_fmts[0]);
    }

    if hdr_availability(caps.as_ref(), &formats, false).is_err() && *signals.recording_hdr.read() {
        let _ = signals.recording_hdr.try_write().map(|mut w| *w = false);
    }

    let _ = signals.formats.try_write().map(|mut w| *w = formats);
}

/// Applies the updated session configuration to the live camera session via `configure_session`,
/// rolling back UI selection signals to `prev` if reconfiguration fails.
pub fn reconfigure_active_session(
    host: &DirectHostHandle,
    mut signals: CameraDemoSignals,
    life: &CameraLifetime,
    prev: SessionSelectionSnapshot,
    reason: String,
) {
    let target_sid = *signals.session_id.read();
    if target_sid == 0 {
        signals.set_status(format!("{reason} (applies when camera starts)"));
        return;
    }
    if *signals.is_recording.read() {
        prev.restore(signals);
        signals.set_status(format!("{reason}: stop recording before reconfiguring"));
        return;
    }
    let req_epoch = life.epoch.load(Ordering::Acquire);
    let cfg = build_session_config(signals.active_device().as_ref(), signals);
    let life_cb = life.clone();
    let req_slot: Arc<Mutex<Option<u64>>> = Arc::new(Mutex::new(None));
    let req_slot_cb = Arc::clone(&req_slot);
    let reason_cb = reason.clone();
    let started = host.peek_env().and_then(|env| {
        let local_async = Arc::clone(host.local_async());
        // SAFETY: `env` stays valid while bound by the active host runtime.
        let client = unsafe { DirectCameraClient::from_env(env, local_async) }?;
        Some(client.configure_session(
            target_sid,
            cfg,
            Box::new(move |res| {
                if let Some(id) = req_slot_cb.lock().unwrap_or_else(|e| e.into_inner()).take() {
                    life_cb.untrack_request(id);
                }
                if !life_cb.is_session_current(req_epoch, target_sid) {
                    return;
                }
                match res {
                    Ok(()) => signals.set_status(format!("Reconfigured: {reason_cb}")),
                    Err(err) => {
                        prev.restore(signals);
                        signals.set_status(format!("Reconfigure ({reason_cb}) failed: {err:?}"));
                    }
                }
            }),
        ))
    });
    if let Some(Some(id)) = started {
        *req_slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(id);
        life.track_request(Some(id));
    } else if started.is_none() {
        prev.restore(signals);
        signals.set_status("Direct camera host unavailable");
    }
}

#[cfg(not(target_arch = "wasm32"))]
static SNAPSHOT_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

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
        let seq = SNAPSHOT_SEQ.fetch_add(1, Ordering::Relaxed);
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis());
        let path = std::env::temp_dir().join(format!("nv-camera-snapshot-{ts}-{seq}.{ext}"));
        Some(path.to_string_lossy().into_owned())
    }
}
