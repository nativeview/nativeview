use std::ffi::c_void;
use std::sync::Weak;

use nativeview_abi::NvModStatus;

use super::{map_permission, map_status, on_raw_os_event, NativeNotificationsInner, RawEventCb};
use crate::spec::{NotificationPermission, NotificationRequest};

#[repr(C)]
struct NvNotificationsWinHost {
    _private: [u8; 0],
}

#[repr(C)]
struct RawShowRequest {
    id: *const u8,
    id_len: usize,
    title: *const u8,
    title_len: usize,
    body: *const u8,
    body_len: usize,
    subtitle: *const u8,
    subtitle_len: usize,
    tag: *const u8,
    tag_len: usize,
    urgency: u8,
    silent: u8,
    action_count: usize,
}

unsafe extern "C" {
    fn nv_notifications_win_rs_create(
        on_event: RawEventCb,
        ctx: *mut c_void,
    ) -> *mut NvNotificationsWinHost;
    fn nv_notifications_win_rs_destroy(host: *mut NvNotificationsWinHost);
    fn nv_notifications_win_rs_check_permission(
        host: *mut NvNotificationsWinHost,
        out_perm: *mut u8,
    ) -> i32;
    fn nv_notifications_win_rs_show(
        host: *mut NvNotificationsWinHost,
        req: *const RawShowRequest,
    ) -> i32;
    fn nv_notifications_win_rs_cancel(
        host: *mut NvNotificationsWinHost,
        id: *const u8,
        id_len: usize,
    ) -> i32;
    fn nv_notifications_win_rs_cancel_all(host: *mut NvNotificationsWinHost) -> i32;
}

pub struct OsHost {
    raw: *mut NvNotificationsWinHost,
    ctx: *mut Weak<NativeNotificationsInner>,
}

// SAFETY: `NvNotificationsWinHost` synchronizes access with an internal `CRITICAL_SECTION`.
unsafe impl Send for OsHost {}
// SAFETY: `NvNotificationsWinHost` methods are thread-safe and `raw`/`ctx` only mutate in `Drop`.
unsafe impl Sync for OsHost {}

impl Drop for OsHost {
    fn drop(&mut self) {
        // SAFETY: destroy joins the Win32 message thread before freeing `ctx`.
        unsafe {
            if !self.raw.is_null() {
                nv_notifications_win_rs_destroy(self.raw);
                self.raw = std::ptr::null_mut();
            }
            if !self.ctx.is_null() {
                drop(Box::from_raw(self.ctx));
                self.ctx = std::ptr::null_mut();
            }
        }
    }
}

impl OsHost {
    pub fn new(weak: Weak<NativeNotificationsInner>) -> Self {
        let ctx = Box::into_raw(Box::new(weak));
        // SAFETY: `ctx` stays alive until `Drop` joins the message thread first.
        let raw = unsafe { nv_notifications_win_rs_create(on_raw_os_event, ctx.cast()) };
        Self { raw, ctx }
    }

    pub fn check_permission(&self) -> Result<NotificationPermission, NvModStatus> {
        if self.raw.is_null() {
            return Err(NvModStatus::Unsupported);
        }
        let mut perm: u8 = 0;
        // SAFETY: `self.raw` and `&mut perm` are valid for the call.
        let rc = unsafe { nv_notifications_win_rs_check_permission(self.raw, &mut perm) };
        if rc == 0 {
            Ok(map_permission(perm))
        } else {
            Err(map_status(rc))
        }
    }

    pub fn request_permission(
        &self,
        on_done: Box<dyn FnOnce(Result<NotificationPermission, NvModStatus>) + Send>,
    ) -> Option<u64> {
        on_done(self.check_permission());
        None
    }

    pub fn cancel_request(&self, _request_id: u64) {}

    pub fn show(&self, req: &NotificationRequest) -> Result<(), NvModStatus> {
        if self.raw.is_null() {
            return Err(NvModStatus::Unsupported);
        }
        let raw_req = RawShowRequest {
            id: req.id.as_ptr(),
            id_len: req.id.len(),
            title: req.title.as_ptr(),
            title_len: req.title.len(),
            body: req.body.as_ptr(),
            body_len: req.body.len(),
            subtitle: req
                .subtitle
                .as_deref()
                .map_or(std::ptr::null(), str::as_ptr),
            subtitle_len: req.subtitle.as_deref().map_or(0, str::len),
            tag: req.tag.as_deref().map_or(std::ptr::null(), str::as_ptr),
            tag_len: req.tag.as_deref().map_or(0, str::len),
            urgency: req.urgency as u8,
            silent: u8::from(req.silent),
            action_count: req.action_labels.len(),
        };
        // SAFETY: all pointers borrow from `req` for this synchronous call.
        let rc = unsafe { nv_notifications_win_rs_show(self.raw, &raw_req) };
        if rc == 0 {
            Ok(())
        } else {
            Err(map_status(rc))
        }
    }

    pub fn cancel(&self, id: &str) -> Result<(), NvModStatus> {
        if self.raw.is_null() {
            return Err(NvModStatus::Unsupported);
        }
        // SAFETY: `id` bytes remain valid for the duration of the FFI call.
        let rc = unsafe { nv_notifications_win_rs_cancel(self.raw, id.as_ptr(), id.len()) };
        if rc == 0 {
            Ok(())
        } else {
            Err(map_status(rc))
        }
    }

    pub fn cancel_all(&self) -> Result<(), NvModStatus> {
        if self.raw.is_null() {
            return Err(NvModStatus::Unsupported);
        }
        // SAFETY: `self.raw` is a valid host handle.
        let rc = unsafe { nv_notifications_win_rs_cancel_all(self.raw) };
        if rc == 0 {
            Ok(())
        } else {
            Err(map_status(rc))
        }
    }
}
