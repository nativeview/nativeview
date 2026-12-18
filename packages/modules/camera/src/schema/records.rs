/// Which OS video effects the camera supports and which are on. For each effect,
/// `*_supported` means the device can do it, `*_enabled` means the user or app switched
/// it on, and `*_active` means it is affecting the frames right now.
#[nv_hybrid_struct]
pub struct CameraVideoEffectsState {
    /// Center Stage is available on this camera.
    pub center_stage_supported: bool,
    /// Center Stage is switched on.
    pub center_stage_enabled: bool,
    /// Center Stage is currently framing the picture.
    pub center_stage_active: bool,
    /// Portrait background blur is available.
    pub portrait_supported: bool,
    /// Portrait blur is switched on.
    pub portrait_enabled: bool,
    /// Portrait blur is currently applied.
    pub portrait_active: bool,
    /// Simulated aperture of the portrait blur as an f-number; smaller blurs more,
    /// e.g. `2.8`. Stays within `portrait_aperture_min..=portrait_aperture_max`.
    pub portrait_aperture: f32,
    /// Smallest supported f-number (strongest blur), e.g. `2.0`.
    pub portrait_aperture_min: f32,
    /// Largest supported f-number (weakest blur), e.g. `4.0`.
    pub portrait_aperture_max: f32,
    /// Studio Light is available.
    pub studio_light_supported: bool,
    /// Studio Light is switched on.
    pub studio_light_enabled: bool,
    /// Studio Light is currently applied.
    pub studio_light_active: bool,
    /// Studio Light strength from `0.0` (off) to `1.0` (strongest).
    pub studio_light_intensity: f32,
    /// Background replacement is available.
    pub background_replacement_supported: bool,
    /// Background replacement is switched on.
    pub background_replacement_enabled: bool,
    /// Background replacement is currently applied.
    pub background_replacement_active: bool,
    /// Image used as the replacement background, e.g. `"file:///Users/me/beach.jpg"`;
    /// empty for the OS default.
    pub background_replacement_url: String,
    /// Reaction overlays are available.
    pub reactions_supported: bool,
    /// Reaction overlays are switched on.
    pub reactions_enabled: bool,
    /// Hand gestures trigger reactions.
    pub reaction_gestures_enabled: bool,
    /// `perform_reaction` works right now.
    pub can_perform_reactions: bool,
    /// The app may switch effects itself; when `false`, only the user can, through the OS
    /// video effects menu (`show_system_video_effects_ui`).
    pub can_control_effects_in_app: bool,
    /// The OS has a video effects menu that `show_system_video_effects_ui` can open.
    pub supports_system_effects_ui: bool,
    /// Reactions this camera can show, e.g. `[Heart, ThumbsUp, Fireworks]`.
    pub available_reactions: Vec<CameraReactionKind>,
}

/// Image size in pixels, e.g. `4032` x `3024`.
#[nv_hybrid_struct]
pub struct CameraDimensions {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
}

/// The `code` of an `error` event (`CameraEvent::Error`).
#[repr(u32)]
#[nv_hybrid_enum]
pub enum CameraErrorCode {
    /// Recording stopped because the disk is full.
    DiskFull = 1001,
    /// The OS stopped the camera because the device overheated.
    ThermalShutdown = 1002,
    /// The camera was unplugged while in use.
    HardwareDisconnected = 1003,
    /// The requested format cannot be used on this device.
    UnsupportedFormat = 1004,
    /// Manual exposure, focus, or white balance is not supported by this device.
    ManualControlUnsupported = 1005,
}

/// What the camera host can do on this device. Check it before showing camera UI:
/// `has_camera` is `false` on the iOS Simulator and on computers without a webcam.
#[repr(C)]
#[nv_hybrid_struct(size = 8)]
pub struct CameraCapabilities {
    /// At least one camera is present.
    #[offset(0)]
    pub has_camera: bool,
    /// `take_photo` is supported.
    #[offset(1)]
    pub supports_photo: bool,
    /// `start_recording` is supported.
    #[offset(2)]
    pub supports_video_recording: bool,
    /// At least one camera has a torch (`set_torch`).
    #[offset(3)]
    pub supports_torch: bool,
    /// Several cameras can stream at once (`enable_multi_cam`).
    #[offset(4)]
    pub supports_multi_cam: bool,
    /// HDR photo or video capture is supported.
    #[offset(5)]
    pub supports_hdr: bool,
    /// RAW (DNG) photos are supported.
    #[offset(6)]
    pub supports_raw: bool,
    /// How many sessions may be open at the same time, e.g. `1` on most phones.
    #[offset(7)]
    pub max_concurrent_sessions: u8,
}

/// One camera the device offers, as returned by `list_devices`.
#[nv_hybrid_struct]
pub struct CameraDeviceInfo {
    /// Identifier to pass as [`CameraSessionConfig::device_id`] and to `list_formats`.
    /// It comes from the OS and stays the same while the device is connected, e.g.
    /// `"com.apple.avfoundation.avcapturedevice.built-in_video:0"` (iOS), `"0"` (Android),
    /// `"/dev/video0"` (Linux).
    pub id: String,
    /// Name to show to the user, e.g. `"Back Camera"` or `"FaceTime HD Camera"`.
    pub name: String,
    /// Which way the camera faces.
    pub position: CameraPosition,
    /// The lens, or the lens group of a virtual device.
    pub lens_kind: CameraLensKind,
    /// The camera has a flash for still photos ([`PhotoCaptureOptions::flash`]).
    pub has_flash: bool,
    /// The camera has a torch (`set_torch`).
    pub has_torch: bool,
    /// This is a virtual device that switches between several lenses as you zoom
    /// (see `virtual_switch_over_zoom_factors`).
    pub is_multi_cam: bool,
    /// Smallest zoom factor, e.g. `0.5` on a virtual device whose widest lens is
    /// ultra-wide, `1.0` otherwise.
    pub min_zoom: f32,
    /// Largest zoom factor, e.g. `10.0`.
    pub max_zoom: f32,
    /// Zoom factor that shows the standard "1x" view, e.g. `1.0`.
    pub neutral_zoom: f32,
    /// Lowest exposure compensation in EV stops, e.g. `-4.0`.
    pub min_exposure_bias: f32,
    /// Highest exposure compensation in EV stops, e.g. `4.0`.
    pub max_exposure_bias: f32,
    /// Clockwise rotation, in degrees, that turns the sensor image upright when the device
    /// is held in its natural orientation: `0`, `90`, `180`, or `270`.
    pub sensor_orientation_deg: u16,
    /// Lowest ISO for manual exposure, e.g. `50.0`.
    pub min_iso: f32,
    /// Highest ISO for manual exposure, e.g. `3200.0`.
    pub max_iso: f32,
    /// Shortest shutter time for manual exposure in nanoseconds, e.g. `100_000` (1/10000 s).
    pub min_exposure_duration_ns: u64,
    /// Longest shutter time for manual exposure in nanoseconds, e.g. `1_000_000_000` (1 s).
    pub max_exposure_duration_ns: u64,
    /// Manual exposure, focus, and white balance work on this device
    /// (`set_manual_exposure`, `set_white_balance`, `set_3a_lock`).
    pub supports_manual_3a: bool,
    /// White balance can be set to a color temperature and tint.
    pub supports_wb_gains: bool,
    /// RAW (DNG) photos are available on this device.
    pub supports_raw: bool,
    /// Zoom factors at which a virtual device switches to its next lens, e.g. `[2.0, 6.0]`
    /// (ultra-wide to wide at 2x, wide to telephoto at 6x). Empty for single-lens devices.
    pub virtual_switch_over_zoom_factors: Vec<f32>,
}

/// One capture mode of a device (sizes, frame rates, HDR), as returned by `list_formats`.
#[nv_hybrid_struct]
pub struct CameraFormatInfo {
    /// Identifier to pass as [`CameraSessionConfig::format_id`]. Valid for the device it
    /// was listed for, e.g. `3`.
    pub format_id: u32,
    /// Largest photo width in pixels, e.g. `4032`.
    pub photo_width: u32,
    /// Largest photo height in pixels, e.g. `3024`.
    pub photo_height: u32,
    /// Video and preview width in pixels, e.g. `1920`.
    pub video_width: u32,
    /// Video and preview height in pixels, e.g. `1080`.
    pub video_height: u32,
    /// Lowest frame rate, e.g. `1.0`.
    pub min_fps: f32,
    /// Highest frame rate, e.g. `60.0`.
    pub max_fps: f32,
    /// HDR video recording is available.
    pub supports_video_hdr: bool,
    /// HDR photos are available.
    pub supports_photo_hdr: bool,
    /// Low-light boost is available.
    pub supports_low_light_boost: bool,
    /// Layout of the frames this format produces.
    pub pixel_format: CameraPixelFormatKind,
    /// Stabilization modes this format supports.
    pub supported_stabilization: Vec<CameraStabilizationMode>,
    /// Photo sizes you can request with [`CameraSessionConfig::max_photo_dimensions`].
    pub supported_photo_dimensions: Vec<CameraDimensions>,
}

/// Barcode or 2D code symbology supported for live scanning.
#[repr(u8)]
#[nv_hybrid_enum]
pub enum BarcodeFormat {
    /// QR Code.
    Qr = 0,
    /// Aztec 2D code.
    Aztec = 1,
    /// Data Matrix 2D code.
    DataMatrix = 2,
    /// EAN-13 linear barcode.
    Ean13 = 3,
    /// EAN-8 linear barcode.
    Ean8 = 4,
    /// UPC-A linear barcode.
    UpcA = 5,
    /// UPC-E linear barcode.
    UpcE = 6,
    /// Code 128 linear barcode.
    Code128 = 7,
    /// Code 39 linear barcode.
    Code39 = 8,
    /// PDF417 stacked 2D barcode.
    Pdf417 = 9,
}

/// Live barcode and QR code scanning settings for a capture session.
///
/// Apple (`AVCaptureMetadataOutput`) and Web (`BarcodeDetector`) support all listed
/// symbologies available on the OS/browser. Android, Windows, and Linux currently decode
/// [`BarcodeFormat::Qr`] only.
#[nv_hybrid_struct]
pub struct BarcodeScanConfig {
    /// Enable live barcode and QR code detection on the session.
    pub enabled: bool,
    /// Symbologies to detect. Empty enables all formats supported on the current platform
    /// (`BarcodeFormat::Qr` on Android, Windows, and Linux).
    pub formats: Vec<BarcodeFormat>,
    /// Minimum interval in milliseconds between repeated `barcode_detected` events for the
    /// same `(format, value)` pair. `0` uses the default (`250` ms).
    pub throttle_ms: u32,
}

/// A barcode or QR code decoded from a live camera session, delivered by `barcode_detected`.
/// Coordinates use normalized sensor space (`0.0..=1.0`, matching [`crate::orientation`]).
#[nv_hybrid_struct]
pub struct BarcodeDetected {
    /// Capture session that detected the barcode.
    pub session_id: u32,
    /// Decoded barcode symbology.
    pub format: BarcodeFormat,
    /// UTF-8 payload decoded from the barcode.
    pub value: String,
    /// Normalized left edge in sensor coordinates (`0.0..=1.0`).
    pub x: f32,
    /// Normalized top edge in sensor coordinates (`0.0..=1.0`).
    pub y: f32,
    /// Normalized width in sensor coordinates (`0.0..=1.0`).
    pub width: f32,
    /// Normalized height in sensor coordinates (`0.0..=1.0`).
    pub height: f32,
}

/// One preference for choosing a format when [`CameraSessionConfig::format_id`] is
/// `None`. Only the fields that belong to `kind` are read; leave the others at their
/// defaults. Example: `CameraConstraint { kind: Fps, target_fps: 60.0, ..Default::default() }`.
#[nv_hybrid_struct]
pub struct CameraConstraint {
    /// What this constraint asks for.
    pub kind: CameraConstraintKind,
    /// Target width in pixels for `PhotoResolution` / `VideoResolution`, e.g. `1920`.
    pub target_width: u32,
    /// Target height in pixels for `PhotoResolution` / `VideoResolution`, e.g. `1080`.
    pub target_height: u32,
    /// Target frame rate for `Fps`, e.g. `60.0`.
    pub target_fps: f32,
    /// For `VideoHdr`, `PhotoHdr`, and `LowLightBoost`: `true` prefers formats with the
    /// feature; `false` makes the constraint ignore it.
    pub target_bool: bool,
    /// Wanted mode for `Stabilization`.
    pub stabilization: CameraStabilizationMode,
}

/// Everything `open_session` and `configure_session` need: which camera, which format,
/// and which outputs. Start from `CameraSessionConfig::default()` and set what you need:
///
/// ```
/// use nativeview_camera::{CameraPosition, CameraSessionConfig};
///
/// let config = CameraSessionConfig {
///     position: CameraPosition::Front,
///     enable_photo: true,
///     active: true,
///     ..CameraSessionConfig::default()
/// };
/// assert!(config.device_id.is_empty()); // pick by position
/// ```
#[nv_hybrid_struct]
pub struct CameraSessionConfig {
    /// [`CameraDeviceInfo::id`] of the camera to open. Leave empty to pick a camera by
    /// `position` and `lens_kind`; an id that no device has falls back the same way
    /// (see [`crate::negotiate::select_device`]).
    pub device_id: String,
    /// Preferred side when `device_id` is empty or unknown.
    pub position: CameraPosition,
    /// Preferred lens when `device_id` is empty or unknown.
    pub lens_kind: CameraLensKind,
    /// [`CameraFormatInfo::format_id`] to use; an id the device does not list fails with
    /// `NotFound`. `None` lets the host rank the device's formats by `constraints`,
    /// `target_fps`, `enable_hdr`, and `max_photo_dimensions`, keeping the device's current
    /// format when none ranks.
    pub format_id: Option<u32>,
    /// Format preferences in priority order: the first constraint matters most. Ignored
    /// when `format_id` is set.
    pub constraints: Vec<CameraConstraint>,
    /// Allow `take_photo`.
    pub enable_photo: bool,
    /// Allow `start_recording`.
    pub enable_video: bool,
    /// Record sound with videos. Needs microphone permission
    /// (`check_permission(true)`).
    pub enable_audio: bool,
    /// Deliver frames to frame processors (see [`crate::frame`]) for analysis such as
    /// barcode scanning.
    pub enable_frame_processor: bool,
    /// Wanted frame rate, e.g. `60.0`; clamped to the format's range. `0.0` means 30 fps,
    /// or the nearest rate the format supports.
    pub target_fps: f32,
    /// Initial zoom factor, e.g. `1.0`; clamped to the device's
    /// `min_zoom..=max_zoom`. `0.0` uses the device's `neutral_zoom`.
    pub zoom: f32,
    /// Initial torch mode.
    pub torch: CameraTorchMode,
    /// Video stabilization mode.
    pub stabilization: CameraStabilizationMode,
    /// Start streaming as soon as the session opens. With `false` the session opens
    /// paused; call `set_active(session_id, true)` later.
    pub active: bool,
    /// Use HDR where the format supports it.
    pub enable_hdr: bool,
    /// Stream from several cameras at once; only honored when
    /// [`CameraCapabilities::supports_multi_cam`] is `true`.
    pub enable_multi_cam: bool,
    /// Photo quality versus shutter delay.
    pub photo_quality_prioritization: CameraPhotoQualityPrioritization,
    /// Largest photo size to capture, one of
    /// [`CameraFormatInfo::supported_photo_dimensions`]. `None` uses the format's largest.
    pub max_photo_dimensions: Option<CameraDimensions>,
    /// Live barcode and QR code scanning configuration. Disabled by default.
    pub barcode_scan: BarcodeScanConfig,
}

/// Settings for one `take_photo` call.
#[nv_hybrid_struct]
pub struct PhotoCaptureOptions {
    /// Flash mode for this shot.
    pub flash: CameraFlashMode,
    /// JPEG/HEIF quality from `1` (smallest file) to `100` (best). `0` uses the platform
    /// encoder's default (`0.92` on Apple, the WIC default on Windows). Ignored for RAW
    /// formats.
    pub quality: u8,
    /// Capture an HDR photo where the session's format supports it.
    pub enable_hdr: bool,
    /// Play the shutter sound. Some regions require it regardless of this setting.
    pub enable_shutter_sound: bool,
    /// Where to save the photo, e.g. `"/tmp/receipt.jpg"`. `None` saves into the app's
    /// temporary or cache directory; the final path is in [`CapturedPhoto::file_path`].
    pub output_path: Option<String>,
    /// File format.
    pub format: PhotoCaptureFormat,
    /// Keep EXIF metadata (camera model, exposure, location). `false` strips it and keeps
    /// only the orientation. Windows always writes only the orientation.
    pub preserve_exif: bool,
}

/// Settings for `take_snapshot`, which saves the current preview frame. It returns
/// almost instantly and silently, but has preview resolution and no flash, RAW, or EXIF.
#[nv_hybrid_struct]
pub struct SnapshotOptions {
    /// JPEG/HEIF quality from `1` to `100`; `0` uses the default, `85`.
    pub quality: u8,
    /// Where to save the image; `None` saves into the app's temporary directory.
    pub output_path: Option<String>,
    /// File format (`Jpeg` or `Heif`).
    pub format: PhotoCaptureFormat,
}

/// A finished photo or snapshot.
#[nv_hybrid_struct]
pub struct CapturedPhoto {
    /// Path of the saved image, e.g. `"/private/var/mobile/.../tmp/photo-12.jpg"`.
    pub file_path: String,
    /// Width in pixels as stored in the file, e.g. `4032`.
    pub width: u32,
    /// Height in pixels as stored in the file, e.g. `3024`.
    pub height: u32,
    /// Clockwise rotation in degrees (`0`, `90`, `180`, `270`) a viewer must apply to show
    /// the image upright; also written to the file's EXIF orientation.
    pub orientation_deg: u16,
    /// The image is mirrored horizontally, as front-camera photos usually are.
    pub is_mirrored: bool,
    /// Capture time in nanoseconds on the camera's monotonic clock. Use it to order shots
    /// or measure intervals, not as a wall-clock date.
    pub timestamp_ns: u64,
    /// Path of the DNG file for `RawPlusJpeg` captures; `None` otherwise.
    pub raw_file_path: Option<String>,
    /// ISO used for the shot, e.g. `100.0`.
    pub iso: f32,
    /// Shutter time in nanoseconds, e.g. `16_666_667` (1/60 s).
    pub exposure_duration_ns: u64,
    /// Lens aperture as an f-number, e.g. `1.8`.
    pub aperture_f_number: f32,
    /// Lens focal length in millimeters, e.g. `6.86`.
    pub focal_length_mm: f32,
}

/// Settings for `start_recording`.
#[nv_hybrid_struct]
pub struct RecordingOptions {
    /// Where to write the video file, e.g. `"/tmp/clip.mp4"`. Required.
    pub output_path: String,
    /// Record sound. Needs `enable_audio` on the session and microphone permission.
    pub enable_audio: bool,
    /// Stop automatically after this many milliseconds, e.g. `60_000`; `0` for no limit.
    pub max_duration_ms: u64,
    /// Stop automatically when the file reaches this size in bytes, e.g. `500_000_000`;
    /// `0` for no limit.
    pub max_file_size_bytes: u64,
    /// Video bitrate in bits per second, e.g. `10_000_000`; `0` lets the encoder choose.
    pub video_bitrate_bps: u32,
}

/// A finished video recording, returned by `stop_recording`.
#[nv_hybrid_struct]
pub struct RecordedVideo {
    /// Path of the video file (the [`RecordingOptions::output_path`] you passed).
    pub file_path: String,
    /// Length of the video in milliseconds, excluding paused time.
    pub duration_ms: u64,
    /// File size in bytes.
    pub bytes_written: u64,
    /// Frame width in pixels, e.g. `1920`.
    pub width: u32,
    /// Frame height in pixels, e.g. `1080`.
    pub height: u32,
    /// The file has an audio track.
    pub has_audio: bool,
}

/// Configuration of the Web camera host's live previews. `nativeview_camera_web` supplies
/// it; apps do not build one.
#[nv_hybrid_struct]
pub struct CameraWebConfig {
    /// Event that attaches a session's stream to a preview `<video>`.
    pub preview_event: String,
    /// Attribute holding the preview's session id.
    pub session_attr: String,
    /// Attribute holding the preview's mirror mode.
    pub mirror_attr: String,
    /// Mirror attribute value meaning `CameraMirrorMode::Auto` (front cameras mirrored).
    pub mirror_auto: String,
}
