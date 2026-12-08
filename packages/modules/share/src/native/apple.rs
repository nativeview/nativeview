use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};

use nativeview_abi::NvModStatus;

use super::{decode_activity_type, map_outcome, map_status};
use crate::spec::{SharePayload, ShareResult};

#[repr(C)]
struct NvShareAppleHost {
    _private: [u8; 0],
}

#[repr(C)]
struct RawSharePayload {
    title: *const u8,
    title_len: usize,
    text: *const u8,
    text_len: usize,
    url: *const u8,
    url_len: usize,
    subject: *const u8,
    subject_len: usize,
    file_ptrs: *const *const u8,
    file_lens: *const usize,
    file_count: usize,
}

type ShareDoneCb = unsafe extern "C" fn(
    ctx: *mut c_void,
    status: i32,
    outcome: u8,
    activity_type: *const u8,
    activity_type_len: usize,
);

unsafe extern "C" {
    fn nv_share_apple_rs_create() -> *mut NvShareAppleHost;
    fn nv_share_apple_rs_destroy(host: *mut NvShareAppleHost);
    fn nv_share_apple_rs_can_share(host: *mut NvShareAppleHost, out_can: *mut u8) -> i32;
    fn nv_share_apple_rs_share(
        host: *mut NvShareAppleHost,
        payload: *const RawSharePayload,
        on_done: ShareDoneCb,
        ctx: *mut c_void,
    );
}

type ShareCallback = Box<dyn FnOnce(Result<ShareResult, NvModStatus>) + Send>;
type PendingShareMap = Mutex<Vec<(u64, Arc<AtomicBool>)>>;

struct ShareRequestState {
    request_id: u64,
    cancelled: Arc<AtomicBool>,
    pending: Weak<PendingShareMap>,
    on_done: ShareCallback,
}

unsafe extern "C" fn on_share_done(
    ctx: *mut c_void,
    status: i32,
    outcome: u8,
    activity_type: *const u8,
    activity_type_len: usize,
) {
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if ctx.is_null() {
            return;
        }
        // SAFETY: `ctx` was created via `Box::into_raw(Box::new(ShareRequestState))` and invoked once.
        let state: Box<ShareRequestState> = unsafe { Box::from_raw(ctx as *mut ShareRequestState) };
        if let Some(pending) = state.pending.upgrade() {
            let mut list = pending.lock().unwrap_or_else(|e| e.into_inner());
            list.retain(|(id, _)| *id != state.request_id);
        }
        if state.cancelled.load(Ordering::Acquire) {
            return;
        }
        let res = if status == 0 {
            Ok(ShareResult {
                outcome: map_outcome(outcome),
                activity_type: decode_activity_type(activity_type, activity_type_len),
            })
        } else {
            Err(map_status(status))
        };
        (state.on_done)(res);
    }));
}

pub struct OsHost {
    raw: *mut NvShareAppleHost,
    next_id: AtomicU64,
    pending: Arc<PendingShareMap>,
}

// SAFETY: `NvShareAppleHost` synchronizes main-thread UIKit/AppKit presentation internally.
unsafe impl Send for OsHost {}
// SAFETY: `NvShareAppleHost` methods are thread-safe and `raw` is only mutated in `Drop`.
unsafe impl Sync for OsHost {}

impl Drop for OsHost {
    fn drop(&mut self) {
        {
            let mut list = self.pending.lock().unwrap_or_else(|e| e.into_inner());
            for (_, flag) in list.drain(..) {
                flag.store(true, Ordering::Release);
            }
        }
        if !self.raw.is_null() {
            // SAFETY: destroys the Apple share host and drains/suppresses pending callbacks.
            unsafe { nv_share_apple_rs_destroy(self.raw) };
            self.raw = std::ptr::null_mut();
        }
    }
}

impl OsHost {
    pub fn new() -> Self {
        // SAFETY: creates an opaque Apple share host handle.
        let raw = unsafe { nv_share_apple_rs_create() };
        Self {
            raw,
            next_id: AtomicU64::new(1),
            pending: Arc::new(Mutex::new(Vec::new())),
        }
    }

    pub fn can_share(&self) -> Result<bool, NvModStatus> {
        if self.raw.is_null() {
            return Ok(false);
        }
        let mut can: u8 = 0;
        // SAFETY: `self.raw` and `&mut can` are valid for the call.
        let rc = unsafe { nv_share_apple_rs_can_share(self.raw, &mut can) };
        if rc == 0 {
            Ok(can != 0)
        } else {
            Err(map_status(rc))
        }
    }

    pub fn share(&self, payload: &SharePayload, on_done: ShareCallback) -> Option<u64> {
        if self.raw.is_null() {
            on_done(Err(NvModStatus::Unsupported));
            return None;
        }
        let mut file_ptrs: [*const u8; crate::MAX_SHARE_FILE_PATHS] =
            [std::ptr::null(); crate::MAX_SHARE_FILE_PATHS];
        let mut file_lens: [usize; crate::MAX_SHARE_FILE_PATHS] = [0; crate::MAX_SHARE_FILE_PATHS];
        let file_count = payload.file_paths.len().min(crate::MAX_SHARE_FILE_PATHS);
        for (i, path) in payload.file_paths.iter().take(file_count).enumerate() {
            file_ptrs[i] = path.as_ptr();
            file_lens[i] = path.len();
        }
        let raw_payload = RawSharePayload {
            title: payload.title.as_deref().map_or(std::ptr::null(), str::as_ptr),
            title_len: payload.title.as_deref().map_or(0, str::len),
            text: payload.text.as_deref().map_or(std::ptr::null(), str::as_ptr),
            text_len: payload.text.as_deref().map_or(0, str::len),
            url: payload.url.as_deref().map_or(std::ptr::null(), str::as_ptr),
            url_len: payload.url.as_deref().map_or(0, str::len),
            subject: payload
                .subject
                .as_deref()
                .map_or(std::ptr::null(), str::as_ptr),
            subject_len: payload.subject.as_deref().map_or(0, str::len),
            file_ptrs: if file_count > 0 {
                file_ptrs.as_ptr()
            } else {
                std::ptr::null()
            },
            file_lens: if file_count > 0 {
                file_lens.as_ptr()
            } else {
                std::ptr::null()
            },
            file_count,
        };

        let request_id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let cancelled = Arc::new(AtomicBool::new(false));
        {
            let mut list = self.pending.lock().unwrap_or_else(|e| e.into_inner());
            list.push((request_id, Arc::clone(&cancelled)));
        }
        let boxed = Box::into_raw(Box::new(ShareRequestState {
            request_id,
            cancelled,
            pending: Arc::downgrade(&self.pending),
            on_done,
        }));
        // SAFETY: `nv_share_apple_rs_share` copies all payload bytes synchronously before returning
        // and invokes `on_share_done` exactly once.
        unsafe {
            nv_share_apple_rs_share(self.raw, &raw_payload, on_share_done, boxed.cast());
        }
        let still_pending = self
            .pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .any(|(id, _)| *id == request_id);
        still_pending.then_some(request_id)
    }

    pub fn cancel_request(&self, request_id: u64) {
        let mut list = self.pending.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(pos) = list.iter().position(|(id, _)| *id == request_id) {
            let (_, flag) = list.swap_remove(pos);
            flag.store(true, Ordering::Release);
        }
    }
}
