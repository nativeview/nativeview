use nativeview_abi::NvModStatus;

use super::decode_activity_type;
use crate::spec::{ShareOutcome, SharePayload, ShareResult};

#[repr(C)]
struct NvShareWinHost {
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
        let raw = unsafe { nv_share_win_rs_create() };
        Self { raw }
    }

    pub fn can_share(&self) -> Result<bool, NvModStatus> {
        if self.raw.is_null() {
            return Ok(false);
        }
        let mut can: u8 = 0;
        // SAFETY: `self.raw` and `&mut can` are valid for the call.
        let rc = unsafe { nv_share_win_rs_can_share(self.raw, &mut can) };
        if rc == 0 {
            Ok(can != 0)
        } else {
            Err(NvModStatus::from_i32(rc))
        }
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
        let mut out_res = RawShareResult {
            outcome: 0,
            activity_type: [0u8; crate::MAX_SHARE_ACTIVITY_TYPE_BYTES],
            activity_type_len: 0,
        };
        // SAFETY: `raw_payload` pointers borrow from `payload` and stack arrays for this call.
        let rc = unsafe { nv_share_win_rs_share(self.raw, &raw_payload, &mut out_res) };
        let res = if rc == 0 {
            Ok(ShareResult {
                outcome: ShareOutcome::from_repr(out_res.outcome).unwrap_or(ShareOutcome::Dismissed),
                activity_type: decode_activity_type(
                    out_res.activity_type.as_ptr(),
                    out_res.activity_type_len,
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
