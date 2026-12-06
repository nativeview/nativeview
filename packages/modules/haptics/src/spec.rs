#[nativeview_hybrid_macros::nativeview_hybrid_spec(namespace = "haptics")]
pub mod ffi {
    /// Impact intensity style for `DirectHapticsClient::impact`.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum ImpactStyle {
        Light = 1,
        Medium = 2,
        Heavy = 3,
        Soft = 4,
        Rigid = 5,
    }

    /// Notification feedback style for `DirectHapticsClient::notification`.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum NotificationHaptic {
        Success = 1,
        Warning = 2,
        Error = 3,
    }

    /// Semantic interaction feedback style for toggle transitions and long-press recognition.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum InteractionHaptic {
        ToggleOn = 1,
        ToggleOff = 2,
        LongPress = 3,
    }

    /// Flat haptic style identifier for `HapticsSpec::prepare` and declarative `nv.haptic` rows.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum HapticStyle {
        Selection = 1,
        ImpactLight = 2,
        ImpactMedium = 3,
        ImpactHeavy = 4,
        ImpactSoft = 5,
        ImpactRigid = 6,
        NotificationSuccess = 7,
        NotificationWarning = 8,
        NotificationError = 9,
        ToggleOn = 10,
        ToggleOff = 11,
        LongPress = 12,
    }

    /// Tactile haptic feedback host capability (`interface_id = 0x0016`).
    #[nv_hybrid_module(
        name = "Haptics",
        binding = "direct",
        impl = "host",
        interface_id = 0x0016
    )]
    #[batchable]
    pub trait HapticsSpec {
        /// Triggers an impact haptic pulse with the requested intensity style.
        fn impact(&self, style: ImpactStyle) -> Result<(), NvModStatus>;
        /// Triggers a notification haptic pattern (success, warning, or error).
        fn notification(&self, kind: NotificationHaptic) -> Result<(), NvModStatus>;
        /// Triggers a lightweight selection-tick haptic.
        fn selection(&self) -> Result<(), NvModStatus>;
        /// Triggers a semantic interaction haptic (`ToggleOn`, `ToggleOff`, or `LongPress`).
        fn interaction(&self, kind: InteractionHaptic) -> Result<(), NvModStatus>;
        /// Pre-warms the platform haptic generator for `style` (e.g. on `PointerDown`) to cut first-tap latency.
        fn prepare(&self, style: HapticStyle) -> Result<(), NvModStatus>;
    }
}
pub use ffi::*;
