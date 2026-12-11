#[nativeview_hybrid_macros::nativeview_hybrid_spec(namespace = "haptics")]
pub mod ffi {
    /// Impact intensity style for `DirectHapticsClient::impact`.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum ImpactStyle {
        /// A light tap, e.g. a small button press.
        Light = 1,
        /// A medium tap, e.g. snapping a slider to a step.
        Medium = 2,
        /// A strong tap, e.g. dropping an item into place.
        Heavy = 3,
        /// A soft, cushioned tap, e.g. touching a flexible element.
        Soft = 4,
        /// A sharp, firm tap, e.g. hitting a hard stop.
        Rigid = 5,
    }

    /// Notification feedback style for `DirectHapticsClient::notification`.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum NotificationHaptic {
        /// The action completed, e.g. a payment went through.
        Success = 1,
        /// The action needs attention, e.g. a field is nearly invalid.
        Warning = 2,
        /// The action failed, e.g. a form submission was rejected.
        Error = 3,
    }

    /// Feedback style for switch toggles and long-press recognition.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum InteractionHaptic {
        /// A switch or checkbox turned on.
        ToggleOn = 1,
        /// A switch or checkbox turned off.
        ToggleOff = 2,
        /// A long press was recognized, e.g. opening a context menu.
        LongPress = 3,
    }

    /// Any haptic style as one identifier, used by `HapticsSpec::prepare`.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum HapticStyle {
        /// A light selection tick, e.g. scrolling a picker wheel.
        Selection = 1,
        /// Same as `ImpactStyle::Light`.
        ImpactLight = 2,
        /// Same as `ImpactStyle::Medium`.
        ImpactMedium = 3,
        /// Same as `ImpactStyle::Heavy`.
        ImpactHeavy = 4,
        /// Same as `ImpactStyle::Soft`.
        ImpactSoft = 5,
        /// Same as `ImpactStyle::Rigid`.
        ImpactRigid = 6,
        /// Same as `NotificationHaptic::Success`.
        NotificationSuccess = 7,
        /// Same as `NotificationHaptic::Warning`.
        NotificationWarning = 8,
        /// Same as `NotificationHaptic::Error`.
        NotificationError = 9,
        /// Same as `InteractionHaptic::ToggleOn`.
        ToggleOn = 10,
        /// Same as `InteractionHaptic::ToggleOff`.
        ToggleOff = 11,
        /// Same as `InteractionHaptic::LongPress`.
        LongPress = 12,
    }

    /// Tactile haptic feedback (vibration taps) played by the device.
    #[nv_hybrid_module(
        name = "Haptics",
        binding = "direct",
        impl = "host",
        interface_id = 0x0016
    )]
    #[batchable]
    pub trait HapticsSpec {
        /// Plays an impact haptic pulse with the requested intensity style.
        fn impact(&self, style: ImpactStyle) -> Result<(), NvModStatus>;
        /// Plays a notification haptic pattern (success, warning, or error).
        fn notification(&self, kind: NotificationHaptic) -> Result<(), NvModStatus>;
        /// Plays a lightweight selection-tick haptic.
        fn selection(&self) -> Result<(), NvModStatus>;
        /// Plays a semantic interaction haptic (`ToggleOn`, `ToggleOff`, or `LongPress`).
        fn interaction(&self, kind: InteractionHaptic) -> Result<(), NvModStatus>;
        /// Warms up the haptic hardware for `style`, e.g. on pointer down, so the
        /// next feedback plays with less delay. Returns `Err` with the status on failure.
        fn prepare(&self, style: HapticStyle) -> Result<(), NvModStatus>;
    }
}
pub use ffi::*;
