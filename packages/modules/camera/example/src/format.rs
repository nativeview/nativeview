//! Pure presentation helpers: cycling rings, enum labels, and capture result formatters.

use nativeview_camera::{
    CameraErrorCode, CameraFlashMode, CameraInterruptionReason, CameraLensKind, CameraMirrorMode,
    CameraOrientationLock, CameraPermissionState, CameraPosition, CameraResizeMode,
    CameraSessionState, CameraThermalState, CameraTorchMode, CapturedPhoto, ImageSampling,
    PhotoCaptureFormat, RecordedVideo,
};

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

pub fn format_recorded_video(video: &RecordedVideo) -> String {
    let audio = if video.has_audio { "audio" } else { "silent" };
    format!(
        "Video: {}ms · {} B · {}x{} ({}) · {}",
        video.duration_ms, video.bytes_written, video.width, video.height, audio, video.file_path
    )
}
