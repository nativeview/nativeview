#[nativeview_hybrid_macros::nativeview_hybrid_spec(namespace = "camera")]
pub mod ffi {
    /// OS camera (and optional microphone) permission authorization state.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum CameraPermissionState {
        NotDetermined = 0,
        Granted = 1,
        Denied = 2,
        Restricted = 3,
    }

    /// Physical mounting position of a camera device.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum CameraPosition {
        Back = 0,
        Front = 1,
        External = 2,
        Unknown = 3,
    }

    /// Optical lens / virtual multi-cam device classification.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum CameraLensKind {
        Wide = 0,
        UltraWide = 1,
        Telephoto = 2,
        Dual = 3,
        DualWide = 4,
        Triple = 5,
        TrueDepth = 6,
        External = 7,
        Unknown = 8,
    }

    /// Continuous torch / flashlight illumination mode.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum CameraTorchMode {
        Off = 0,
        On = 1,
        Auto = 2,
    }

    /// Still-photo flash firing mode.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum CameraFlashMode {
        Off = 0,
        On = 1,
        Auto = 2,
    }

    /// Video stabilization policy requested for capture sessions.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum CameraStabilizationMode {
        Off = 0,
        Standard = 1,
        Cinematic = 2,
        Auto = 3,
    }

    /// Pixel buffer format reported for device formats and frame streams.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum CameraPixelFormatKind {
        Bgra8 = 0,
        Rgba8 = 1,
        Nv12 = 2,
        P010 = 3,
        Yuv420_888 = 4,
    }

    /// Lifecycle state of an active camera capture session.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum CameraSessionState {
        Idle = 0,
        Ready = 1,
        Active = 2,
        Interrupted = 3,
        Closed = 4,
    }

    /// Reason a live camera session was interrupted by the OS or hardware.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum CameraInterruptionReason {
        Backgrounded = 0,
        InUseByAnotherClient = 1,
        AudioDeviceInUse = 2,
        SystemPressure = 3,
        DeviceDisconnected = 4,
        Unknown = 5,
    }

    /// Device thermal pressure level reported by the host platform.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum CameraThermalState {
        Nominal = 0,
        Fair = 1,
        Serious = 2,
        Critical = 3,
    }

    /// Discriminant for priority-ordered soft constraints during format negotiation.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum CameraConstraintKind {
        PhotoResolution = 0,
        VideoResolution = 1,
        Fps = 2,
        VideoHdr = 3,
        PhotoHdr = 4,
        Stabilization = 5,
        LowLightBoost = 6,
    }

    /// White-balance operating mode for live capture sessions.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum CameraWhiteBalanceMode {
        Auto = 0,
        Manual = 1,
        Locked = 2,
    }

    /// Output container/encoding format requested for still photo capture.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum PhotoCaptureFormat {
        Jpeg = 0,
        Heif = 1,
        RawDng = 2,
        AppleProRaw = 3,
        RawPlusJpeg = 4,
    }

    /// Quality vs. latency prioritization policy for session still-photo capture.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum CameraPhotoQualityPrioritization {
        Balanced = 0,
        Speed = 1,
        Quality = 2,
    }

    /// OS camera video effect toggle / intensity target.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum CameraVideoEffectKind {
        CenterStage = 0,
        Portrait = 1,
        StudioLight = 2,
        BackgroundReplacement = 3,
        Reactions = 4,
        ReactionGestures = 5,
    }

    /// Live OS camera reaction effect overlay trigger.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum CameraReactionKind {
        Heart = 0,
        ThumbsUp = 1,
        ThumbsDown = 2,
        Balloons = 3,
        Rain = 4,
        Confetti = 5,
        Lasers = 6,
        Fireworks = 7,
    }

    /// Snapshot of OS camera video effects state (Center Stage, Portrait, Studio Light,
    /// Background Replacement, Reactions, and Hand Gestures).
    #[nv_hybrid_struct]
    pub struct CameraVideoEffectsState {
        pub center_stage_supported: bool,
        pub center_stage_enabled: bool,
        pub center_stage_active: bool,
        pub portrait_supported: bool,
        pub portrait_enabled: bool,
        pub portrait_active: bool,
        pub portrait_aperture: f32,
        pub portrait_aperture_min: f32,
        pub portrait_aperture_max: f32,
        pub studio_light_supported: bool,
        pub studio_light_enabled: bool,
        pub studio_light_active: bool,
        pub studio_light_intensity: f32,
        pub background_replacement_supported: bool,
        pub background_replacement_enabled: bool,
        pub background_replacement_active: bool,
        pub background_replacement_url: String,
        pub reactions_supported: bool,
        pub reactions_enabled: bool,
        pub reaction_gestures_enabled: bool,
        pub can_perform_reactions: bool,
        pub can_control_effects_in_app: bool,
        pub supports_system_effects_ui: bool,
        pub available_reactions: Vec<CameraReactionKind>,
    }

    /// Discrete pixel dimensions (`width` x `height`).
    #[nv_hybrid_struct]
    pub struct CameraDimensions {
        pub width: u32,
        pub height: u32,
    }

    /// Stable structured error codes emitted on `CameraEvent::Error { code, .. }`.
    #[repr(u32)]
    #[nv_hybrid_enum]
    pub enum CameraErrorCode {
        DiskFull = 1001,
        ThermalShutdown = 1002,
        HardwareDisconnected = 1003,
        UnsupportedFormat = 1004,
        ManualControlUnsupported = 1005,
    }

    /// 8-byte C-ABI POD capability advertisement (zero heap allocation).
    #[repr(C)]
    #[nv_hybrid_struct(size = 8)]
    pub struct CameraCapabilities {
        #[offset(0)]
        pub has_camera: bool,
        #[offset(1)]
        pub supports_photo: bool,
        #[offset(2)]
        pub supports_video_recording: bool,
        #[offset(3)]
        pub supports_torch: bool,
        #[offset(4)]
        pub supports_multi_cam: bool,
        #[offset(5)]
        pub supports_hdr: bool,
        #[offset(6)]
        pub supports_raw: bool,
        #[offset(7)]
        pub max_concurrent_sessions: u8,
    }

    /// Enumerated physical or virtual camera device descriptor.
    #[nv_hybrid_struct]
    pub struct CameraDeviceInfo {
        pub id: String,
        pub name: String,
        pub position: CameraPosition,
        pub lens_kind: CameraLensKind,
        pub has_flash: bool,
        pub has_torch: bool,
        pub is_multi_cam: bool,
        pub min_zoom: f32,
        pub max_zoom: f32,
        pub neutral_zoom: f32,
        pub min_exposure_bias: f32,
        pub max_exposure_bias: f32,
        pub sensor_orientation_deg: u16,
        pub min_iso: f32,
        pub max_iso: f32,
        pub min_exposure_duration_ns: u64,
        pub max_exposure_duration_ns: u64,
        pub supports_manual_3a: bool,
        pub supports_wb_gains: bool,
        pub supports_raw: bool,
        pub virtual_switch_over_zoom_factors: Vec<f32>,
    }

    /// One advertised capture format on a camera device.
    #[nv_hybrid_struct]
    pub struct CameraFormatInfo {
        pub format_id: u32,
        pub photo_width: u32,
        pub photo_height: u32,
        pub video_width: u32,
        pub video_height: u32,
        pub min_fps: f32,
        pub max_fps: f32,
        pub supports_video_hdr: bool,
        pub supports_photo_hdr: bool,
        pub supports_low_light_boost: bool,
        pub pixel_format: CameraPixelFormatKind,
        pub supported_stabilization: Vec<CameraStabilizationMode>,
        pub supported_photo_dimensions: Vec<CameraDimensions>,
    }

    /// One priority-ordered soft constraint for [`CameraSessionConfig`].
    #[nv_hybrid_struct]
    pub struct CameraConstraint {
        pub kind: CameraConstraintKind,
        pub target_width: u32,
        pub target_height: u32,
        pub target_fps: f32,
        pub target_bool: bool,
        pub stabilization: CameraStabilizationMode,
    }

    /// Structural topology configuration for opening or reconfiguring a camera session.
    #[nv_hybrid_struct]
    pub struct CameraSessionConfig {
        pub device_id: String,
        pub position: CameraPosition,
        pub lens_kind: CameraLensKind,
        pub format_id: Option<u32>,
        pub constraints: Vec<CameraConstraint>,
        pub enable_photo: bool,
        pub enable_video: bool,
        pub enable_audio: bool,
        pub enable_frame_processor: bool,
        pub target_fps: f32,
        pub zoom: f32,
        pub torch: CameraTorchMode,
        pub stabilization: CameraStabilizationMode,
        pub active: bool,
        pub enable_hdr: bool,
        pub enable_multi_cam: bool,
        pub photo_quality_prioritization: CameraPhotoQualityPrioritization,
        pub max_photo_dimensions: Option<CameraDimensions>,
    }

    /// Still-photo capture parameters.
    #[nv_hybrid_struct]
    pub struct PhotoCaptureOptions {
        pub flash: CameraFlashMode,
        pub quality: u8,
        pub enable_hdr: bool,
        pub enable_shutter_sound: bool,
        pub output_path: Option<String>,
        pub format: PhotoCaptureFormat,
        pub preserve_exif: bool,
    }

    /// Fast preview-frame snapshot parameters (zero shutter lag, silent, no flash/RAW/EXIF).
    #[nv_hybrid_struct]
    pub struct SnapshotOptions {
        pub quality: u8,
        pub output_path: Option<String>,
        pub format: PhotoCaptureFormat,
    }

    /// Metadata returned when a still photo capture completes.
    #[nv_hybrid_struct]
    pub struct CapturedPhoto {
        pub file_path: String,
        pub width: u32,
        pub height: u32,
        pub orientation_deg: u16,
        pub is_mirrored: bool,
        pub timestamp_ns: u64,
        pub raw_file_path: Option<String>,
        pub iso: f32,
        pub exposure_duration_ns: u64,
        pub aperture_f_number: f32,
        pub focal_length_mm: f32,
    }

    /// Video recording parameters.
    #[nv_hybrid_struct]
    pub struct RecordingOptions {
        pub output_path: String,
        pub enable_audio: bool,
        pub max_duration_ms: u64,
        pub max_file_size_bytes: u64,
        pub video_bitrate_bps: u32,
    }

    /// Metadata returned when a video recording finishes.
    #[nv_hybrid_struct]
    pub struct RecordedVideo {
        pub file_path: String,
        pub duration_ms: u64,
        pub bytes_written: u64,
        pub width: u32,
        pub height: u32,
        pub has_audio: bool,
    }

    /// DOM names the browser camera host's preview binding shares with `CameraWebSystem`
    /// (`nativeview_camera_web::preview`), handed to `createCameraHost` as its config.
    #[nv_hybrid_struct]
    pub struct CameraWebConfig {
        /// Event dispatched on a preview `<video>` to (re)bind its stream.
        pub preview_event: String,
        /// Attribute naming a preview's session.
        pub session_attr: String,
        /// Attribute carrying a preview's mirror mode.
        pub mirror_attr: String,
        /// The mirror attribute's value for `CameraMirrorMode::Auto` (the host mirrors front cameras).
        pub mirror_auto: String,
    }

    /// Cross-platform OS camera capture control-plane service (`interface_id = 0x0019`).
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
        /// Returns the host's native camera capability flags (8-byte POD, 0-alloc).
        fn capabilities(&self) -> Result<CameraCapabilities, NvModStatus>;
        /// Synchronously queries current camera (and optionally microphone) permission state.
        fn check_permission(&self, include_audio: bool) -> Result<CameraPermissionState, NvModStatus>;
        /// Requests OS camera (and optionally microphone) permission asynchronously.
        async fn request_permission(
            &self,
            include_audio: bool,
        ) -> Result<CameraPermissionState, NvModStatus>;
        /// Enumerates currently available physical and virtual camera devices.
        fn list_devices(&self) -> Result<Vec<CameraDeviceInfo>, NvModStatus>;
        /// Enumerates advertised capture formats for a specific `device_id`.
        fn list_formats(&self, device_id: String) -> Result<Vec<CameraFormatInfo>, NvModStatus>;
        /// Opens a new capture session and returns its non-zero `session_id`.
        async fn open_session(&self, config: CameraSessionConfig) -> Result<u32, NvModStatus>;
        /// Reconfigures an existing session's structural topology.
        async fn configure_session(
            &self,
            session_id: u32,
            config: CameraSessionConfig,
        ) -> Result<(), NvModStatus>;
        /// Starts (`active = true`) or pauses (`active = false`) a configured session.
        fn set_active(&self, session_id: u32, active: bool) -> Result<(), NvModStatus>;
        /// Tears down and releases a capture session.
        fn close_session(&self, session_id: u32) -> Result<(), NvModStatus>;
        /// Adjusts optical/digital zoom factor lock-free without reconfiguring the session (POD, 0-alloc).
        fn set_zoom(&self, session_id: u32, zoom: f32) -> Result<(), NvModStatus>;
        /// Adjusts continuous torch mode lock-free (POD, 0-alloc).
        fn set_torch(&self, session_id: u32, mode: CameraTorchMode) -> Result<(), NvModStatus>;
        /// Triggers focus/metering at normalized sensor coordinates `(x, y)` in `0.0..=1.0` (POD, 0-alloc).
        fn focus_point(&self, session_id: u32, x: f32, y: f32) -> Result<(), NvModStatus>;
        /// Adjusts exposure compensation bias in EV stops lock-free (POD, 0-alloc).
        fn set_exposure_bias(&self, session_id: u32, ev: f32) -> Result<(), NvModStatus>;
        /// Smoothly ramps optical/digital zoom toward `zoom` at `rate` powers-of-two per second (POD, 0-alloc).
        fn ramp_zoom(&self, session_id: u32, zoom: f32, rate: f32) -> Result<(), NvModStatus>;
        /// Cancels any in-progress smooth zoom ramp (POD, 0-alloc).
        fn cancel_zoom_ramp(&self, session_id: u32) -> Result<(), NvModStatus>;
        /// Sets manual exposure ISO and shutter duration in nanoseconds (POD, 0-alloc).
        fn set_manual_exposure(&self, session_id: u32, iso: f32, duration_ns: u64) -> Result<(), NvModStatus>;
        /// Sets white-balance operating mode and optional Kelvin temperature / tint (POD, 0-alloc).
        fn set_white_balance(
            &self,
            session_id: u32,
            mode: CameraWhiteBalanceMode,
            temperature_k: f32,
            tint: f32,
        ) -> Result<(), NvModStatus>;
        /// Locks or unlocks auto-focus, auto-exposure, and auto-white-balance independently (POD, 0-alloc).
        fn set_3a_lock(
            &self,
            session_id: u32,
            lock_af: bool,
            lock_ae: bool,
            lock_awb: bool,
        ) -> Result<(), NvModStatus>;
        /// Captures a still photo asynchronously.
        async fn take_photo(
            &self,
            session_id: u32,
            opts: PhotoCaptureOptions,
        ) -> Result<CapturedPhoto, NvModStatus>;
        /// Captures an instant snapshot from the live preview frame buffer (zero shutter lag).
        async fn take_snapshot(
            &self,
            session_id: u32,
            opts: SnapshotOptions,
        ) -> Result<CapturedPhoto, NvModStatus>;
        /// Starts asynchronous video recording to `opts.output_path`.
        async fn start_recording(
            &self,
            session_id: u32,
            opts: RecordingOptions,
        ) -> Result<(), NvModStatus>;
        /// Pauses an active recording session (shared pause-offset PTS).
        fn pause_recording(&self, session_id: u32) -> Result<(), NvModStatus>;
        /// Resumes a paused recording session.
        fn resume_recording(&self, session_id: u32) -> Result<(), NvModStatus>;
        /// Stops recording and finalizes the container asynchronously.
        async fn stop_recording(&self, session_id: u32) -> Result<RecordedVideo, NvModStatus>;
        /// Queries live OS video-effects state (pass `session_id = 0` for host-level state).
        fn get_video_effects(&self, session_id: u32) -> Result<CameraVideoEffectsState, NvModStatus>;
        /// Enables or disables a video effect (`CenterStage` publicly; macOS Control Center effects in-app).
        fn set_video_effect_enabled(
            &self,
            session_id: u32,
            effect: CameraVideoEffectKind,
            enabled: bool,
        ) -> Result<(), NvModStatus>;
        /// Adjusts continuous effect intensity (`Portrait` aperture f-stop or `StudioLight` `0.0..=1.0`).
        fn set_video_effect_intensity(
            &self,
            session_id: u32,
            effect: CameraVideoEffectKind,
            value: f32,
        ) -> Result<(), NvModStatus>;
        /// Sets the background replacement image URL/path (empty string resets to the OS default preset).
        fn set_background_replacement_url(
            &self,
            session_id: u32,
            url: String,
        ) -> Result<(), NvModStatus>;
        /// Triggers a live reaction effect overlay (`Heart`, `ThumbsUp`, `Fireworks`, etc.) on `session_id`.
        fn perform_reaction(
            &self,
            session_id: u32,
            reaction: CameraReactionKind,
        ) -> Result<(), NvModStatus>;
        /// Opens the native OS Video Effects system UI popover (macOS 12+ / iOS 15+).
        fn show_system_video_effects_ui(&self) -> Result<(), NvModStatus>;

        /// Fired when physical/external camera devices are connected or disconnected.
        #[event]
        fn device_list_changed(&self);
        /// Fired when a session transitions lifecycle states.
        #[event]
        fn session_state_changed(&self, session_id: u32, state: CameraSessionState);
        /// Fired when the OS or hardware interrupts an active session.
        #[event]
        fn interrupted(&self, session_id: u32, reason: CameraInterruptionReason);
        /// Fired when device thermal pressure changes.
        #[event]
        fn thermal_state_changed(&self, state: CameraThermalState);
        /// Periodic progress updates while recording video.
        #[event]
        fn recording_progress(&self, session_id: u32, duration_ms: u64, bytes_written: u64);
        /// Fired when an asynchronous session or pipeline error occurs.
        #[event]
        fn error(&self, session_id: u32, code: u32, message: String);
        /// Fired whenever OS or in-app Video Effects state changes.
        #[event]
        fn video_effects_changed(&self, session_id: u32, state: CameraVideoEffectsState);
    }
}
pub use ffi::*;
