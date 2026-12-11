#[nativeview_hybrid_macros::nativeview_hybrid_spec(namespace = "camera")]
pub mod ffi {
    /// Whether the user allowed the app to use the camera (and, when asked together, the
    /// microphone). Returned by `check_permission` and `request_permission`.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum CameraPermissionState {
        /// The user has not been asked yet. Call `request_permission` to show the OS prompt.
        NotDetermined = 0,
        /// The app may use the camera.
        Granted = 1,
        /// The user declined. The OS will not prompt again; send the user to the app's page in
        /// OS Settings instead (for example with `nativeview-linking`).
        Denied = 2,
        /// A policy outside the user's control blocks access, such as parental controls or a
        /// device-management profile.
        Restricted = 3,
    }

    /// Which side of the device a camera faces.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum CameraPosition {
        /// Faces away from the user (the main camera on phones).
        Back = 0,
        /// Faces the user (selfie camera, laptop webcam).
        Front = 1,
        /// A separate device: USB webcam, Continuity Camera, capture card.
        External = 2,
        /// The OS does not report a position.
        Unknown = 3,
    }

    /// The lens a camera device uses, or the group of lenses a virtual device switches between.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum CameraLensKind {
        /// Standard wide-angle lens (the default "1x" camera).
        Wide = 0,
        /// Ultra-wide lens ("0.5x").
        UltraWide = 1,
        /// Telephoto lens ("2x", "3x", "5x").
        Telephoto = 2,
        /// Virtual device switching between wide and telephoto.
        Dual = 3,
        /// Virtual device switching between ultra-wide and wide.
        DualWide = 4,
        /// Virtual device switching between ultra-wide, wide, and telephoto.
        Triple = 5,
        /// Front camera with a depth sensor (Face ID devices).
        TrueDepth = 6,
        /// Lens of an external device.
        External = 7,
        /// The OS does not report the lens.
        Unknown = 8,
    }

    /// Continuous light used during preview and video (the flashlight).
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum CameraTorchMode {
        /// Torch off.
        Off = 0,
        /// Torch on.
        On = 1,
        /// The OS turns the torch on in low light.
        Auto = 2,
    }

    /// Whether the flash fires when taking a still photo.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum CameraFlashMode {
        /// Never fire.
        Off = 0,
        /// Always fire.
        On = 1,
        /// Fire when the scene is dark.
        Auto = 2,
    }

    /// How strongly video is stabilized against hand shake.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum CameraStabilizationMode {
        /// No stabilization (lowest latency, full field of view).
        Off = 0,
        /// Standard stabilization with a small crop.
        Standard = 1,
        /// Strong stabilization for smooth video, with a larger crop and more latency.
        Cinematic = 2,
        /// Let the OS choose per format.
        Auto = 3,
    }

    /// Memory layout of camera frames, as reported by a format.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum CameraPixelFormatKind {
        /// 8-bit blue, green, red, alpha.
        Bgra8 = 0,
        /// 8-bit red, green, blue, alpha.
        Rgba8 = 1,
        /// 8-bit YUV 4:2:0 with interleaved chroma (the common hardware video format).
        Nv12 = 2,
        /// 10-bit YUV 4:2:0, used for HDR video.
        P010 = 3,
        /// Android's flexible YUV 4:2:0 layout.
        Yuv420_888 = 4,
    }

    /// Where a capture session is in its lifecycle. Delivered with the
    /// `session_state_changed` event.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum CameraSessionState {
        /// Opened but not configured yet.
        Idle = 0,
        /// Configured and paused (`active = false`); no frames flow.
        Ready = 1,
        /// Running: preview frames flow and capture calls work.
        Active = 2,
        /// Stopped by the OS; see the `interrupted` event for the reason. The session resumes
        /// on its own when the interruption ends.
        Interrupted = 3,
        /// Closed by `close_session` or because its window closed. The session id is no
        /// longer valid.
        Closed = 4,
    }

    /// Why the OS stopped a running session.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum CameraInterruptionReason {
        /// The app moved to the background.
        Backgrounded = 0,
        /// Another app took the camera.
        InUseByAnotherClient = 1,
        /// Another app took the microphone.
        AudioDeviceInUse = 2,
        /// The device is too hot or low on power to keep the camera running.
        SystemPressure = 3,
        /// The camera was unplugged.
        DeviceDisconnected = 4,
        /// The OS gave no reason.
        Unknown = 5,
    }

    /// How hot the device is. At `Serious` and above, lower the frame rate or resolution;
    /// at `Critical` the OS may stop the camera.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum CameraThermalState {
        /// Normal temperature.
        Nominal = 0,
        /// Slightly elevated; no action needed.
        Fair = 1,
        /// High; reduce camera work.
        Serious = 2,
        /// Very high; the OS may shut the camera down.
        Critical = 3,
    }

    /// What a [`CameraConstraint`] asks for.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum CameraConstraintKind {
        /// Prefer formats whose photo size is closest to `target_width` x `target_height`.
        PhotoResolution = 0,
        /// Prefer formats whose video size is closest to `target_width` x `target_height`.
        VideoResolution = 1,
        /// Prefer formats that can run at `target_fps`.
        Fps = 2,
        /// With `target_bool = true`, prefer formats that record HDR video.
        VideoHdr = 3,
        /// With `target_bool = true`, prefer formats that take HDR photos.
        PhotoHdr = 4,
        /// Prefer formats that support the `stabilization` mode.
        Stabilization = 5,
        /// With `target_bool = true`, prefer formats with low-light boost.
        LowLightBoost = 6,
    }

    /// How white balance is controlled while the session runs.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum CameraWhiteBalanceMode {
        /// The camera adjusts white balance continuously.
        Auto = 0,
        /// Use the given color temperature (Kelvin) and tint.
        Manual = 1,
        /// Keep the current white balance fixed.
        Locked = 2,
    }

    /// File format of a captured photo.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum PhotoCaptureFormat {
        /// JPEG (`.jpg`), readable everywhere.
        Jpeg = 0,
        /// HEIF/HEIC (`.heic`), about half the size of JPEG at the same quality.
        Heif = 1,
        /// Unprocessed sensor data as DNG (`.dng`) for editing apps.
        RawDng = 2,
        /// Apple ProRAW DNG (supported iPhone Pro models only).
        AppleProRaw = 3,
        /// A DNG plus a JPEG of the same shot; the DNG path is in
        /// [`CapturedPhoto::raw_file_path`].
        RawPlusJpeg = 4,
    }

    /// Trade-off between photo quality and how quickly `take_photo` returns.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum CameraPhotoQualityPrioritization {
        /// The OS default balance.
        Balanced = 0,
        /// Shortest shutter delay, for burst or action shots.
        Speed = 1,
        /// Best image processing, with a longer delay.
        Quality = 2,
    }

    /// An OS video effect that can be switched on or adjusted.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum CameraVideoEffectKind {
        /// Keeps the people in frame by panning and zooming (Apple Center Stage).
        CenterStage = 0,
        /// Blurs the background behind the subject; the intensity is the simulated aperture.
        Portrait = 1,
        /// Brightens the face and dims the background; intensity `0.0..=1.0`.
        StudioLight = 2,
        /// Replaces the background with an image.
        BackgroundReplacement = 3,
        /// Allows reaction overlays such as hearts and fireworks.
        Reactions = 4,
        /// Lets hand gestures trigger reactions.
        ReactionGestures = 5,
    }

    /// An animated overlay for `perform_reaction`.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum CameraReactionKind {
        /// Hearts.
        Heart = 0,
        /// Thumbs up.
        ThumbsUp = 1,
        /// Thumbs down.
        ThumbsDown = 2,
        /// Balloons.
        Balloons = 3,
        /// Rain.
        Rain = 4,
        /// Confetti.
        Confetti = 5,
        /// Lasers.
        Lasers = 6,
        /// Fireworks.
        Fireworks = 7,
    }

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

    /// Camera service for permissions, device discovery, capture sessions, still photos,
    /// preview snapshots, video recording, optical/manual 3A controls, and OS video effects.
    ///
    /// Every per-session method takes a non-zero `session_id: u32` returned by `open_session`.
    /// Async methods deliver their result to an `on_done` callback and return an optional
    /// `request_id: u64` that can be passed to `cancel` while the request is in flight (`None`
    /// means the request finished inline).
    #[nv_hybrid_module(
        name = "Camera",
        binding = "direct",
        impl = "host",
        interface_id = 0x0019,
        surface_scoped = true,
        web_config = "CameraWebConfig",
        contract = "crate::CameraRules"
    )]
    pub trait CameraSpec {
        /// Queries what camera hardware and capture features the current device supports.
        ///
        /// Check [`CameraCapabilities::has_camera`] before presenting capture controls; on
        /// simulators or desktops without a webcam it is `false` and
        /// [`CameraCapabilities::max_concurrent_sessions`] is `0`.
        fn capabilities(&self) -> Result<CameraCapabilities, NvModStatus>;
        /// Reads the current OS camera permission state without showing a system prompt.
        ///
        /// When `include_audio` is `true`, returns [`CameraPermissionState::Granted`] only if
        /// both camera and microphone permissions are granted, and
        /// [`CameraPermissionState::Denied`] if either was refused.
        fn check_permission(&self, include_audio: bool) -> Result<CameraPermissionState, NvModStatus>;
        /// Requests OS camera permission (and microphone permission when `include_audio` is
        /// `true`), prompting the user if the permission is still
        /// [`CameraPermissionState::NotDetermined`].
        ///
        /// If camera permission is already decided, it reports that state without re-prompting;
        /// with `include_audio = true`, the microphone prompt is still shown while microphone
        /// access is `NotDetermined`. Returns `Some(request_id)` (`u64`) while pending so the
        /// caller can pass it to `cancel`, or `None` if resolved inline.
        async fn request_permission(
            &self,
            include_audio: bool,
        ) -> Result<CameraPermissionState, NvModStatus>;
        /// Returns all camera devices currently attached to the system.
        ///
        /// Pass a device's [`CameraDeviceInfo::id`] to `list_formats` or
        /// [`CameraSessionConfig::device_id`]. Subscribe to `device_list_changed` to refresh
        /// when cameras are plugged in or removed.
        ///
        /// ```no_run
        /// use nativeview_camera::DirectCameraClient;
        ///
        /// if let Some(camera) = DirectCameraClient::new() {
        ///     let devices = camera.list_devices().unwrap_or_default();
        ///     for dev in &devices {
        ///         let _formats = camera.list_formats(&dev.id);
        ///     }
        /// }
        /// ```
        fn list_devices(&self) -> Result<Vec<CameraDeviceInfo>, NvModStatus>;
        /// Lists the supported capture formats for the device identified by `device_id` (a
        /// [`CameraDeviceInfo::id`] returned by `list_devices`).
        ///
        /// Each returned [`CameraFormatInfo::format_id`] (`u32`) is scoped to that device and
        /// can be passed in [`CameraSessionConfig::format_id`]. Fails with `NotFound` when
        /// `device_id` does not match an available camera.
        fn list_formats(&self, device_id: String) -> Result<Vec<CameraFormatInfo>, NvModStatus>;
        /// Opens a capture session for the requested camera, format, and outputs, delivering a
        /// non-zero `session_id: u32` to `on_done`.
        ///
        /// Pass the returned `session_id` to every other per-session call (`take_photo`,
        /// `set_zoom`, `close_session`, etc.). The session stays open until `close_session` is
        /// called or its owning window closes. Returns `Some(request_id)` (`u64`) while opening
        /// asynchronously, which can be passed to `cancel`.
        ///
        /// ```no_run
        /// use nativeview_camera::{CameraPosition, CameraSessionConfig, DirectCameraClient};
        ///
        /// if let Some(camera) = DirectCameraClient::new() {
        ///     let config = CameraSessionConfig {
        ///         position: CameraPosition::Back,
        ///         enable_photo: true,
        ///         active: true,
        ///         ..CameraSessionConfig::default()
        ///     };
        ///     let _request_id = camera.open_session(
        ///         config,
        ///         Box::new(|res| {
        ///             if let Ok(session_id) = res {
        ///                 assert_ne!(session_id, 0);
        ///             }
        ///         }),
        ///     );
        /// }
        /// ```
        async fn open_session(&self, config: CameraSessionConfig) -> Result<u32, NvModStatus>;
        /// Reconfigures an open session (`session_id: u32`, non-zero id from `open_session`)
        /// to a different device, format, frame rate, or output set.
        ///
        /// Fails with `NotFound` if `session_id` is unknown or already closed. Returns
        /// `Some(request_id)` (`u64`) while reconfiguration is in flight, which can be passed
        /// to `cancel`.
        async fn configure_session(
            &self,
            session_id: u32,
            config: CameraSessionConfig,
        ) -> Result<(), NvModStatus>;
        /// Starts (`active = true`) or pauses (`active = false`) frame streaming on
        /// `session_id: u32` (returned by `open_session`) without releasing the session.
        ///
        /// Emits `session_state_changed` with [`CameraSessionState::Active`] or
        /// [`CameraSessionState::Ready`].
        fn set_active(&self, session_id: u32, active: bool) -> Result<(), NvModStatus>;
        /// Closes `session_id: u32` (returned by `open_session`), stops active streams and
        /// recordings, and releases the camera hardware for other apps.
        ///
        /// After this call succeeds, `session_id` is invalid and further calls using it fail
        /// with `NotFound`.
        fn close_session(&self, session_id: u32) -> Result<(), NvModStatus>;
        /// Sets the optical/digital zoom factor on `session_id: u32` immediately.
        ///
        /// `zoom` (`f32`) is a positive multiplier where `1.0` is the standard wide view (and
        /// values below `1.0` reach ultra-wide lenses on multi-cam devices). Values are clamped
        /// to `[device.min_zoom, device.max_zoom]`; non-finite or `<= 0.0` values fail with
        /// `InvalidArg`.
        ///
        /// ```no_run
        /// use nativeview_camera::DirectCameraClient;
        ///
        /// if let Some(camera) = DirectCameraClient::new() {
        ///     let session_id: u32 = 1;
        ///     let _ = camera.set_zoom(session_id, 2.0);
        /// }
        /// ```
        fn set_zoom(&self, session_id: u32, zoom: f32) -> Result<(), NvModStatus>;
        /// Sets the continuous torch (flashlight) mode on `session_id: u32` to
        /// [`CameraTorchMode::Off`], [`CameraTorchMode::On`], or [`CameraTorchMode::Auto`].
        ///
        /// Fails with `Unsupported` when the active camera has no torch
        /// ([`CameraDeviceInfo::has_torch`] is `false`).
        ///
        /// ```no_run
        /// use nativeview_camera::{CameraTorchMode, DirectCameraClient};
        ///
        /// if let Some(camera) = DirectCameraClient::new() {
        ///     let session_id: u32 = 1;
        ///     let _ = camera.set_torch(session_id, CameraTorchMode::On);
        /// }
        /// ```
        fn set_torch(&self, session_id: u32, mode: CameraTorchMode) -> Result<(), NvModStatus>;
        /// Focuses and meters auto exposure on `session_id: u32` at normalized sensor
        /// coordinates `(x, y)`.
        ///
        /// Both `x` and `y` (`f32`) must be in `0.0..=1.0`, where `(0.0, 0.0)` is the top-left
        /// corner and `(1.0, 1.0)` is the bottom-right corner. Values outside `0.0..=1.0` or
        /// non-finite fail with `InvalidArg`. Use [`crate::orientation::map_view_point_to_sensor`]
        /// to convert a preview tap into these coordinates.
        fn focus_point(&self, session_id: u32, x: f32, y: f32) -> Result<(), NvModStatus>;
        /// Adjusts auto-exposure brightness on `session_id: u32` by `ev` (`f32`) exposure-value
        /// stops (`ev > 0.0` brightens, `ev < 0.0` darkens, `0.0` resets to neutral).
        ///
        /// Clamped to `[device.min_exposure_bias, device.max_exposure_bias]`; non-finite values
        /// fail with `InvalidArg`.
        fn set_exposure_bias(&self, session_id: u32, ev: f32) -> Result<(), NvModStatus>;
        /// Smoothly animates zoom on `session_id: u32` toward `zoom` (`f32`, clamped to
        /// `[device.min_zoom, device.max_zoom]`).
        ///
        /// `rate` (`f32`) is the ramp speed in zoom doublings per second (e.g. `2.0` doubles
        /// zoom twice per second, moving from `1.0x` to `4.0x` in 1 second), clamped to
        /// `0.1..=100.0`. Non-finite or non-positive values fail with `InvalidArg`.
        fn ramp_zoom(&self, session_id: u32, zoom: f32, rate: f32) -> Result<(), NvModStatus>;
        /// Stops an active `ramp_zoom` transition on `session_id: u32`, leaving zoom at its
        /// current factor.
        fn cancel_zoom_ramp(&self, session_id: u32) -> Result<(), NvModStatus>;
        /// Switches `session_id: u32` to manual exposure with fixed sensitivity and shutter
        /// duration.
        ///
        /// - `iso` (`f32`): sensor ISO sensitivity (e.g. `400.0`), clamped to
        ///   `[device.min_iso, device.max_iso]`.
        /// - `duration_ns` (`u64`): shutter exposure time in nanoseconds (e.g. `8_333_333` for
        ///   1/120 s), clamped to `[device.min_exposure_duration_ns, device.max_exposure_duration_ns]`.
        ///
        /// Requires [`CameraDeviceInfo::supports_manual_3a`]; fails with `Unsupported` on
        /// devices without manual exposure or `InvalidArg` for non-finite/non-positive inputs.
        fn set_manual_exposure(&self, session_id: u32, iso: f32, duration_ns: u64) -> Result<(), NvModStatus>;
        /// Configures white balance on `session_id: u32`.
        ///
        /// - `mode`: [`CameraWhiteBalanceMode::Auto`], [`CameraWhiteBalanceMode::Manual`], or
        ///   [`CameraWhiteBalanceMode::Locked`].
        /// - `temperature_k` (`f32`): color temperature in Kelvin (`2000.0..=10000.0`, matching
        ///   [`crate::policy::CAMERA_POLICY`], e.g. `5600.0` for daylight); applied and clamped
        ///   only in `Manual` mode.
        /// - `tint` (`f32`): green-to-magenta shift (`-150.0..=150.0`, negative shifts green,
        ///   positive shifts magenta); applied only in `Manual` mode.
        ///
        /// Non-finite `temperature_k` or `tint` fails with `InvalidArg` in every mode, and
        /// `temperature_k <= 0.0` fails with `InvalidArg` when `mode` is
        /// [`CameraWhiteBalanceMode::Manual`].
        fn set_white_balance(
            &self,
            session_id: u32,
            mode: CameraWhiteBalanceMode,
            temperature_k: f32,
            tint: f32,
        ) -> Result<(), NvModStatus>;
        /// Independently locks (`true`) or unlocks (`false`) auto focus (`lock_af`), auto
        /// exposure (`lock_ae`), and auto white balance (`lock_awb`) on `session_id: u32`.
        ///
        /// Use this to hold focus, exposure, and color temperature steady across consecutive
        /// captures.
        fn set_3a_lock(
            &self,
            session_id: u32,
            lock_af: bool,
            lock_ae: bool,
            lock_awb: bool,
        ) -> Result<(), NvModStatus>;
        /// Captures a still photo on `session_id: u32` (requires
        /// [`CameraSessionConfig::enable_photo`]) and delivers [`CapturedPhoto`] to `on_done`.
        ///
        /// - `opts.quality` (`u8`): JPEG/HEIF quality in `1..=100`, where `0` uses the platform
        ///   default (values `> 100` fail with `InvalidArg`).
        /// - `opts.flash`: [`CameraFlashMode::Off`], [`CameraFlashMode::On`], or
        ///   [`CameraFlashMode::Auto`].
        /// - `opts.output_path`: optional destination file path (`None` writes to a temporary
        ///   file and returns the path in [`CapturedPhoto::file_path`]).
        ///
        /// Returns `Some(request_id)` (`u64`) while capture is in flight, which can be passed
        /// to `cancel`.
        ///
        /// ```no_run
        /// use nativeview_camera::{
        ///     CameraFlashMode, DirectCameraClient, PhotoCaptureFormat, PhotoCaptureOptions,
        /// };
        ///
        /// if let Some(camera) = DirectCameraClient::new() {
        ///     let session_id: u32 = 1;
        ///     let opts = PhotoCaptureOptions {
        ///         flash: CameraFlashMode::Off,
        ///         quality: 90,
        ///         enable_hdr: false,
        ///         enable_shutter_sound: true,
        ///         output_path: None,
        ///         format: PhotoCaptureFormat::Jpeg,
        ///         preserve_exif: true,
        ///     };
        ///     let _request_id = camera.take_photo(
        ///         session_id,
        ///         opts,
        ///         Box::new(|res| {
        ///             if let Ok(photo) = res {
        ///                 let _path = photo.file_path;
        ///             }
        ///         }),
        ///     );
        /// }
        /// ```
        async fn take_photo(
            &self,
            session_id: u32,
            opts: PhotoCaptureOptions,
        ) -> Result<CapturedPhoto, NvModStatus>;
        /// Saves the current live preview frame of `session_id: u32` silently at preview
        /// resolution and delivers [`CapturedPhoto`] to `on_done`.
        ///
        /// `opts.quality` (`u8`) is `1..=100`, with `0` selecting the default quality (`85`).
        /// Returns `Some(request_id)` (`u64`) while encoding asynchronously, which can be passed
        /// to `cancel`.
        ///
        /// ```no_run
        /// use nativeview_camera::{DirectCameraClient, PhotoCaptureFormat, SnapshotOptions};
        ///
        /// if let Some(camera) = DirectCameraClient::new() {
        ///     let session_id: u32 = 1;
        ///     let opts = SnapshotOptions {
        ///         quality: 85,
        ///         output_path: None,
        ///         format: PhotoCaptureFormat::Jpeg,
        ///     };
        ///     let _request_id = camera.take_snapshot(
        ///         session_id,
        ///         opts,
        ///         Box::new(|res| {
        ///             if let Ok(snap) = res {
        ///                 let _size = (snap.width, snap.height);
        ///             }
        ///         }),
        ///     );
        /// }
        /// ```
        async fn take_snapshot(
            &self,
            session_id: u32,
            opts: SnapshotOptions,
        ) -> Result<CapturedPhoto, NvModStatus>;
        /// Starts video recording on `session_id: u32` (requires
        /// [`CameraSessionConfig::enable_video`]) to `opts.output_path`.
        ///
        /// - `opts.max_duration_ms` (`u64`): automatic stop limit in milliseconds (`0` = no limit).
        /// - `opts.max_file_size_bytes` (`u64`): automatic stop size in bytes (`0` = no limit).
        /// - `opts.video_bitrate_bps` (`u32`): target bitrate in bits per second (`0` = encoder default).
        ///
        /// While recording, `recording_progress` events report elapsed `duration_ms: u64` and
        /// `bytes_written: u64`. Returns `Some(request_id)` (`u64`) while starting, which can
        /// be passed to `cancel`.
        ///
        /// ```no_run
        /// use nativeview_camera::{DirectCameraClient, RecordingOptions};
        ///
        /// if let Some(camera) = DirectCameraClient::new() {
        ///     let session_id: u32 = 1;
        ///     let opts = RecordingOptions {
        ///         output_path: "/tmp/clip.mp4".to_owned(),
        ///         enable_audio: true,
        ///         max_duration_ms: 60_000,
        ///         max_file_size_bytes: 0,
        ///         video_bitrate_bps: 0,
        ///     };
        ///     let _request_id = camera.start_recording(session_id, opts, Box::new(|_res| {}));
        /// }
        /// ```
        async fn start_recording(
            &self,
            session_id: u32,
            opts: RecordingOptions,
        ) -> Result<(), NvModStatus>;
        /// Pauses an active video recording on `session_id: u32`.
        ///
        /// Time spent paused is excluded from [`RecordedVideo::duration_ms`] and the recorded
        /// video stream. Fails with `NotFound` when no recorder is active on native hosts (or
        /// `InvalidArg` on web and in-memory backends).
        fn pause_recording(&self, session_id: u32) -> Result<(), NvModStatus>;
        /// Resumes a paused video recording on `session_id: u32`.
        ///
        /// Fails with `NotFound` when no recorder is active on native hosts (or `InvalidArg` on
        /// web/in-memory backends when no recording is active, and on web when not paused).
        /// Calling `resume_recording` while already actively recording is idempotent (`Ok(())`)
        /// on Windows and in-memory backends.
        fn resume_recording(&self, session_id: u32) -> Result<(), NvModStatus>;
        /// Stops the active or paused recording on `session_id: u32`, finalizes the video file,
        /// and delivers [`RecordedVideo`] (`duration_ms: u64`, `bytes_written: u64`, pixel
        /// `width`/`height`, `has_audio`) to `on_done`.
        ///
        /// Returns `Some(request_id)` (`u64`) while finalizing asynchronously, which can be
        /// passed to `cancel`.
        async fn stop_recording(&self, session_id: u32) -> Result<RecordedVideo, NvModStatus>;
        /// Reads the current OS video effects state ([`CameraVideoEffectsState`]) for
        /// `session_id: u32`, or the device-level default state when `session_id == 0`.
        fn get_video_effects(&self, session_id: u32) -> Result<CameraVideoEffectsState, NvModStatus>;
        /// Turns an OS video effect (`effect`) on (`enabled = true`) or off (`enabled = false`)
        /// for `session_id: u32`.
        ///
        /// When [`CameraVideoEffectsState::can_control_effects_in_app`] is `false`, only
        /// [`CameraVideoEffectKind::CenterStage`] can be toggled programmatically; use
        /// `show_system_video_effects_ui` for user-controlled effects.
        fn set_video_effect_enabled(
            &self,
            session_id: u32,
            effect: CameraVideoEffectKind,
            enabled: bool,
        ) -> Result<(), NvModStatus>;
        /// Adjusts the strength (`value: f32`) of an OS video effect on `session_id: u32`.
        ///
        /// - For [`CameraVideoEffectKind::Portrait`]: simulated aperture f-number within
        ///   `[portrait_aperture_min, portrait_aperture_max]` (smaller blurs more, e.g. `2.8`).
        /// - For [`CameraVideoEffectKind::StudioLight`]: normalized intensity in `0.0..=1.0`.
        fn set_video_effect_intensity(
            &self,
            session_id: u32,
            effect: CameraVideoEffectKind,
            value: f32,
        ) -> Result<(), NvModStatus>;
        /// Sets the replacement background image for `session_id: u32` to a file path or URL
        /// (`url`). Pass an empty string (`""`) to restore the OS default background.
        fn set_background_replacement_url(
            &self,
            session_id: u32,
            url: String,
        ) -> Result<(), NvModStatus>;
        /// Triggers an animated OS reaction overlay (`reaction`, such as hearts or fireworks)
        /// on `session_id: u32`'s video stream.
        fn perform_reaction(
            &self,
            session_id: u32,
            reaction: CameraReactionKind,
        ) -> Result<(), NvModStatus>;
        /// Opens the OS video effects menu (macOS 12+, iOS 15+) so the user can toggle effects
        /// that the platform does not allow apps to switch programmatically.
        fn show_system_video_effects_ui(&self) -> Result<(), NvModStatus>;

        /// Fired when a camera is connected or disconnected; call `list_devices` to refresh.
        #[event]
        fn device_list_changed(&self);
        /// Fired when a capture session transitions to a new lifecycle state (for example
        /// [`CameraSessionState::Active`] after `open_session`).
        #[event]
        fn session_state_changed(
            &self,
            /// Non-zero session id returned by `open_session`.
            session_id: u32,
            /// New lifecycle state of the session.
            state: CameraSessionState,
        );
        /// Fired when the OS interrupts a running session; the session resumes automatically
        /// once the interruption ends.
        #[event]
        fn interrupted(
            &self,
            /// Non-zero session id of the interrupted session.
            session_id: u32,
            /// Why the OS paused the session.
            reason: CameraInterruptionReason,
        );
        /// Fired when the device's thermal level changes.
        #[event]
        fn thermal_state_changed(
            &self,
            /// Current thermal severity level.
            state: CameraThermalState,
        );
        /// Fired periodically while recording video with cumulative duration and file size.
        #[event]
        fn recording_progress(
            &self,
            /// Non-zero session id of the recording session.
            session_id: u32,
            /// Recorded duration so far in milliseconds, excluding paused intervals.
            duration_ms: u64,
            /// Bytes written to the output video file so far.
            bytes_written: u64,
        );
        /// Fired when an asynchronous hardware or storage error occurs after a call returned
        /// (for example, disk full during recording).
        #[event]
        fn error(
            &self,
            /// Affected session id, or `0` when the error is not tied to a single session.
            session_id: u32,
            /// Numeric [`CameraErrorCode`] discriminant (for example `1001` for `DiskFull`).
            code: u32,
            /// Diagnostic message for logging; not localized for end users.
            message: String,
        );
        /// Fired when OS video effects change either from app calls or from the system menu.
        #[event]
        fn video_effects_changed(
            &self,
            /// Non-zero session id whose effects state changed, or `0` for device-wide updates.
            session_id: u32,
            /// Updated OS video effects state.
            state: CameraVideoEffectsState,
        );
        /// Fired when a barcode or QR code is decoded on a session with `barcode_scan.enabled = true`.
        #[event]
        fn barcode_detected(
            &self,
            /// Decoded barcode payload, symbology, and normalized sensor bounds.
            barcode: BarcodeDetected,
        );
    }
}
pub use ffi::*;
