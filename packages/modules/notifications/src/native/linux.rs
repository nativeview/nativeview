use std::ffi::c_void;
use std::sync::Weak;

use nativeview_abi::NvModStatus;

use super::{map_permission, map_status, NativeNotificationsInner, PlatformHost};
use crate::c_abi::{
    with_show_request, NvNotifCEvent, NvNotifCHostCallbacks, NvNotifCIdCb, NvNotifCPendingCb,
    NvNotifCPendingInfo, NvNotifCPushEndpointCb, NvNotifCPushMessage, NvNotifCShowRequest,
};
use crate::spec::{
    NotificationPermission, NotificationRequest, NotificationsCapabilities,
    PendingNotificationInfo, PushRegisterConfig, PushRegistration, PushTransportKind,
};

#[repr(C)]
struct NvNotificationsLinuxHost {
    _private: [u8; 0],
}

unsafe extern "C" {
    fn nv_notifications_linux_rs_create(
        callbacks: *const NvNotifCHostCallbacks,
    ) -> *mut NvNotificationsLinuxHost;
    fn nv_notifications_linux_rs_destroy(host: *mut NvNotificationsLinuxHost);
    fn nv_notifications_linux_rs_capabilities(
        host: *mut NvNotificationsLinuxHost,
        out_caps: *mut NotificationsCapabilities,
    ) -> i32;
    fn nv_notifications_linux_rs_check_permission(
        host: *mut NvNotificationsLinuxHost,
        out_perm: *mut u8,
    ) -> i32;
    fn nv_notifications_linux_rs_show(
        host: *mut NvNotificationsLinuxHost,
        req: *const NvNotifCShowRequest,
    ) -> i32;
    fn nv_notifications_linux_rs_cancel(
        host: *mut NvNotificationsLinuxHost,
        id: *const u8,
        id_len: usize,
    ) -> i32;
    fn nv_notifications_linux_rs_cancel_all(host: *mut NvNotificationsLinuxHost) -> i32;
    fn nv_notifications_linux_rs_list_pending(
        host: *mut NvNotificationsLinuxHost,
        visit: NvNotifCPendingCb,
        ctx: *mut c_void,
    ) -> i32;
    fn nv_notifications_linux_rs_list_delivered(
        host: *mut NvNotificationsLinuxHost,
        visit: NvNotifCIdCb,
        ctx: *mut c_void,
    ) -> i32;
    fn nv_notifications_linux_rs_set_badge(
        host: *mut NvNotificationsLinuxHost,
        count: u32,
        visible: u8,
    ) -> i32;
    fn nv_notifications_linux_rs_register_push(
        host: *mut NvNotificationsLinuxHost,
        vapid: *const u8,
        vapid_len: usize,
        on_done: NvNotifCPushEndpointCb,
        ctx: *mut c_void,
    ) -> i32;
    fn nv_notifications_linux_rs_unregister_push(
        host: *mut NvNotificationsLinuxHost,
        on_done: NvNotifCPushEndpointCb,
        ctx: *mut c_void,
    ) -> i32;
    fn nv_notifications_linux_rs_current_push(
        host: *mut NvNotificationsLinuxHost,
        visit: NvNotifCPushEndpointCb,
        ctx: *mut c_void,
    ) -> i32;
}

#[inline]
fn status(rc: i32) -> Result<(), NvModStatus> {
    if rc == 0 { Ok(()) } else { Err(map_status(rc)) }
}

/// Runs `f` on the upgraded inner state behind a C callback context, swallowing panics.
fn with_inner(ctx: *mut c_void, f: impl FnOnce(&NativeNotificationsInner)) {
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if ctx.is_null() {
            return;
        }
        // SAFETY: `ctx` is the boxed `Weak` owned by `OsHost`, alive until destroy returns.
        let weak = unsafe { &*(ctx as *const Weak<NativeNotificationsInner>) };
        if let Some(inner) = weak.upgrade() {
            f(&inner);
        }
    }));
}

/// # Safety
/// `endpoint` must be valid for `len` bytes (or null with `len == 0`).
unsafe fn unified_push_registration(endpoint: *const u8, len: usize) -> Option<PushRegistration> {
    if endpoint.is_null() || len == 0 {
        return None;
    }
    // SAFETY: guaranteed by the caller.
    let bytes = unsafe { std::slice::from_raw_parts(endpoint, len) };
    Some(PushRegistration {
        transport: PushTransportKind::UnifiedPush,
        token: std::str::from_utf8(bytes).ok()?.to_owned(),
        web_push_p256dh: None,
        web_push_auth: None,
        sandbox: false,
    })
}

unsafe extern "C" fn on_event(ctx: *mut c_void, event: *const NvNotifCEvent) {
    with_inner(ctx, |inner| {
        // SAFETY: `event` and its slices are valid for this synchronous callback.
        if let Some(record) = unsafe { event.as_ref().and_then(|e| (*e).to_record()) } {
            inner.on_os_event_record(record);
        }
    });
}

unsafe extern "C" fn on_push_message(ctx: *mut c_void, message: *const NvNotifCPushMessage) {
    with_inner(ctx, |inner| {
        // SAFETY: `message` and its slices are valid for this synchronous callback.
        if let Some(record) = unsafe { message.as_ref().and_then(|m| (*m).to_record()) } {
            inner.on_push_message(record);
        }
    });
}

unsafe extern "C" fn on_push_endpoint(ctx: *mut c_void, rc: i32, endpoint: *const u8, len: usize) {
    with_inner(ctx, |inner| {
        // SAFETY: `endpoint` is valid for `len` bytes during this synchronous callback.
        if let (0, Some(reg)) = (rc, unsafe { unified_push_registration(endpoint, len) }) {
            inner.on_push_token_changed(reg);
        }
    });
}

type RegisterDone = Box<dyn FnOnce(Result<PushRegistration, NvModStatus>) + Send>;
type UnregisterDone = Box<dyn FnOnce(Result<(), NvModStatus>) + Send>;

unsafe extern "C" fn on_register_done(ctx: *mut c_void, rc: i32, endpoint: *const u8, len: usize) {
    // SAFETY: `ctx` is the `Box<RegisterDone>` leaked by `register_push`; the core calls this once.
    let done = unsafe { Box::from_raw(ctx.cast::<RegisterDone>()) };
    let result = status(rc).and_then(|()| {
        // SAFETY: `endpoint` is valid for `len` bytes during this synchronous callback.
        unsafe { unified_push_registration(endpoint, len) }.ok_or(NvModStatus::IoError)
    });
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| done(result)));
}

unsafe extern "C" fn on_unregister_done(ctx: *mut c_void, rc: i32, _endpoint: *const u8, _len: usize) {
    // SAFETY: `ctx` is the `Box<UnregisterDone>` leaked by `unregister_push`; called once.
    let done = unsafe { Box::from_raw(ctx.cast::<UnregisterDone>()) };
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| done(status(rc))));
}

unsafe extern "C" fn collect_pending(ctx: *mut c_void, info: *const NvNotifCPendingInfo) {
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        // SAFETY: `ctx` is the `Vec` borrowed by `list_pending`; `info` slices are valid now.
        let (out, info) = unsafe { (&mut *ctx.cast::<Vec<PendingNotificationInfo>>(), &*info) };
        // SAFETY: as above.
        let (Some(id), Some(title)) = (unsafe { info.id.as_str() }, unsafe { info.title.as_str() })
        else {
            return;
        };
        out.push(PendingNotificationInfo {
            id: id.to_owned(),
            title: title.to_owned(),
            channel_id: None,
            next_fire_unix_ms: (info.has_next_fire != 0).then_some(info.next_fire_unix_ms),
            repeats: info.repeats != 0,
        });
    }));
}

unsafe extern "C" fn collect_id(ctx: *mut c_void, id: *const u8, len: usize) {
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        // SAFETY: `ctx` is the `Vec` borrowed by `list_delivered`; `id` is valid for `len` bytes.
        let (out, bytes) = unsafe { (&mut *ctx.cast::<Vec<String>>(), std::slice::from_raw_parts(id, len)) };
        if let Ok(id) = std::str::from_utf8(bytes) {
            out.push(id.to_owned());
        }
    }));
}

unsafe extern "C" fn store_endpoint(ctx: *mut c_void, _rc: i32, endpoint: *const u8, len: usize) {
    // SAFETY: `ctx` is the `Option` borrowed by `current_push`; `endpoint` is valid now.
    unsafe { *ctx.cast::<Option<PushRegistration>>() = unified_push_registration(endpoint, len) };
}

pub struct OsHost {
    raw: *mut NvNotificationsLinuxHost,
    ctx: *mut Weak<NativeNotificationsInner>,
}

// SAFETY: `NvNotificationsLinuxHost` synchronizes access with internal mutexes.
unsafe impl Send for OsHost {}
// SAFETY: `NvNotificationsLinuxHost` methods are thread-safe and `raw`/`ctx` only mutate in `Drop`.
unsafe impl Sync for OsHost {}

impl Drop for OsHost {
    fn drop(&mut self) {
        // SAFETY: destroy joins the worker (no callbacks afterwards) before `ctx` is freed.
        unsafe {
            if !self.raw.is_null() {
                nv_notifications_linux_rs_destroy(self.raw);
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
        let callbacks = NvNotifCHostCallbacks {
            ctx: ctx.cast(),
            on_event: Some(on_event),
            on_push_message: Some(on_push_message),
            on_push_endpoint: Some(on_push_endpoint),
        };
        // SAFETY: the core copies `callbacks`; `ctx` stays alive until `Drop` destroys the host.
        let raw = unsafe { nv_notifications_linux_rs_create(&callbacks) };
        Self { raw, ctx }
    }

    fn raw(&self) -> Result<*mut NvNotificationsLinuxHost, NvModStatus> {
        if self.raw.is_null() { Err(NvModStatus::Unsupported) } else { Ok(self.raw) }
    }

    pub fn check_permission(&self) -> Result<NotificationPermission, NvModStatus> {
        let mut perm: u8 = 0;
        // SAFETY: `perm` is writable for the call.
        status(unsafe { nv_notifications_linux_rs_check_permission(self.raw()?, &mut perm) })?;
        Ok(map_permission(perm))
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
        let raw = self.raw()?;
        // SAFETY: the view borrows `req` for this synchronous call.
        with_show_request(req, |c_req| status(unsafe { nv_notifications_linux_rs_show(raw, c_req) }))
    }

    pub fn cancel(&self, id: &str) -> Result<(), NvModStatus> {
        // SAFETY: `id` bytes remain valid for the call.
        status(unsafe { nv_notifications_linux_rs_cancel(self.raw()?, id.as_ptr(), id.len()) })
    }

    pub fn cancel_all(&self) -> Result<(), NvModStatus> {
        // SAFETY: `raw` is a live host handle.
        status(unsafe { nv_notifications_linux_rs_cancel_all(self.raw()?) })
    }
}

impl PlatformHost for OsHost {
    fn capabilities(&self) -> Result<NotificationsCapabilities, NvModStatus> {
        let mut caps = NotificationsCapabilities::default();
        // SAFETY: `caps` is a writable `NotificationsCapabilities` (layout-locked by codegen).
        status(unsafe { nv_notifications_linux_rs_capabilities(self.raw()?, &mut caps) })?;
        Ok(caps)
    }

    fn list_pending(&self) -> Result<Vec<PendingNotificationInfo>, NvModStatus> {
        let mut out = Vec::new();
        // SAFETY: `out` outlives the synchronous visitor calls.
        status(unsafe {
            nv_notifications_linux_rs_list_pending(self.raw()?, collect_pending, (&raw mut out).cast())
        })?;
        Ok(out)
    }

    fn list_delivered(&self) -> Result<Vec<String>, NvModStatus> {
        let mut out: Vec<String> = Vec::new();
        // SAFETY: `out` outlives the synchronous visitor calls.
        status(unsafe {
            nv_notifications_linux_rs_list_delivered(self.raw()?, collect_id, (&raw mut out).cast())
        })?;
        Ok(out)
    }

    fn set_badge_count(&self, count: Option<u32>) -> Result<(), NvModStatus> {
        let value = count.unwrap_or(0);
        // SAFETY: `raw` is a live host handle.
        status(unsafe { nv_notifications_linux_rs_set_badge(self.raw()?, value, u8::from(value > 0)) })
    }

    fn register_push(&self, config: &PushRegisterConfig, on_done: RegisterDone) -> Option<u64> {
        let raw = match self.raw() {
            Ok(raw) => raw,
            Err(e) => {
                on_done(Err(e));
                return None;
            }
        };
        let vapid = config.vapid_public_key.as_deref().unwrap_or("");
        let ctx = Box::into_raw(Box::new(on_done));
        // SAFETY: on non-OK the core never calls `on_register_done`, so ownership returns here.
        let rc = unsafe {
            nv_notifications_linux_rs_register_push(
                raw,
                vapid.as_ptr(),
                vapid.len(),
                on_register_done,
                ctx.cast(),
            )
        };
        if rc != 0 {
            // SAFETY: the core rejected the request synchronously and did not keep `ctx`.
            unsafe { on_register_done(ctx.cast(), rc, std::ptr::null(), 0) };
        }
        None
    }

    fn unregister_push(&self, on_done: UnregisterDone) {
        let raw = match self.raw() {
            Ok(raw) => raw,
            Err(e) => return on_done(Err(e)),
        };
        let ctx = Box::into_raw(Box::new(on_done));
        // SAFETY: on non-OK the core never calls `on_unregister_done`, so ownership returns here.
        let rc = unsafe { nv_notifications_linux_rs_unregister_push(raw, on_unregister_done, ctx.cast()) };
        if rc != 0 {
            // SAFETY: the core rejected the request synchronously and did not keep `ctx`.
            unsafe { on_unregister_done(ctx.cast(), rc, std::ptr::null(), 0) };
        }
    }

    fn current_push_registration(&self) -> Option<PushRegistration> {
        let raw = self.raw().ok()?;
        let mut out: Option<PushRegistration> = None;
        // SAFETY: `out` outlives the synchronous visitor call.
        let rc = unsafe {
            nv_notifications_linux_rs_current_push(raw, store_endpoint, (&raw mut out).cast())
        };
        if rc == 0 { out } else { None }
    }
}
