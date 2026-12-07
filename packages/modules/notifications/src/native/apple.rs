use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};

use nativeview_abi::NvModStatus;

use super::{map_permission, map_status, on_raw_os_event, NativeNotificationsInner, RawEventCb};
use crate::spec::{NotificationPermission, NotificationRequest};

#[repr(C)]
struct NvNotificationsAppleHost {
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
    action_ptrs: *const *const u8,
    action_lens: *const usize,
    action_count: usize,
}

type PermDoneCb = unsafe extern "C" fn(ctx: *mut c_void, status: i32, perm: u8);

unsafe extern "C" {
    fn nv_notifications_apple_rs_is_bundled() -> u8;
    fn nv_notifications_apple_rs_create(
        on_event: RawEventCb,
        ctx: *mut c_void,
    ) -> *mut NvNotificationsAppleHost;
    fn nv_notifications_apple_rs_destroy(host: *mut NvNotificationsAppleHost);
    fn nv_notifications_apple_rs_check_permission(
        host: *mut NvNotificationsAppleHost,
        out_perm: *mut u8,
    ) -> i32;
    fn nv_notifications_apple_rs_request_permission(
        host: *mut NvNotificationsAppleHost,
        on_done: PermDoneCb,
        ctx: *mut c_void,
    );
    fn nv_notifications_apple_rs_show(
        host: *mut NvNotificationsAppleHost,
        req: *const RawShowRequest,
    ) -> i32;
    fn nv_notifications_apple_rs_cancel(
        host: *mut NvNotificationsAppleHost,
        id: *const u8,
        id_len: usize,
    ) -> i32;
    fn nv_notifications_apple_rs_cancel_all(host: *mut NvNotificationsAppleHost) -> i32;
}

type PermCallback = Box<dyn FnOnce(Result<NotificationPermission, NvModStatus>) + Send>;
type PendingPermMap = Mutex<Vec<(u64, Arc<AtomicBool>)>>;

struct PermRequestState {
    request_id: u64,
    cancelled: Arc<AtomicBool>,
    pending: Weak<PendingPermMap>,
    on_done: PermCallback,
}

unsafe extern "C" fn on_perm_done(ctx: *mut c_void, status: i32, perm: u8) {
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if ctx.is_null() {
            return;
        }
        // SAFETY: `ctx` was created via `Box::into_raw(Box::new(PermRequestState))` and invoked exactly once.
        let state: Box<PermRequestState> = unsafe { Box::from_raw(ctx as *mut PermRequestState) };
        if let Some(pending) = state.pending.upgrade() {
            let mut list = pending.lock().unwrap_or_else(|e| e.into_inner());
            list.retain(|(id, _)| *id != state.request_id);
        }
        if state.cancelled.load(Ordering::Acquire) {
            return;
        }
        let res = if status == 0 {
            Ok(map_permission(perm))
        } else {
            Err(map_status(status))
        };
        (state.on_done)(res);
    }));
}

pub fn is_bundled() -> bool {
    // SAFETY: pure query against `NSBundle.mainBundle`.
    unsafe { nv_notifications_apple_rs_is_bundled() != 0 }
}

pub struct OsHost {
    raw: *mut NvNotificationsAppleHost,
    ctx: *mut Weak<NativeNotificationsInner>,
    next_perm_id: AtomicU64,
    pending_perms: Arc<PendingPermMap>,
}

// SAFETY: `NvNotificationsAppleHost` synchronizes delegate callbacks internally with a mutex.
unsafe impl Send for OsHost {}
// SAFETY: `NvNotificationsAppleHost` methods are thread-safe and `raw`/`ctx` only mutate in `Drop`.
unsafe impl Sync for OsHost {}

impl Drop for OsHost {
    fn drop(&mut self) {
        {
            let mut list = self.pending_perms.lock().unwrap_or_else(|e| e.into_inner());
            for (_, flag) in list.drain(..) {
                flag.store(true, Ordering::Release);
            }
        }
        // SAFETY: destroy detaches the delegate and waits for in-flight callbacks before freeing `ctx`.
        unsafe {
            if !self.raw.is_null() {
                nv_notifications_apple_rs_destroy(self.raw);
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
        // SAFETY: `ctx` stays alive until `Drop` destroys the host first.
        let raw = unsafe { nv_notifications_apple_rs_create(on_raw_os_event, ctx.cast()) };
        Self {
            raw,
            ctx,
            next_perm_id: AtomicU64::new(1),
            pending_perms: Arc::new(Mutex::new(Vec::new())),
        }
    }

    pub fn check_permission(&self) -> Result<NotificationPermission, NvModStatus> {
        if self.raw.is_null() {
            return Ok(NotificationPermission::NotDetermined);
        }
        let mut perm: u8 = 0;
        // SAFETY: `self.raw` and `&mut perm` are valid for the duration of the call.
        let rc = unsafe { nv_notifications_apple_rs_check_permission(self.raw, &mut perm) };
        if rc == 0 {
            Ok(map_permission(perm))
        } else {
            Err(map_status(rc))
        }
    }

    pub fn request_permission(&self, on_done: PermCallback) -> Option<u64> {
        if self.raw.is_null() {
            on_done(Err(NvModStatus::Unsupported));
            return None;
        }
        let request_id = self.next_perm_id.fetch_add(1, Ordering::Relaxed);
        let cancelled = Arc::new(AtomicBool::new(false));
        {
            let mut list = self.pending_perms.lock().unwrap_or_else(|e| e.into_inner());
            list.push((request_id, Arc::clone(&cancelled)));
        }
        let boxed = Box::into_raw(Box::new(PermRequestState {
            request_id,
            cancelled,
            pending: Arc::downgrade(&self.pending_perms),
            on_done,
        }));
        // SAFETY: `nv_notifications_apple_rs_request_permission` invokes `on_perm_done` exactly once.
        unsafe {
            nv_notifications_apple_rs_request_permission(self.raw, on_perm_done, boxed.cast());
        }
        let still_pending = self
            .pending_perms
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .any(|(id, _)| *id == request_id);
        still_pending.then_some(request_id)
    }

    pub fn cancel_request(&self, request_id: u64) {
        let mut list = self.pending_perms.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(pos) = list.iter().position(|(id, _)| *id == request_id) {
            let (_, flag) = list.swap_remove(pos);
            flag.store(true, Ordering::Release);
        }
    }

    pub fn show(&self, req: &NotificationRequest) -> Result<(), NvModStatus> {
        if self.raw.is_null() {
            return Err(NvModStatus::Unsupported);
        }
        let mut action_ptrs: [*const u8; crate::MAX_NOTIFICATION_ACTION_LABELS] =
            [std::ptr::null(); crate::MAX_NOTIFICATION_ACTION_LABELS];
        let mut action_lens: [usize; crate::MAX_NOTIFICATION_ACTION_LABELS] =
            [0; crate::MAX_NOTIFICATION_ACTION_LABELS];
        let action_count = req
            .action_labels
            .len()
            .min(crate::MAX_NOTIFICATION_ACTION_LABELS);
        for (i, label) in req.action_labels.iter().take(action_count).enumerate() {
            action_ptrs[i] = label.as_ptr();
            action_lens[i] = label.len();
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
            action_ptrs: action_ptrs.as_ptr(),
            action_lens: action_lens.as_ptr(),
            action_count,
        };
        // SAFETY: all pointers inside `raw_req` borrow from `req` and stack arrays for this call.
        let rc = unsafe { nv_notifications_apple_rs_show(self.raw, &raw_req) };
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
        let rc = unsafe { nv_notifications_apple_rs_cancel(self.raw, id.as_ptr(), id.len()) };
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
        let rc = unsafe { nv_notifications_apple_rs_cancel_all(self.raw) };
        if rc == 0 {
            Ok(())
        } else {
            Err(map_status(rc))
        }
    }
}
