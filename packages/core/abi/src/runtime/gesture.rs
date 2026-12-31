//! Gesture policy defaults ([`PRESS_POLICY`] and [`GESTURE_POLICY`], `nv_policy!`) and the live OS values hosts report
//! through [`super::NvRuntimeApi::set_gesture_settings`] ([`NvGestureSettings`]).
//!
//! The policy is the fallback; hosts pass what their OS reports (Android `ViewConfiguration`,
//! Win32 `SM_CXDRAG` / `GetDoubleClickTime`, GTK `GtkSettings`, Qt `QStyleHints`, Apple
//! `NSEvent.doubleClickInterval`, Flutter `MediaQuery.gestureSettings`), once and again on change
//! (Android's long-press timeout is an accessibility setting). A `0` field keeps the policy value.

use core::mem::{align_of, size_of};

use nativeview_abi_macros::NvAbi;

use crate::id::DurationMs;
use crate::policy::{PolicyConsumer, PolicyHome, PolicyLang};

crate::nv_policy! {
    /// What makes a contact a press. The core gesture arena applies it, and each host to the press that
    /// moves the focus (`nativeview_engine::press_focus`). The Flutter canvas reports
    /// `MediaQuery.gestureSettings` over these defaults.
    pub policy PRESS_POLICY = "press" in PolicyHome::Core, consumers [
        PolicyConsumer { lang: PolicyLang::C, path: "packages/core/host-cxx/include/nv/host/focus_press.hpp" },
        PolicyConsumer { lang: PolicyLang::Swift, path: "packages/core/host-swift/Sources/NativeViewHost/scene/FocusPress.swift" },
        PolicyConsumer { lang: PolicyLang::Java, path: "packages/core/host-java/src/main/java/io/github/nativeview/host/FocusPress.java" },
        PolicyConsumer { lang: PolicyLang::Dart, path: "packages/backends/flutter/lib/" },
    ];
    /// Touch / pen travel (logical px) before a contact stops being a tap (Android 8 dp).
    pub const TOUCH_SLOP_DP: u32 = 8;
    /// Hold time (ms) before a touch contact requests a context menu.
    pub const LONG_PRESS_MS: u32 = 500;
    /// Capacity of the core `PointerTable` (simultaneously tracked active pointers).
    pub const MAX_ACTIVE_POINTERS: usize = 10;
}

crate::nv_policy! {
    /// Defaults of the other gestures. The core gesture arena applies them. The Flutter canvas reports
    /// them with its [`PRESS_POLICY`] values.
    pub policy GESTURE_POLICY = "gesture" in PolicyHome::Core, consumers [
        PolicyConsumer { lang: PolicyLang::Dart, path: "packages/backends/flutter/lib/" },
    ];
    /// Mouse travel (logical px) before a press becomes a drag (Win32 `SM_CXDRAG` / 2).
    pub const MOUSE_DRAG_SLOP_PX: u32 = 4;
    /// Maximum gap (ms) between the taps of a double tap / click.
    pub const DOUBLE_TAP_MS: u32 = 300;
    /// Minimum release velocity (logical px/s) that starts a fling.
    pub const MIN_FLING_DP_S: u32 = 50;
}

/// Live OS gesture settings (24 bytes); a `0` field keeps the [`PRESS_POLICY`] or [`GESTURE_POLICY`] default and
/// `max_pointers` is clamped to [`MAX_ACTIVE_POINTERS`].
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, NvAbi)]
#[nativeview_abi(size = 24)]
pub struct NvGestureSettings {
    /// Touch/pen slop distance in logical dp before a tap becomes a drag (`0` = policy default).
    #[nativeview_abi(offset = 0)]
    pub touch_slop_dp: f32,
    /// Mouse slop distance in logical px before a click becomes a drag (`0` = policy default).
    #[nativeview_abi(offset = 4)]
    pub mouse_drag_slop_px: f32,
    /// Hold duration before triggering long-press (`0` = policy default).
    #[nativeview_abi(offset = 8)]
    pub long_press_ms: DurationMs,
    /// Maximum inter-tap interval for double-tap/double-click (`0` = policy default).
    #[nativeview_abi(offset = 12)]
    pub double_tap_ms: DurationMs,
    /// Minimum release velocity in logical dp/s to initiate a fling (`0` = policy default).
    #[nativeview_abi(offset = 16)]
    pub min_fling_dp_s: f32,
    /// Maximum simultaneous tracked pointers (`0` = policy default; clamped to [`MAX_ACTIVE_POINTERS`]).
    #[nativeview_abi(offset = 20)]
    pub max_pointers: u32,
}

impl NvGestureSettings {
    /// The policy defaults.
    pub const DEFAULT: Self = Self {
        touch_slop_dp: TOUCH_SLOP_DP as f32,
        mouse_drag_slop_px: MOUSE_DRAG_SLOP_PX as f32,
        long_press_ms: DurationMs(LONG_PRESS_MS),
        double_tap_ms: DurationMs(DOUBLE_TAP_MS),
        min_fling_dp_s: MIN_FLING_DP_S as f32,
        max_pointers: MAX_ACTIVE_POINTERS as u32,
    };

    /// `self` with every `0` (or non-finite / negative) field replaced by its policy default and
    /// `max_pointers` clamped to `1..=MAX_ACTIVE_POINTERS`.
    pub fn resolved(self) -> Self {
        let f = |v: f32, d: f32| if v.is_finite() && v > 0.0 { v } else { d };
        let u = |v: u32, d: u32| if v > 0 { v } else { d };
        let ms = |v: DurationMs, d: DurationMs| DurationMs(u(v.0, d.0));
        let d = Self::DEFAULT;
        Self {
            touch_slop_dp: f(self.touch_slop_dp, d.touch_slop_dp),
            mouse_drag_slop_px: f(self.mouse_drag_slop_px, d.mouse_drag_slop_px),
            long_press_ms: ms(self.long_press_ms, d.long_press_ms),
            double_tap_ms: ms(self.double_tap_ms, d.double_tap_ms),
            min_fling_dp_s: f(self.min_fling_dp_s, d.min_fling_dp_s),
            max_pointers: u(self.max_pointers, d.max_pointers).min(d.max_pointers),
        }
    }
}

const _: () = {
    assert!(size_of::<NvGestureSettings>() == 24);
    assert!(align_of::<NvGestureSettings>() == 4);
};
