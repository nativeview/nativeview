use std::ffi::c_void;

use nativeview_abi::NvModStatus;

use super::async_ffi::{AsyncShareTracker, RawSharePayload, ShareCallback, ShareDoneCb};
use super::map_status;
use crate::spec::SharePayload;

#[repr(C)]
struct NvShareAppleHost {
    _private: [u8; 0],
}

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

pub struct OsHost {
    raw: *mut NvShareAppleHost,
    tracker: AsyncShareTracker,
}

// SAFETY: `NvShareAppleHost` synchronizes main-thread UIKit/AppKit presentation internally.
unsafe impl Send for OsHost {}
// SAFETY: `NvShareAppleHost` methods are thread-safe and `raw` is only mutated in `Drop`.
unsafe impl Sync for OsHost {}

impl Drop for OsHost {
    fn drop(&mut self) {
        self.tracker.cancel_all();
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
            tracker: AsyncShareTracker::new(),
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
        let raw_host = self.raw;
        self.tracker
            .dispatch(payload, on_done, |raw_payload, cb, ctx| {
                // SAFETY: `nv_share_apple_rs_share` copies all payload bytes synchronously before
                // returning and invokes `cb` exactly once.
                unsafe { nv_share_apple_rs_share(raw_host, raw_payload, cb, ctx) };
            })
    }

    pub fn cancel_request(&self, request_id: u64) {
        self.tracker.cancel(request_id);
    }
}
