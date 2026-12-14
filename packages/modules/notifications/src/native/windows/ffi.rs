//! Raw C ABI mirror of `windows/core.h` (layouts match the C structs field for field).

use std::ffi::c_void;
use std::sync::Weak;

use nativeview_abi::NvModStatus;

use super::super::{NativeNotificationsInner, map_status};
use crate::c_abi::NvNotifCPushMessageCb;

#[repr(C)]
pub(super) struct NvNotificationsWinHost {
    pub(super) _private: [u8; 0],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct RawStr {
    pub(super) ptr: *const u8,
    pub(super) len: usize,
}

impl RawStr {
    pub(super) const EMPTY: Self = Self {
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
        s.map_or(Self::EMPTY, Self::of)
    }

    /// # Safety
    /// `ptr..ptr+len` must be readable for the returned lifetime.
    pub(super) unsafe fn as_str<'a>(self) -> Option<&'a str> {
        if self.len == 0 || self.ptr.is_null() {
            return Some("");
        }
        // SAFETY: guaranteed by the caller.
        std::str::from_utf8(unsafe { std::slice::from_raw_parts(self.ptr, self.len) }).ok()
    }
}

#[repr(C)]
pub(super) struct RawAction {
    pub(super) id: RawStr,
    pub(super) label: RawStr,
    pub(super) placeholder: RawStr,
    pub(super) submit_label: RawStr,
    pub(super) kind: u8,
    pub(super) foreground: u8,
    pub(super) destructive: u8,
}

#[repr(C)]
pub(super) struct RawAttachment {
    pub(super) uri: RawStr,
    pub(super) kind: u8,
}

#[repr(C)]
pub(super) struct RawData {
    pub(super) key: RawStr,
    pub(super) value: RawStr,
}

/// Mirror of the generated `NvHybridNotificationTrigger`.
#[repr(C)]
#[derive(Default)]
pub(super) struct RawTrigger {
    pub(super) kind: u8,
    pub(super) value_i64: i64,
    pub(super) hour: u8,
    pub(super) minute: u8,
    pub(super) weekday: u8,
    pub(super) repeats: bool,
    pub(super) exact: bool,
}

const _: () = assert!(std::mem::size_of::<RawTrigger>() == 24);

#[repr(C)]
pub(super) struct RawShowRequest {
    pub(super) id: RawStr,
    pub(super) title: RawStr,
    pub(super) body: RawStr,
    pub(super) subtitle: RawStr,
    pub(super) url: RawStr,
    pub(super) actions: *const RawAction,
    pub(super) action_count: usize,
    pub(super) attachments: *const RawAttachment,
    pub(super) attachment_count: usize,
    pub(super) data: *const RawData,
    pub(super) data_count: usize,
    pub(super) trigger: RawTrigger,
    pub(super) badge: u32,
    pub(super) has_badge: u8,
    pub(super) urgency: u8,
    pub(super) silent: u8,
    pub(super) live: *const crate::c_abi::NvNotifCLive,
}

#[repr(C)]
pub(super) struct RawToastConfig {
    pub(super) aumid: RawStr,
    pub(super) display_name: RawStr,
    pub(super) icon_path: RawStr,
    pub(super) activator_clsid: RawStr,
}

#[repr(C)]
pub(super) struct RawEvent {
    pub(super) id: RawStr,
    pub(super) action_id: RawStr,
    pub(super) reply: RawStr,
    pub(super) url: RawStr,
    pub(super) data: *const RawData,
    pub(super) data_count: usize,
    pub(super) action_index: u32,
    pub(super) kind: u8,
    pub(super) has_reply: u8,
    pub(super) foreground: u8,
}

#[repr(C)]
pub(super) struct RawPending {
    pub(super) id: RawStr,
    pub(super) title: RawStr,
    pub(super) next_fire_unix_ms: i64,
}

pub(super) type RawEventCb = unsafe extern "C" fn(ctx: *mut c_void, event: *const RawEvent);
pub(super) type RawPendingCb = unsafe extern "C" fn(ctx: *mut c_void, item: *const RawPending);
pub(super) type RawIdCb = unsafe extern "C" fn(ctx: *mut c_void, id: *const u8, id_len: usize);

unsafe extern "C" {
    pub(super) fn nv_notifications_win_rs_create(
        on_event: RawEventCb,
        on_push: NvNotifCPushMessageCb,
        ctx: *mut c_void,
    ) -> *mut NvNotificationsWinHost;
    pub(super) fn nv_notifications_win_rs_destroy(host: *mut NvNotificationsWinHost);
    pub(super) fn nv_notifications_win_rs_configure_toasts(
        host: *mut NvNotificationsWinHost,
        config: *const RawToastConfig,
    ) -> i32;
    pub(super) fn nv_notifications_win_rs_unregister_toasts(
        host: *mut NvNotificationsWinHost,
        config: *const RawToastConfig,
    ) -> i32;
    pub(super) fn nv_notifications_win_rs_capabilities(
        host: *mut NvNotificationsWinHost,
        out: *mut u8,
    ) -> i32;
    pub(super) fn nv_notifications_win_rs_check_permission(
        host: *mut NvNotificationsWinHost,
        out_perm: *mut u8,
    ) -> i32;
    pub(super) fn nv_notifications_win_rs_show(
        host: *mut NvNotificationsWinHost,
        req: *const RawShowRequest,
    ) -> i32;
    pub(super) fn nv_notifications_win_rs_cancel(
        host: *mut NvNotificationsWinHost,
        id: *const u8,
        id_len: usize,
    ) -> i32;
    pub(super) fn nv_notifications_win_rs_cancel_all(host: *mut NvNotificationsWinHost) -> i32;
    pub(super) fn nv_notifications_win_rs_list_pending(
        host: *mut NvNotificationsWinHost,
        cb: RawPendingCb,
        ctx: *mut c_void,
    ) -> i32;
    pub(super) fn nv_notifications_win_rs_list_delivered(
        host: *mut NvNotificationsWinHost,
        cb: RawIdCb,
        ctx: *mut c_void,
    ) -> i32;
    pub(super) fn nv_notifications_win_rs_set_badge(
        host: *mut NvNotificationsWinHost,
        has_count: u8,
        count: u32,
    ) -> i32;
    pub(super) fn nv_notifications_win_rs_register_push(
        host: *mut NvNotificationsWinHost,
        request_id: u64,
        cb: RawIdCb,
        ctx: *mut c_void,
    ) -> i32;
    pub(super) fn nv_notifications_win_rs_cancel_push(
        host: *mut NvNotificationsWinHost,
        request_id: u64,
    );
    pub(super) fn nv_notifications_win_rs_unregister_push(host: *mut NvNotificationsWinHost)
    -> i32;
}

pub(super) fn status(rc: i32) -> Result<(), NvModStatus> {
    if rc == 0 { Ok(()) } else { Err(map_status(rc)) }
}

/// Owns the C host; shared with WNS worker threads so a slow channel request never outlives it.
pub(super) struct Handle {
    pub(super) raw: *mut NvNotificationsWinHost,
    pub(super) ctx: *mut Weak<NativeNotificationsInner>,
}

// SAFETY: every `nv_notifications_win_*` entry point is thread-safe (SRW lock + critical sections).
unsafe impl Send for Handle {}
// SAFETY: `raw`/`ctx` are only mutated in `Drop`.
unsafe impl Sync for Handle {}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: destroy revokes the COM activator and joins the message thread before `ctx` is freed.
        unsafe {
            if !self.raw.is_null() {
                nv_notifications_win_rs_destroy(self.raw);
            }
            if !self.ctx.is_null() {
                drop(Box::from_raw(self.ctx));
            }
        }
    }
}

impl Handle {
    pub(super) fn raw(&self) -> Result<*mut NvNotificationsWinHost, NvModStatus> {
        if self.raw.is_null() {
            Err(NvModStatus::Unsupported)
        } else {
            Ok(self.raw)
        }
    }
}
