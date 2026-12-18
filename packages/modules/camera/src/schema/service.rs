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
