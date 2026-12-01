//! Native OS haptics backends delegating to:
//! - Apple (macOS `NSHapticFeedbackManager` / iOS `UIFeedbackGenerator`): canonical `nve_haptics_apple_core.m`
//! - Other targets (Linux / Windows / WASM): honest [`ServiceError::Unsupported`].

use nve_host_services::ServiceError;

use crate::{HapticsBackend, ImpactStyle, NotificationHaptic};

/// Native OS [`HapticsBackend`] (macOS/iOS via `NveHapticsAppleCore`, honest `Unsupported` elsewhere).
#[derive(Debug, Default, Clone, Copy)]
pub struct NativeHaptics;

impl NativeHaptics {
    pub const fn new() -> Self {
        Self
    }
}

impl HapticsBackend for NativeHaptics {
    fn impact(&self, style: ImpactStyle) -> Result<(), ServiceError> {
        platform::impact(style)
    }

    fn notification(&self, kind: NotificationHaptic) -> Result<(), ServiceError> {
        platform::notification(kind)
    }

    fn selection(&self) -> Result<(), ServiceError> {
        platform::selection()
    }
}

#[cfg(any(target_os = "macos", target_os = "ios"))]
mod platform {
    use nve_abi::NveModStatus;
    use nve_host_services::ServiceError;

    use crate::{ImpactStyle, NotificationHaptic};

    const STATUS_OK: i32 = 0;

    const _: () = {
        assert!(STATUS_OK == NveModStatus::Ok.as_i32());
        assert!(ImpactStyle::Light as u8 == 1);
        assert!(ImpactStyle::Medium as u8 == 2);
        assert!(ImpactStyle::Heavy as u8 == 3);
        assert!(ImpactStyle::Soft as u8 == 4);
        assert!(ImpactStyle::Rigid as u8 == 5);
        assert!(NotificationHaptic::Success as u8 == 1);
        assert!(NotificationHaptic::Warning as u8 == 2);
        assert!(NotificationHaptic::Error as u8 == 3);
    };

    unsafe extern "C" {
        fn nve_haptics_apple_rs_impact(style: u8) -> i32;
        fn nve_haptics_apple_rs_notification(kind: u8) -> i32;
        fn nve_haptics_apple_rs_selection() -> i32;
    }

    fn map_haptics_status(rc: i32) -> Result<(), ServiceError> {
        if rc == STATUS_OK {
            return Ok(());
        }
        if rc == NveModStatus::Unsupported.as_i32() {
            return Err(ServiceError::Unsupported);
        }
        if rc == NveModStatus::InvalidArg.as_i32() {
            return Err(ServiceError::InvalidArg("invalid haptic discriminant".into()));
        }
        Err(ServiceError::IoError(format!("Apple haptics failed (status {rc})")))
    }

    pub fn impact(style: ImpactStyle) -> Result<(), ServiceError> {
        // SAFETY: Pure C-ABI call into `NveHapticsAppleCore` with validated `ImpactStyle` byte.
        map_haptics_status(unsafe { nve_haptics_apple_rs_impact(style as u8) })
    }

    pub fn notification(kind: NotificationHaptic) -> Result<(), ServiceError> {
        // SAFETY: Pure C-ABI call into `NveHapticsAppleCore` with validated `NotificationHaptic` byte.
        map_haptics_status(unsafe { nve_haptics_apple_rs_notification(kind as u8) })
    }

    pub fn selection() -> Result<(), ServiceError> {
        // SAFETY: Pure C-ABI call into `NveHapticsAppleCore`.
        map_haptics_status(unsafe { nve_haptics_apple_rs_selection() })
    }
}

#[cfg(not(any(target_os = "macos", target_os = "ios")))]
mod platform {
    use nve_host_services::ServiceError;

    use crate::{ImpactStyle, NotificationHaptic};

    pub fn impact(_style: ImpactStyle) -> Result<(), ServiceError> {
        Err(ServiceError::Unsupported)
    }

    pub fn notification(_kind: NotificationHaptic) -> Result<(), ServiceError> {
        Err(ServiceError::Unsupported)
    }

    pub fn selection() -> Result<(), ServiceError> {
        Err(ServiceError::Unsupported)
    }
}

#[cfg(all(test, target_os = "macos"))]
mod apple_core_tests {
    use crate::{HapticsBackend, ImpactStyle, NativeHaptics, NotificationHaptic};

    #[test]
    fn rust_apple_haptics_core_dispatches_all_variants() {
        let h = NativeHaptics::new();
        for style in [
            ImpactStyle::Light,
            ImpactStyle::Medium,
            ImpactStyle::Heavy,
            ImpactStyle::Soft,
            ImpactStyle::Rigid,
        ] {
            h.impact(style).unwrap();
        }
        for kind in [
            NotificationHaptic::Success,
            NotificationHaptic::Warning,
            NotificationHaptic::Error,
        ] {
            h.notification(kind).unwrap();
        }
        h.selection().unwrap();
    }
}
