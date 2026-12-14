//! `#[repr(C)]` mirror of `nv/notifications/apple/core.h` (Rust-build symbol names).

use std::ffi::c_void;

#[repr(C)]
pub(super) struct NvNotificationsAppleHost {
    _private: [u8; 0],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct RawStr {
    pub(super) ptr: *const u8,
    pub(super) len: usize,
}

impl RawStr {
    pub(super) const NONE: Self = Self {
        ptr: std::ptr::null(),
        len: 0,
    };

    pub(super) fn of(s: &str) -> Self {
        Self {
            ptr: s.as_ptr(),
            len: s.len(),
        }
    }

    pub(super) fn opt(s: Option<&str>) -> Self {
        s.map_or(Self::NONE, Self::of)
    }

    /// Owned UTF-8 copy, or `None` when absent / not UTF-8.
    ///
    /// # Safety
    /// `ptr..ptr+len` must be readable for the duration of the call.
    pub(super) unsafe fn to_string(self) -> Option<String> {
        if self.ptr.is_null() {
            return None;
        }
        // SAFETY: guaranteed by the caller.
        let bytes = unsafe { std::slice::from_raw_parts(self.ptr, self.len) };
        std::str::from_utf8(bytes).ok().map(str::to_owned)
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct RawDataEntry {
    pub(super) key: RawStr,
    pub(super) value: RawStr,
}

#[repr(C)]
pub(super) struct RawAction {
    pub(super) id: RawStr,
    pub(super) label: RawStr,
    pub(super) input_placeholder: RawStr,
    pub(super) submit_label: RawStr,
    pub(super) kind: u8,
    pub(super) destructive: u8,
    pub(super) foreground: u8,
}

#[repr(C)]
pub(super) struct RawAttachment {
    pub(super) uri: RawStr,
    pub(super) mime_type: RawStr,
    pub(super) kind: u8,
}

#[repr(C)]
pub(super) struct RawTrigger {
    pub(super) value_i64: i64,
    pub(super) kind: u8,
    pub(super) hour: u8,
    pub(super) minute: u8,
    pub(super) weekday: u8,
    pub(super) repeats: u8,
}

#[repr(C)]
pub(super) struct RawLive {
    pub(super) rev: u64,
    pub(super) compact_label: RawStr,
    pub(super) timer_target_unix_ms: i64,
    pub(super) dismiss_after_epoch_s: i64,
    pub(super) stale_after_epoch_s: i64,
    pub(super) progress_value: f32,
    pub(super) accent_rgba: u32,
    pub(super) phase: u8,
    pub(super) has_progress: u8,
    pub(super) progress_indeterminate: u8,
    pub(super) has_accent: u8,
    pub(super) has_timer: u8,
    pub(super) timer_count_down: u8,
    pub(super) has_dismiss_after: u8,
    pub(super) has_stale_after: u8,
}

#[repr(C)]
pub(super) struct RawShowRequest {
    pub(super) id: RawStr,
    pub(super) title: RawStr,
    pub(super) body: RawStr,
    pub(super) subtitle: RawStr,
    pub(super) tag: RawStr,
    pub(super) channel_id: RawStr,
    pub(super) url: RawStr,
    pub(super) actions: *const RawAction,
    pub(super) action_count: usize,
    pub(super) attachments: *const RawAttachment,
    pub(super) attachment_count: usize,
    pub(super) data: *const RawDataEntry,
    pub(super) data_count: usize,
    pub(super) trigger: RawTrigger,
    pub(super) badge: u32,
    pub(super) has_badge: u8,
    pub(super) urgency: u8,
    pub(super) silent: u8,
    pub(super) live: *const RawLive,
}

#[repr(C)]
pub(super) struct RawEvent {
    pub(super) id: RawStr,
    pub(super) action_id: RawStr,
    pub(super) reply_text: RawStr,
    pub(super) url: RawStr,
    pub(super) data: *const RawDataEntry,
    pub(super) data_count: usize,
    pub(super) action_index: u32,
    pub(super) kind: u8,
    pub(super) is_remote: u8,
    pub(super) foreground: u8,
}

#[repr(C)]
pub(super) struct RawPushMessage {
    pub(super) id: RawStr,
    pub(super) title: RawStr,
    pub(super) body: RawStr,
    pub(super) url: RawStr,
    pub(super) data: *const RawDataEntry,
    pub(super) data_count: usize,
    pub(super) received_unix_ms: i64,
    pub(super) silent: u8,
}

#[repr(C)]
pub(super) struct RawPending {
    pub(super) id: RawStr,
    pub(super) title: RawStr,
    pub(super) channel_id: RawStr,
    pub(super) next_fire_unix_ms: i64,
    pub(super) repeats: u8,
}

#[repr(C)]
pub(super) struct RawCallbacks {
    pub(super) ctx: *mut c_void,
    pub(super) on_event: unsafe extern "C" fn(*mut c_void, *const RawEvent),
    pub(super) on_push_token: unsafe extern "C" fn(*mut c_void, RawStr, u8),
    pub(super) on_push_message: unsafe extern "C" fn(*mut c_void, *const RawPushMessage),
}

/// `NvNotificationsAppleCapabilities`.
#[repr(C)]
#[derive(Default)]
pub(super) struct RawCapabilities {
    pub(super) supports_scheduling: u8,
    pub(super) supports_repeating_schedule: u8,
    pub(super) supports_action_buttons: u8,
    pub(super) supports_inline_reply: u8,
    pub(super) supports_attachments: u8,
    pub(super) supports_app_badge: u8,
    pub(super) supports_remote_push: u8,
    pub(super) supports_silent_push: u8,
    pub(super) supports_foreground_policy: u8,
    pub(super) max_actions: u8,
    pub(super) max_attachments: u8,
    pub(super) push_transport: u8,
    pub(super) live_surface: u8,
    pub(super) supports_live_promoted: u8,
    pub(super) supports_live_progress: u8,
    pub(super) supports_live_timer: u8,
}

pub(super) type PermDoneCb = unsafe extern "C" fn(ctx: *mut c_void, status: i32, perm: u8);
pub(super) type RegisterDoneCb =
    unsafe extern "C" fn(ctx: *mut c_void, status: i32, token: RawStr, sandbox: u8);

unsafe extern "C" {
    pub(super) fn nv_notifications_apple_rs_is_bundled() -> u8;
    pub(super) fn nv_notifications_apple_rs_capabilities(out: *mut RawCapabilities);
    pub(super) fn nv_notifications_apple_rs_create(
        cbs: *const RawCallbacks,
    ) -> *mut NvNotificationsAppleHost;
    pub(super) fn nv_notifications_apple_rs_destroy(host: *mut NvNotificationsAppleHost);
    pub(super) fn nv_notifications_apple_rs_check_permission(
        host: *mut NvNotificationsAppleHost,
        out: *mut u8,
    ) -> i32;
    pub(super) fn nv_notifications_apple_rs_request_permission(
        host: *mut NvNotificationsAppleHost,
        on_done: PermDoneCb,
        ctx: *mut c_void,
    ) -> u64;
    pub(super) fn nv_notifications_apple_rs_show(
        host: *mut NvNotificationsAppleHost,
        req: *const RawShowRequest,
    ) -> i32;
    pub(super) fn nv_notifications_apple_rs_cancel(
        host: *mut NvNotificationsAppleHost,
        id: *const u8,
        len: usize,
    ) -> i32;
    pub(super) fn nv_notifications_apple_rs_cancel_all(host: *mut NvNotificationsAppleHost) -> i32;
    pub(super) fn nv_notifications_apple_rs_list_pending(
        host: *mut NvNotificationsAppleHost,
        on_item: unsafe extern "C" fn(*mut c_void, *const RawPending),
        ctx: *mut c_void,
    ) -> i32;
    pub(super) fn nv_notifications_apple_rs_list_delivered(
        host: *mut NvNotificationsAppleHost,
        on_item: unsafe extern "C" fn(*mut c_void, RawStr),
        ctx: *mut c_void,
    ) -> i32;
    pub(super) fn nv_notifications_apple_rs_set_badge_count(
        host: *mut NvNotificationsAppleHost,
        has: u8,
        count: u32,
    ) -> i32;
    pub(super) fn nv_notifications_apple_rs_set_foreground_presentation(
        host: *mut NvNotificationsAppleHost,
        flags: u8,
    ) -> i32;
    pub(super) fn nv_notifications_apple_rs_register_push(
        host: *mut NvNotificationsAppleHost,
        provisional: u8,
        on_done: RegisterDoneCb,
        ctx: *mut c_void,
    ) -> u64;
    pub(super) fn nv_notifications_apple_rs_cancel_request(
        host: *mut NvNotificationsAppleHost,
        seq: u64,
    );
    pub(super) fn nv_notifications_apple_rs_install();
    pub(super) fn nv_notifications_apple_rs_push_did_register(token: *const u8, token_len: usize);
    pub(super) fn nv_notifications_apple_rs_push_did_fail(error_code: i32);
    pub(super) fn nv_notifications_apple_rs_push_did_receive(user_info: *mut c_void) -> u8;
    pub(super) fn nv_notifications_apple_rs_unregister_push(
        host: *mut NvNotificationsAppleHost,
    ) -> i32;
}
