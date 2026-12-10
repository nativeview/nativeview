//! Application-delegate bridge for apps that use the Rust [`crate::NativeNotifications`] backend.
//!
//! Forward the `UIApplicationDelegate` / `NSApplicationDelegate` remote-notification callbacks
//! here. Each call also reaches every other copy of the Apple core linked into the process (for
//! example the SwiftPM `NativeViewNotificationsApple` one), and calls made through
//! `NvApplePushDelegateBridge` reach this copy, so forwarding to either side is enough.

use std::ffi::c_void;

use super::ffi::{
    nv_notifications_apple_rs_install, nv_notifications_apple_rs_push_did_fail,
    nv_notifications_apple_rs_push_did_receive, nv_notifications_apple_rs_push_did_register,
};

/// Installs the notification center delegate now (call before `didFinishLaunching` returns
/// so a tap that launched the app is buffered for the first host).
pub fn install() {
    // SAFETY: idempotent; touches `UNUserNotificationCenter` only when bundled.
    unsafe { nv_notifications_apple_rs_install() }
}

/// Forwards `didRegisterForRemoteNotificationsWithDeviceToken` (the raw token bytes).
pub fn did_register(device_token: &[u8]) {
    // SAFETY: the slice is valid for the call.
    unsafe {
        nv_notifications_apple_rs_push_did_register(device_token.as_ptr(), device_token.len())
    }
}

/// Forwards `didFailToRegisterForRemoteNotificationsWithError` (its `NSError.code`).
pub fn did_fail(error_code: i32) {
    // SAFETY: plain value.
    unsafe { nv_notifications_apple_rs_push_did_fail(error_code) }
}

/// Forwards `didReceiveRemoteNotification:fetchCompletionHandler:`; returns `true` when the
/// payload produced a `push_received` event (report `UIBackgroundFetchResult.newData`).
///
/// # Safety
/// `user_info` must point to a live `NSDictionary` for the duration of the call.
pub unsafe fn did_receive(user_info: *mut c_void) -> bool {
    // SAFETY: guaranteed by the caller.
    unsafe { nv_notifications_apple_rs_push_did_receive(user_info) != 0 }
}
