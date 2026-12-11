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

    /// Camera service: permissions, device discovery, capture sessions, photos, video, and
    /// live controls. Calls that take a `session_id` act on a session from `open_session`.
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
        /// What the device's camera hardware supports.
        fn capabilities(&self) -> Result<CameraCapabilities, NvModStatus>;
        /// Current permission state, without prompting. `include_audio = true` also requires
        /// microphone access for `Granted`.
        fn check_permission(&self, include_audio: bool) -> Result<CameraPermissionState, NvModStatus>;
        /// Shows the OS permission prompt if the user has not been asked yet and reports the
        /// answer. When the camera state is already decided, it reports that state without a
        /// prompt; with `include_audio = true` it still prompts for the microphone while the
        /// microphone state is `NotDetermined`.
        async fn request_permission(
            &self,
            include_audio: bool,
        ) -> Result<CameraPermissionState, NvModStatus>;
        /// The cameras available now. Listen to `device_list_changed` to refresh when a
        /// camera is plugged in or removed.
        fn list_devices(&self) -> Result<Vec<CameraDeviceInfo>, NvModStatus>;
        /// The capture formats of the device with [`CameraDeviceInfo::id`] `device_id`.
        fn list_formats(&self, device_id: String) -> Result<Vec<CameraFormatInfo>, NvModStatus>;
        /// Opens a capture session and returns its id (never `0`), used by every other call.
        /// The session stays open until `close_session` or until its window closes.
        async fn open_session(&self, config: CameraSessionConfig) -> Result<u32, NvModStatus>;
        /// Switches a session to a new camera, format, or set of outputs.
        async fn configure_session(
            &self,
            session_id: u32,
            config: CameraSessionConfig,
        ) -> Result<(), NvModStatus>;
        /// Starts (`true`) or pauses (`false`) the session's frame stream.
        fn set_active(&self, session_id: u32, active: bool) -> Result<(), NvModStatus>;
        /// Closes the session and releases the camera for other apps.
        fn close_session(&self, session_id: u32) -> Result<(), NvModStatus>;
        /// Sets the zoom factor at once, e.g. `2.0`; clamped to the device's zoom range.
        fn set_zoom(&self, session_id: u32, zoom: f32) -> Result<(), NvModStatus>;
        /// Turns the torch off, on, or to automatic.
        fn set_torch(&self, session_id: u32, mode: CameraTorchMode) -> Result<(), NvModStatus>;
        /// Focuses and meters at a point of the camera image, with `(0.0, 0.0)` the top-left
        /// and `(1.0, 1.0)` the bottom-right corner. Use [`crate::orientation`] to convert a
        /// tap on the preview into these coordinates.
        fn focus_point(&self, session_id: u32, x: f32, y: f32) -> Result<(), NvModStatus>;
        /// Brightens (positive) or darkens (negative) auto exposure by `ev` stops, e.g. `-1.0`;
        /// clamped to the device's exposure bias range.
        fn set_exposure_bias(&self, session_id: u32, ev: f32) -> Result<(), NvModStatus>;
        /// Zooms smoothly to `zoom`. `rate` is the speed in doublings per second, e.g. `2.0`
        /// goes from 1x to 4x in one second; clamped to `0.1..=100.0`.
        fn ramp_zoom(&self, session_id: u32, zoom: f32, rate: f32) -> Result<(), NvModStatus>;
        /// Stops a `ramp_zoom` at the current zoom factor.
        fn cancel_zoom_ramp(&self, session_id: u32) -> Result<(), NvModStatus>;
        /// Switches to manual exposure with the given ISO (e.g. `400.0`) and shutter time in
        /// nanoseconds (e.g. `8_333_333` for 1/120 s). Requires
        /// [`CameraDeviceInfo::supports_manual_3a`].
        fn set_manual_exposure(&self, session_id: u32, iso: f32, duration_ns: u64) -> Result<(), NvModStatus>;
        /// Sets the white balance mode. For `Manual`, `temperature_k` is the color temperature
        /// in Kelvin (e.g. `5600.0` for daylight) and `tint` shifts green (negative) to magenta
        /// (positive); both are ignored for `Auto` and `Locked`. A `NaN` or infinite
        /// `temperature_k` or `tint` fails with `InvalidArg` in every mode.
        fn set_white_balance(
            &self,
            session_id: u32,
            mode: CameraWhiteBalanceMode,
            temperature_k: f32,
            tint: f32,
        ) -> Result<(), NvModStatus>;
        /// Freezes (`true`) or releases (`false`) auto focus, auto exposure, and auto white
        /// balance, each on its own. Use it to keep settings fixed across a series of shots.
        fn set_3a_lock(
            &self,
            session_id: u32,
            lock_af: bool,
            lock_ae: bool,
            lock_awb: bool,
        ) -> Result<(), NvModStatus>;
        /// Takes a full-resolution photo. The session needs `enable_photo`.
        async fn take_photo(
            &self,
            session_id: u32,
            opts: PhotoCaptureOptions,
        ) -> Result<CapturedPhoto, NvModStatus>;
        /// Saves the current preview frame: instant and silent, at preview resolution.
        async fn take_snapshot(
            &self,
            session_id: u32,
            opts: SnapshotOptions,
        ) -> Result<CapturedPhoto, NvModStatus>;
        /// Starts recording video to `opts.output_path`. The session needs `enable_video`.
        /// `recording_progress` events report duration and size while it runs.
        async fn start_recording(
            &self,
            session_id: u32,
            opts: RecordingOptions,
        ) -> Result<(), NvModStatus>;
        /// Pauses the recording; the paused time is left out of the video.
        fn pause_recording(&self, session_id: u32) -> Result<(), NvModStatus>;
        /// Continues a paused recording.
        fn resume_recording(&self, session_id: u32) -> Result<(), NvModStatus>;
        /// Stops recording, finishes the file, and returns its details.
        async fn stop_recording(&self, session_id: u32) -> Result<RecordedVideo, NvModStatus>;
        /// Current OS video effects state for a session, or for the device with
        /// `session_id = 0`.
        fn get_video_effects(&self, session_id: u32) -> Result<CameraVideoEffectsState, NvModStatus>;
        /// Switches a video effect on or off. When
        /// [`CameraVideoEffectsState::can_control_effects_in_app`] is `false`, only
        /// `CenterStage` can be switched by the app.
        fn set_video_effect_enabled(
            &self,
            session_id: u32,
            effect: CameraVideoEffectKind,
            enabled: bool,
        ) -> Result<(), NvModStatus>;
        /// Sets an effect's strength: the f-number for `Portrait` (e.g. `2.8`) or `0.0..=1.0`
        /// for `StudioLight`.
        fn set_video_effect_intensity(
            &self,
            session_id: u32,
            effect: CameraVideoEffectKind,
            value: f32,
        ) -> Result<(), NvModStatus>;
        /// Sets the background replacement image (a file path or URL); an empty string
        /// restores the OS default.
        fn set_background_replacement_url(
            &self,
            session_id: u32,
            url: String,
        ) -> Result<(), NvModStatus>;
        /// Plays a reaction overlay such as hearts or fireworks on the session's video.
        fn perform_reaction(
            &self,
            session_id: u32,
            reaction: CameraReactionKind,
        ) -> Result<(), NvModStatus>;
        /// Opens the OS video effects menu (macOS 12+, iOS 15+), where the user switches
        /// effects the app cannot switch itself.
        fn show_system_video_effects_ui(&self) -> Result<(), NvModStatus>;

        /// A camera was connected or disconnected; call `list_devices` again.
        #[event]
        fn device_list_changed(&self);
        /// A session changed state, e.g. to `Active` after `open_session`.
        #[event]
        fn session_state_changed(&self, session_id: u32, state: CameraSessionState);
        /// The OS stopped a running session; it resumes on its own when the cause ends.
        #[event]
        fn interrupted(&self, session_id: u32, reason: CameraInterruptionReason);
        /// The device's temperature level changed.
        #[event]
        fn thermal_state_changed(&self, state: CameraThermalState);
        /// Sent periodically while recording, with the length so far and the file size.
        #[event]
        fn recording_progress(&self, session_id: u32, duration_ms: u64, bytes_written: u64);
        /// Something went wrong after a call returned, e.g. the disk filled up while
        /// recording. `code` is a [`CameraErrorCode`] value.
        #[event]
        fn error(&self, session_id: u32, code: u32, message: String);
        /// The video effects state changed, from the app or from the OS menu.
        #[event]
        fn video_effects_changed(&self, session_id: u32, state: CameraVideoEffectsState);
    }
}
pub use ffi::*;
