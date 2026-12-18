use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};

use nativeview_abi::NvModStatus;

use super::decode_callback_result;
use crate::spec::{WebAuthRequest, WebAuthResult};

#[repr(C)]
struct NvWebAuthAppleHost {
    _private: [u8; 0],
}

type AuthDoneRawCb = unsafe extern "C" fn(
    ctx: *mut c_void,
    status: i32,
    outcome: u8,
    callback_url: *const u8,
    callback_url_len: usize,
);

unsafe extern "C" {
    fn nv_web_auth_apple_rs_create() -> *mut NvWebAuthAppleHost;
    fn nv_web_auth_apple_rs_destroy(host: *mut NvWebAuthAppleHost);
    fn nv_web_auth_apple_rs_can_authenticate(host: *mut NvWebAuthAppleHost) -> u8;
    fn nv_web_auth_apple_rs_authenticate(
        host: *mut NvWebAuthAppleHost,
        url: *const u8,
        url_len: usize,
        callback_scheme: *const u8,
        callback_scheme_len: usize,
        ephemeral_session: u8,
        on_done: AuthDoneRawCb,
        ctx: *mut c_void,
    ) -> i32;
    fn nv_web_auth_apple_rs_cancel(host: *mut NvWebAuthAppleHost) -> i32;
}

type AuthCallback = Box<dyn FnOnce(Result<WebAuthResult, NvModStatus>) + Send>;
type PendingAuthSlot = Mutex<Option<(u64, Arc<AtomicBool>)>>;

struct AuthRequestState {
    request_id: u64,
    cancelled: Arc<AtomicBool>,
    pending: Weak<PendingAuthSlot>,
    on_done: AuthCallback,
}

unsafe extern "C" fn on_auth_done(
    ctx: *mut c_void,
    status: i32,
    outcome: u8,
    cb_url: *const u8,
    cb_url_len: usize,
) {
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if ctx.is_null() {
            return;
        }
        // SAFETY: `ctx` was boxed via `Box::into_raw(Box::new(AuthRequestState))` and fires once.
        let state: Box<AuthRequestState> = unsafe { Box::from_raw(ctx.cast()) };
        if let Some(pending) = state.pending.upgrade() {
            let mut slot = pending.lock().unwrap_or_else(|e| e.into_inner());
            if slot.as_ref().is_some_and(|(id, _)| *id == state.request_id) {
                *slot = None;
            }
        }
        if state.cancelled.load(Ordering::Acquire) {
            return;
        }
        (state.on_done)(decode_callback_result(status, outcome, cb_url, cb_url_len));
    }));
}

pub struct OsHost {
    raw: *mut NvWebAuthAppleHost,
    next_id: AtomicU64,
    pending: Arc<PendingAuthSlot>,
}

// SAFETY: `NvWebAuthAppleHost` synchronizes internally via mutex + main-queue dispatch.
unsafe impl Send for OsHost {}
// SAFETY: `NvWebAuthAppleHost` methods are thread-safe and `raw` mutates only in `Drop`.
unsafe impl Sync for OsHost {}

impl Drop for OsHost {
    fn drop(&mut self) {
        if let Some((_, flag)) = self.pending.lock().unwrap_or_else(|e| e.into_inner()).take() {
            flag.store(true, Ordering::Release);
        }
        // SAFETY: destroy cancels any active session and detaches callbacks before freeing.
        unsafe {
            if !self.raw.is_null() {
                nv_web_auth_apple_rs_destroy(self.raw);
                self.raw = std::ptr::null_mut();
            }
        }
    }
}

impl OsHost {
    pub fn new() -> Self {
        // SAFETY: allocates an `NvWebAuthAppleHost` owned until `Drop`.
        let raw = unsafe { nv_web_auth_apple_rs_create() };
        Self {
            raw,
            next_id: AtomicU64::new(1),
            pending: Arc::new(Mutex::new(None)),
        }
    }

    pub fn can_authenticate(&self) -> Result<bool, NvModStatus> {
        if self.raw.is_null() {
            return Ok(false);
        }
        // SAFETY: `self.raw` is a live handle.
        Ok(unsafe { nv_web_auth_apple_rs_can_authenticate(self.raw) != 0 })
    }

    pub fn authenticate(&self, req: &WebAuthRequest, on_done: AuthCallback) -> Option<u64> {
        if self.raw.is_null() {
            on_done(Err(NvModStatus::Unsupported));
            return None;
        }
        let request_id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let cancelled = Arc::new(AtomicBool::new(false));
        {
            let mut slot = self.pending.lock().unwrap_or_else(|e| e.into_inner());
            if slot.is_some() {
                on_done(Err(NvModStatus::InvalidArg));
                return None;
            }
            *slot = Some((request_id, Arc::clone(&cancelled)));
        }
        let boxed = Box::into_raw(Box::new(AuthRequestState {
            request_id,
            cancelled,
            pending: Arc::downgrade(&self.pending),
            on_done,
        }));
        // SAFETY: pointers borrow from `req` for this synchronous setup call; `nv_web_auth_apple_rs_authenticate`
        // invokes `on_auth_done` exactly once if it returns `0`, or never if it returns an error.
        let rc = unsafe {
            nv_web_auth_apple_rs_authenticate(
                self.raw,
                req.url.as_ptr(),
                req.url.len(),
                req.callback_scheme.as_ptr(),
                req.callback_scheme.len(),
                u8::from(req.ephemeral_session),
                on_auth_done,
                boxed.cast(),
            )
        };
        if rc != 0 {
            // Core rejected start synchronously without invoking `on_auth_done`.
            // SAFETY: `boxed` came from `Box::into_raw` above and, with a non-zero `rc`, core never
            // took ownership of it, so this is its only owner.
            let state: Box<AuthRequestState> = unsafe { Box::from_raw(boxed) };
            {
                let mut slot = self.pending.lock().unwrap_or_else(|e| e.into_inner());
                if slot.as_ref().is_some_and(|(id, _)| *id == request_id) {
                    *slot = None;
                }
            }
            (state.on_done)(Err(NvModStatus::from_i32(rc)));
            return None;
        }
        let still_pending = self
            .pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .is_some_and(|(id, _)| *id == request_id);
        still_pending.then_some(request_id)
    }

    pub fn cancel_session(&self) -> Result<(), NvModStatus> {
        if self.raw.is_null() {
            return Ok(());
        }
        // SAFETY: `self.raw` is a live handle.
        let rc = unsafe { nv_web_auth_apple_rs_cancel(self.raw) };
        if rc == 0 {
            Ok(())
        } else {
            Err(NvModStatus::from_i32(rc))
        }
    }

    pub fn cancel_request(&self, request_id: u64) {
        let should_cancel = {
            let mut slot = self.pending.lock().unwrap_or_else(|e| e.into_inner());
            if let Some((id, flag)) = slot.as_ref()
                && *id == request_id
            {
                flag.store(true, Ordering::Release);
                *slot = None;
                true
            } else {
                false
            }
        };
        if should_cancel {
            let _ = self.cancel_session();
        }
    }
}
