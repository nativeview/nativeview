//! Native OS haptics backends delegating to:
//! - Apple (macOS `NSHapticFeedbackManager` / iOS `UIFeedbackGenerator`): canonical `core.m`
//! - Windows (`Windows.Devices.Haptics.SimpleHapticsController`): canonical `windows/core.c`
//! - Other targets (Linux / WASM): honest [`NvModStatus::Unsupported`].

use nativeview_abi::NvModStatus;

use crate::{HapticStyle, HapticsBackend, ImpactStyle, InteractionHaptic, NotificationHaptic};

/// Native OS [`HapticsBackend`] (macOS/iOS via `NativeViewHapticsAppleCore`, honest `Unsupported` elsewhere).
#[derive(Debug, Default, Clone, Copy)]
pub struct NativeHaptics;

impl NativeHaptics {
    /// Creates a handle to the platform's native OS haptics engine.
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

    fn interaction(&self, kind: InteractionHaptic) -> Result<(), NvModStatus> {
        platform::interaction(kind)
    }

    fn prepare(&self, style: HapticStyle) -> Result<(), NvModStatus> {
        platform::prepare(style)
    }
}

#[cfg(any(target_os = "macos", target_os = "ios"))]
mod platform {
    use nativeview_abi::NvModStatus;

    use crate::{HapticStyle, ImpactStyle, InteractionHaptic, NotificationHaptic};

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
        assert!(InteractionHaptic::ToggleOn as u8 == 1);
        assert!(InteractionHaptic::ToggleOff as u8 == 2);
        assert!(InteractionHaptic::LongPress as u8 == 3);
        assert!(HapticStyle::Selection as u8 == 1);
        assert!(HapticStyle::LongPress as u8 == 12);
    };

    unsafe extern "C" {
        fn nv_haptics_apple_rs_impact(style: u8) -> i32;
        fn nv_haptics_apple_rs_notification(kind: u8) -> i32;
        fn nv_haptics_apple_rs_selection() -> i32;
        fn nv_haptics_apple_rs_interaction(kind: u8) -> i32;
        fn nv_haptics_apple_rs_prepare(style: u8) -> i32;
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

    pub fn interaction(kind: InteractionHaptic) -> Result<(), NvModStatus> {
        // SAFETY: Pure C-ABI call into `NativeViewHapticsAppleCore` with validated `InteractionHaptic` byte.
        map_haptics_status(unsafe { nv_haptics_apple_rs_interaction(kind as u8) })
    }

    pub fn prepare(style: HapticStyle) -> Result<(), NvModStatus> {
        // SAFETY: Pure C-ABI call into `NativeViewHapticsAppleCore` with validated `HapticStyle` byte.
        map_haptics_status(unsafe { nv_haptics_apple_rs_prepare(style as u8) })
    }
}

#[cfg(target_os = "windows")]
mod platform {
    use nativeview_abi::NvModStatus;

    use crate::{HapticStyle, ImpactStyle, InteractionHaptic, NotificationHaptic};

    unsafe extern "C" {
        fn nv_haptics_win_impact(style: u8) -> i32;
        fn nv_haptics_win_notification(kind: u8) -> i32;
        fn nv_haptics_win_selection() -> i32;
        fn nv_haptics_win_interaction(kind: u8) -> i32;
        fn nv_haptics_win_prepare(style: u8) -> i32;
    }

    fn map_haptics_status(rc: i32) -> Result<(), NvModStatus> {
        if rc == NvModStatus::Ok.as_i32() {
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
        // SAFETY: Pure C-ABI call into `windows/core.c` with validated `ImpactStyle` byte.
        map_haptics_status(unsafe { nv_haptics_win_impact(style as u8) })
    }

    pub fn notification(kind: NotificationHaptic) -> Result<(), NvModStatus> {
        // SAFETY: Pure C-ABI call into `windows/core.c` with validated `NotificationHaptic` byte.
        map_haptics_status(unsafe { nv_haptics_win_notification(kind as u8) })
    }

    pub fn selection() -> Result<(), NvModStatus> {
        // SAFETY: Pure C-ABI call into `windows/core.c`.
        map_haptics_status(unsafe { nv_haptics_win_selection() })
    }

    pub fn interaction(kind: InteractionHaptic) -> Result<(), NvModStatus> {
        // SAFETY: Pure C-ABI call into `windows/core.c` with validated `InteractionHaptic` byte.
        map_haptics_status(unsafe { nv_haptics_win_interaction(kind as u8) })
    }

    pub fn prepare(style: HapticStyle) -> Result<(), NvModStatus> {
        // SAFETY: Pure C-ABI call into `windows/core.c` with validated `HapticStyle` byte.
        map_haptics_status(unsafe { nv_haptics_win_prepare(style as u8) })
    }
}

#[cfg(not(any(target_os = "macos", target_os = "ios", target_os = "windows")))]
mod platform {
    use nativeview_abi::NvModStatus;

    use crate::{HapticStyle, ImpactStyle, InteractionHaptic, NotificationHaptic};

    pub fn impact(_style: ImpactStyle) -> Result<(), NvModStatus> {
        Err(NvModStatus::Unsupported)
    }

    pub fn notification(_kind: NotificationHaptic) -> Result<(), NvModStatus> {
        Err(NvModStatus::Unsupported)
    }

    pub fn selection() -> Result<(), NvModStatus> {
        Err(NvModStatus::Unsupported)
    }

    pub fn interaction(_kind: InteractionHaptic) -> Result<(), NvModStatus> {
        Err(NvModStatus::Unsupported)
    }

    pub fn prepare(_style: HapticStyle) -> Result<(), NvModStatus> {
        Err(NvModStatus::Unsupported)
    }
}

#[cfg(all(test, target_os = "macos"))]
mod apple_core_tests {
    use crate::{
        HapticStyle, HapticsBackend, ImpactStyle, InteractionHaptic, NativeHaptics,
        NotificationHaptic,
    };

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
        for kind in [
            InteractionHaptic::ToggleOn,
            InteractionHaptic::ToggleOff,
            InteractionHaptic::LongPress,
        ] {
            h.interaction(kind).unwrap();
        }
        for style in [
            HapticStyle::Selection,
            HapticStyle::ImpactLight,
            HapticStyle::ImpactMedium,
            HapticStyle::ImpactHeavy,
            HapticStyle::ImpactSoft,
            HapticStyle::ImpactRigid,
            HapticStyle::NotificationSuccess,
            HapticStyle::NotificationWarning,
            HapticStyle::NotificationError,
            HapticStyle::ToggleOn,
            HapticStyle::ToggleOff,
            HapticStyle::LongPress,
        ] {
            h.prepare(style).unwrap();
        }
    }
}
