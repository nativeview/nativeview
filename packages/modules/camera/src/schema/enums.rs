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
