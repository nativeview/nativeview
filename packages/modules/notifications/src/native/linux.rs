use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};

use nativeview_abi::NvModStatus;

use super::{NativeNotificationsInner, PlatformHost};
use crate::c_abi::{
    NvNotifCEvent, NvNotifCHostCallbacks, NvNotifCIdCb, NvNotifCPendingCb, NvNotifCPendingInfo,
    NvNotifCPushEndpointCb, NvNotifCPushMessage, NvNotifCShowRequest, with_show_request,
};
use crate::spec::{
    NotificationPermission, NotificationRequest, NotificationsCapabilities,
    PendingNotificationInfo, PushRegisterConfig, PushRegistration, PushTransportKind,
};

#[repr(C)]
struct RawLinuxCore {
    _private: [u8; 0],
}

unsafe extern "C" {
    fn nv_notifications_linux_rs_create(
        callbacks: *const NvNotifCHostCallbacks,
    ) -> *mut RawLinuxCore;
    fn nv_notifications_linux_rs_destroy(host: *mut RawLinuxCore);
    fn nv_notifications_linux_rs_capabilities(
        host: *mut RawLinuxCore,
        out_caps: *mut NotificationsCapabilities,
    ) -> i32;
    fn nv_notifications_linux_rs_check_permission(
        host: *mut RawLinuxCore,
        out_perm: *mut u8,
    ) -> i32;
    fn nv_notifications_linux_rs_show(
        host: *mut RawLinuxCore,
        req: *const NvNotifCShowRequest,
    ) -> i32;
    fn nv_notifications_linux_rs_cancel(
        host: *mut RawLinuxCore,
        id: *const u8,
        id_len: usize,
    ) -> i32;
    fn nv_notifications_linux_rs_cancel_all(host: *mut RawLinuxCore) -> i32;
    fn nv_notifications_linux_rs_list_pending(
        host: *mut RawLinuxCore,
        visit: NvNotifCPendingCb,
        ctx: *mut c_void,
    ) -> i32;
    fn nv_notifications_linux_rs_list_delivered(
        host: *mut RawLinuxCore,
        visit: NvNotifCIdCb,
        ctx: *mut c_void,
    ) -> i32;
    fn nv_notifications_linux_rs_set_badge(host: *mut RawLinuxCore, count: u32, visible: u8)
    -> i32;
    fn nv_notifications_linux_rs_register_push(
        host: *mut RawLinuxCore,
        vapid: *const u8,
        vapid_len: usize,
        on_done: NvNotifCPushEndpointCb,
        ctx: *mut c_void,
    ) -> i32;
    fn nv_notifications_linux_rs_unregister_push(
        host: *mut RawLinuxCore,
        on_done: NvNotifCPushEndpointCb,
        ctx: *mut c_void,
    ) -> i32;
    fn nv_notifications_linux_rs_current_push(
        host: *mut RawLinuxCore,
        visit: NvNotifCPushEndpointCb,
        ctx: *mut c_void,
    ) -> i32;
}

#[inline]
fn status(rc: i32) -> Result<(), NvModStatus> {
    if rc == 0 { Ok(()) } else { Err(NvModStatus::from_i32(rc)) }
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

type Done<T> = Box<dyn FnOnce(Result<T, NvModStatus>) + Send>;

/// In-flight async push requests, so `cancel(request_id)` suppresses their completion.
#[derive(Default)]
struct PushRequests {
    next_id: AtomicU64,
    active: Mutex<Vec<(u64, Arc<AtomicBool>)>>,
}

impl PushRequests {
    fn start(self: &Arc<Self>) -> (u64, Arc<AtomicBool>) {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed) + 1;
        let flag = Arc::new(AtomicBool::new(false));
        self.active
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push((id, Arc::clone(&flag)));
        (id, flag)
    }

    fn remove(&self, id: u64) -> Option<Arc<AtomicBool>> {
        let mut active = self.active.lock().unwrap_or_else(|e| e.into_inner());
        let pos = active.iter().position(|(i, _)| *i == id)?;
        Some(active.swap_remove(pos).1)
    }
}

/// Completion state of one async push request, boxed as the C callback context.
struct PushCall<T> {
    id: u64,
    cancelled: Arc<AtomicBool>,
    requests: Weak<PushRequests>,
    done: Done<T>,
}

impl<T> PushCall<T> {
    fn finish(self, result: Result<T, NvModStatus>) {
        if let Some(requests) = self.requests.upgrade() {
            let _ = requests.remove(self.id);
        }
        if !self.cancelled.load(Ordering::Acquire) {
            let done = self.done;
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| done(result)));
        }
    }
}

unsafe extern "C" fn on_register_done(ctx: *mut c_void, rc: i32, endpoint: *const u8, len: usize) {
    if ctx.is_null() {
        return;
    }
    // SAFETY: `ctx` is the `PushCall` leaked by `register_push`; the core calls this exactly once.
    let call = unsafe { Box::from_raw(ctx.cast::<PushCall<PushRegistration>>()) };
    let result = status(rc).and_then(|()| {
        // SAFETY: `endpoint` is valid for `len` bytes during this synchronous callback.
        unsafe { unified_push_registration(endpoint, len) }.ok_or(NvModStatus::IoError)
    });
    call.finish(result);
}

unsafe extern "C" fn on_unregister_done(
    ctx: *mut c_void,
    rc: i32,
    _endpoint: *const u8,
    _len: usize,
) {
    if ctx.is_null() {
        return;
    }
    // SAFETY: `ctx` is the `PushCall` leaked by `unregister_push`; the core calls this exactly once.
    let call = unsafe { Box::from_raw(ctx.cast::<PushCall<()>>()) };
    call.finish(status(rc));
}

unsafe extern "C" fn collect_pending(ctx: *mut c_void, info: *const NvNotifCPendingInfo) {
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if ctx.is_null() || info.is_null() {
            return;
        }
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
        if ctx.is_null() || id.is_null() || len == 0 {
            return;
        }
        // SAFETY: `ctx` is the `Vec` borrowed by `list_delivered`; `id` is valid for `len` bytes.
        let (out, bytes) = unsafe {
            (
                &mut *ctx.cast::<Vec<String>>(),
                std::slice::from_raw_parts(id, len),
            )
        };
        if let Ok(id) = std::str::from_utf8(bytes) {
            out.push(id.to_owned());
        }
    }));
}

unsafe extern "C" fn store_endpoint(ctx: *mut c_void, _rc: i32, endpoint: *const u8, len: usize) {
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if ctx.is_null() {
            return;
        }
        // SAFETY: `ctx` is the `Option` borrowed by `current_push`; `endpoint` is valid now.
        unsafe {
            *ctx.cast::<Option<PushRegistration>>() = unified_push_registration(endpoint, len)
        };
    }));
}

pub struct OsHost {
    raw: *mut RawLinuxCore,
    ctx: *mut Weak<NativeNotificationsInner>,
    push_requests: Arc<PushRequests>,
}

// SAFETY: `RawLinuxCore` synchronizes access with internal mutexes.
unsafe impl Send for OsHost {}
// SAFETY: `RawLinuxCore` methods are thread-safe and `raw`/`ctx` only mutate in `Drop`.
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
        Self {
            raw,
            ctx,
            push_requests: Arc::default(),
        }
    }

    fn weak_inner(&self) -> Weak<NativeNotificationsInner> {
        // SAFETY: `ctx` is the boxed `Weak` owned by `self`, freed only in `Drop`.
        unsafe { &*self.ctx }.clone()
    }

    fn raw(&self) -> Result<*mut RawLinuxCore, NvModStatus> {
        if self.raw.is_null() {
            Err(NvModStatus::Unsupported)
        } else {
            Ok(self.raw)
        }
    }

    pub fn check_permission(&self) -> Result<NotificationPermission, NvModStatus> {
        let mut perm: u8 = 0;
        // SAFETY: `perm` is writable for the call.
        status(unsafe { nv_notifications_linux_rs_check_permission(self.raw()?, &mut perm) })?;
        Ok(NotificationPermission::from_repr(perm).unwrap_or(NotificationPermission::NotDetermined))
    }

    pub fn request_permission(
        &self,
        on_done: Box<dyn FnOnce(Result<NotificationPermission, NvModStatus>) + Send>,
    ) -> Option<u64> {
        on_done(self.check_permission());
        None
    }

    /// Suppresses the completion of an in-flight `register_push` / `unregister_push`.
    pub fn cancel_request(&self, request_id: u64) {
        if let Some(flag) = self.push_requests.remove(request_id) {
            flag.store(true, Ordering::Release);
        }
    }

    /// Starts an async push call whose completion is delivered through `on_done` unless cancelled.
    fn start_push<T>(
        &self,
        on_done: Done<T>,
        start: impl FnOnce(*mut c_void) -> i32,
        complete: unsafe extern "C" fn(*mut c_void, i32, *const u8, usize),
    ) -> Option<u64> {
        let (id, cancelled) = self.push_requests.start();
        let call = PushCall {
            id,
            cancelled,
            requests: Arc::downgrade(&self.push_requests),
            done: on_done,
        };
        let ctx: *mut c_void = Box::into_raw(Box::new(call)).cast();
        let rc = start(ctx);
        if rc != 0 {
            // SAFETY: the core rejected the request synchronously and did not keep `ctx`.
            unsafe { complete(ctx, rc, std::ptr::null(), 0) };
            return None;
        }
        Some(id)
    }

    pub fn show(&self, req: &NotificationRequest) -> Result<(), NvModStatus> {
        let raw = self.raw()?;
        with_show_request(req, |c_req| {
            // SAFETY: the view borrows `req` for this synchronous call.
            status(unsafe { nv_notifications_linux_rs_show(raw, c_req) })
        })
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
            nv_notifications_linux_rs_list_pending(
                self.raw()?,
                collect_pending,
                (&raw mut out).cast(),
            )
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
        status(unsafe {
            nv_notifications_linux_rs_set_badge(self.raw()?, value, u8::from(value > 0))
        })
    }

    fn register_push(
        &self,
        config: &PushRegisterConfig,
        on_done: Done<PushRegistration>,
    ) -> Option<u64> {
        let raw = match self.raw() {
            Ok(raw) => raw,
            Err(e) => {
                on_done(Err(e));
                return None;
            }
        };
        let vapid = config.vapid_public_key.as_deref().unwrap_or("");
        self.start_push(
            on_done,
            |ctx| {
                // SAFETY: `vapid` is borrowed for the call; on non-OK the core never keeps `ctx`.
                unsafe {
                    nv_notifications_linux_rs_register_push(
                        raw,
                        vapid.as_ptr(),
                        vapid.len(),
                        on_register_done,
                        ctx,
                    )
                }
            },
            on_register_done,
        )
    }

    fn unregister_push(&self, on_done: Done<()>) -> Option<u64> {
        let raw = match self.raw() {
            Ok(raw) => raw,
            Err(e) => {
                on_done(Err(e));
                return None;
            }
        };
        let weak = self.weak_inner();
        let on_done: Done<()> = Box::new(move |result| {
            if result.is_ok()
                && let Some(inner) = weak.upgrade()
            {
                *inner.registration.lock().unwrap_or_else(|e| e.into_inner()) = None;
            }
            on_done(result);
        });
        self.start_push(
            on_done,
            |ctx| {
                // SAFETY: on non-OK the core never keeps `ctx`.
                unsafe { nv_notifications_linux_rs_unregister_push(raw, on_unregister_done, ctx) }
            },
            on_unregister_done,
        )
    }

    /// The registration retained from the latest `push_token_changed`, else the one the core
    /// restored from its state file.
    fn current_push_registration(&self) -> Option<PushRegistration> {
        if let Some(inner) = self.weak_inner().upgrade()
            && let Some(reg) = inner
                .registration
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone()
        {
            return Some(reg);
        }
        let raw = self.raw().ok()?;
        let mut out: Option<PushRegistration> = None;
        // SAFETY: `out` outlives the synchronous visitor call.
        let rc = unsafe {
            nv_notifications_linux_rs_current_push(raw, store_endpoint, (&raw mut out).cast())
        };
        if rc == 0 { out } else { None }
    }
}
