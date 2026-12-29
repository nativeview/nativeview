use nativeview_abi::NvModStatus;

use super::{c_can_share, decode_activity_type, with_raw_share_payload, RawSharePayload};
use crate::spec::{ShareOutcome, SharePayload, ShareResult};

#[repr(C)]
struct NvShareWinHost {
    _private: [u8; 0],
}

#[repr(C)]
struct RawShareResult {
    outcome: u8,
    activity_type: [u8; crate::MAX_SHARE_ACTIVITY_TYPE_BYTES],
    activity_type_len: usize,
}

unsafe extern "C" {
    fn nv_share_win_rs_create() -> *mut NvShareWinHost;
    fn nv_share_win_rs_destroy(host: *mut NvShareWinHost);
    fn nv_share_win_rs_can_share(host: *mut NvShareWinHost, out_can: *mut u8) -> i32;
    fn nv_share_win_rs_share(
        host: *mut NvShareWinHost,
        payload: *const RawSharePayload,
        out_res: *mut RawShareResult,
    ) -> i32;
}

pub struct OsHost {
    raw: *mut NvShareWinHost,
}

// SAFETY: `NvShareWinHost` methods synchronize internally.
unsafe impl Send for OsHost {}
// SAFETY: `NvShareWinHost` methods are thread-safe and `raw` only mutates in `Drop`.
unsafe impl Sync for OsHost {}

impl Drop for OsHost {
    fn drop(&mut self) {
        if !self.raw.is_null() {
            // SAFETY: frees the opaque Windows share host.
            unsafe { nv_share_win_rs_destroy(self.raw) };
            self.raw = std::ptr::null_mut();
        }
    }
}

impl OsHost {
    pub fn new() -> Self {
        // SAFETY: allocates the opaque Windows share host.
        Self { raw: unsafe { nv_share_win_rs_create() } }
    }

    pub fn can_share(&self) -> Result<bool, NvModStatus> {
        c_can_share(self.raw, |host, out_can| {
            // SAFETY: `host` is owned by `self` and `out_can` is valid for this call.
            unsafe { nv_share_win_rs_can_share(host, out_can) }
        })
    }

    pub fn share(
        &self,
        payload: &SharePayload,
        on_done: Box<dyn FnOnce(Result<ShareResult, NvModStatus>) + Send>,
    ) -> Option<u64> {
        if self.raw.is_null() {
            on_done(Err(NvModStatus::Unsupported));
            return None;
        }
        let mut out_res = RawShareResult {
            outcome: 0,
            activity_type: [0u8; crate::MAX_SHARE_ACTIVITY_TYPE_BYTES],
            activity_type_len: 0,
        };
        let rc = with_raw_share_payload(payload, |raw_payload| {
            // SAFETY: `raw_payload` pointers borrow from `payload` and stack arrays for this call.
            unsafe { nv_share_win_rs_share(self.raw, raw_payload, &mut out_res) }
        });
        let res = if rc == 0 {
            Ok(ShareResult {
                outcome: ShareOutcome::from_repr(out_res.outcome).unwrap_or(ShareOutcome::Dismissed),
                activity_type: decode_activity_type(
                    out_res.activity_type.as_ptr(),
                    out_res.activity_type_len.min(out_res.activity_type.len()),
                ),
            })
        } else {
            Err(NvModStatus::from_i32(rc))
        };
        on_done(res);
        None
    }

    pub fn cancel_request(&self, _request_id: u64) {}
}
