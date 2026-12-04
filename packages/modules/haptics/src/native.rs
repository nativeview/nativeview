//! Native OS haptics backends delegating to:
//! - Apple (macOS `NSHapticFeedbackManager` / iOS `UIFeedbackGenerator`): canonical `nv_haptics_apple_core.m`
//! - Other targets (Linux / Windows / WASM): honest [`NvModStatus::Unsupported`].

use nativeview_abi::NvModStatus;

use crate::{HapticsBackend, ImpactStyle, NotificationHaptic};

/// Native OS [`HapticsBackend`] (macOS/iOS via `NativeViewHapticsAppleCore`, honest `Unsupported` elsewhere).
#[derive(Debug, Default, Clone, Copy)]
pub struct NativeHaptics;

impl NativeHaptics {
    pub const fn new() -> Self {
        Self
    }
}

impl HapticsBackend for NativeHaptics {
    fn impact(&self, style: ImpactStyle) -> Result<(), NvModStatus> {
        platform::impact(style)
    }

    fn notification(&self, kind: NotificationHaptic) -> Result<(), NvModStatus> {
        platform::notification(kind)
    }

    fn selection(&self) -> Result<(), NvModStatus> {
        platform::selection()
    }
}

#[cfg(any(target_os = "macos", target_os = "ios"))]
mod platform {
    use nativeview_abi::NvModStatus;

    use crate::{ImpactStyle, NotificationHaptic};

    const STATUS_OK: i32 = 0;

    const _: () = {
        assert!(STATUS_OK == NvModStatus::Ok.as_i32());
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
        fn nv_haptics_apple_rs_impact(style: u8) -> i32;
        fn nv_haptics_apple_rs_notification(kind: u8) -> i32;
        fn nv_haptics_apple_rs_selection() -> i32;
    }

    fn map_haptics_status(rc: i32) -> Result<(), NvModStatus> {
        if rc == STATUS_OK {
            return Ok(());
        }
        if rc == NvModStatus::Unsupported.as_i32() {
            return Err(NvModStatus::Unsupported);
        }
        if rc == NvModStatus::InvalidArg.as_i32() {
            return Err(NvModStatus::InvalidArg);
        }
        Err(NvModStatus::IoError)
    }

    pub fn impact(style: ImpactStyle) -> Result<(), NvModStatus> {
        // SAFETY: Pure C-ABI call into `NativeViewHapticsAppleCore` with validated `ImpactStyle` byte.
        map_haptics_status(unsafe { nv_haptics_apple_rs_impact(style as u8) })
    }

    pub fn notification(kind: NotificationHaptic) -> Result<(), NvModStatus> {
        // SAFETY: Pure C-ABI call into `NativeViewHapticsAppleCore` with validated `NotificationHaptic` byte.
        map_haptics_status(unsafe { nv_haptics_apple_rs_notification(kind as u8) })
    }

    pub fn selection() -> Result<(), NvModStatus> {
        // SAFETY: Pure C-ABI call into `NativeViewHapticsAppleCore`.
        map_haptics_status(unsafe { nv_haptics_apple_rs_selection() })
    }
}

#[cfg(not(any(target_os = "macos", target_os = "ios")))]
mod platform {
    use nativeview_abi::NvModStatus;

    use crate::{ImpactStyle, NotificationHaptic};

    pub fn impact(_style: ImpactStyle) -> Result<(), NvModStatus> {
        Err(NvModStatus::Unsupported)
    }

    pub fn notification(_kind: NotificationHaptic) -> Result<(), NvModStatus> {
        Err(NvModStatus::Unsupported)
    }

    pub fn selection() -> Result<(), NvModStatus> {
        Err(NvModStatus::Unsupported)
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
