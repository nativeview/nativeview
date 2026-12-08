use std::ffi::c_void;

use nativeview_abi::NvModStatus;

use super::async_ffi::{AsyncShareTracker, RawSharePayload, ShareCallback, ShareDoneCb};
use super::map_status;
use crate::spec::SharePayload;

#[repr(C)]
struct NvShareLinuxHost {
    _private: [u8; 0],
}

unsafe extern "C" {
    fn nv_share_linux_rs_create() -> *mut NvShareLinuxHost;
    fn nv_share_linux_rs_destroy(host: *mut NvShareLinuxHost);
    fn nv_share_linux_rs_can_share(host: *mut NvShareLinuxHost, out_can: *mut u8) -> i32;
    fn nv_share_linux_rs_share(
        host: *mut NvShareLinuxHost,
        payload: *const RawSharePayload,
        on_done: ShareDoneCb,
        ctx: *mut c_void,
    );
}

pub struct OsHost {
    raw: *mut NvShareLinuxHost,
    tracker: AsyncShareTracker,
}

// SAFETY: `NvShareLinuxHost` synchronizes async worker state internally via atomics.
unsafe impl Send for OsHost {}
// SAFETY: `NvShareLinuxHost` methods are thread-safe and `raw` only mutates in `Drop`.
unsafe impl Sync for OsHost {}

impl Drop for OsHost {
    fn drop(&mut self) {
        self.tracker.cancel_all();
        if !self.raw.is_null() {
            // SAFETY: frees the opaque Linux share host.
            unsafe { nv_share_linux_rs_destroy(self.raw) };
            self.raw = std::ptr::null_mut();
        }
    }
}

impl OsHost {
    pub fn new() -> Self {
        // SAFETY: allocates the opaque Linux share host.
        let raw = unsafe { nv_share_linux_rs_create() };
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
        let rc = unsafe { nv_share_linux_rs_can_share(self.raw, &mut can) };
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
                // SAFETY: `nv_share_linux_rs_share` copies all payload bytes synchronously before
                // spawning its worker and invokes `cb` exactly once.
                unsafe { nv_share_linux_rs_share(raw_host, raw_payload, cb, ctx) };
            })
    }

    pub fn cancel_request(&self, request_id: u64) {
        self.tracker.cancel(request_id);
    }
}
