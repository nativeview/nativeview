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
    }
}
pub use ffi::*;
