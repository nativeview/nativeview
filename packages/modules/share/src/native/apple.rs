use std::ffi::c_void;

use super::async_ffi::{AsyncCOsHost, AsyncShareHostOps, ShareDoneCb};
use super::RawSharePayload;

#[repr(C)]
pub(super) struct NvShareAppleHost {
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

pub(super) struct AppleOps;

impl AsyncShareHostOps for AppleOps {
    type RawHost = NvShareAppleHost;

    unsafe fn create() -> *mut Self::RawHost {
        // SAFETY: allocates an opaque Apple share host handle.
        unsafe { nv_share_apple_rs_create() }
    }

    unsafe fn destroy(host: *mut Self::RawHost) {
        // SAFETY: destroys the Apple share host and drains/suppresses pending callbacks.
        unsafe { nv_share_apple_rs_destroy(host) };
    }

    unsafe fn can_share(host: *mut Self::RawHost, out_can: *mut u8) -> i32 {
        // SAFETY: `host` and `out_can` are valid for the call.
        unsafe { nv_share_apple_rs_can_share(host, out_can) }
    }

    unsafe fn share(
        host: *mut Self::RawHost,
        payload: *const RawSharePayload,
        on_done: ShareDoneCb,
        ctx: *mut c_void,
    ) {
        // SAFETY: copies payload synchronously before returning and invokes `on_done` once.
        unsafe { nv_share_apple_rs_share(host, payload, on_done, ctx) };
    }
}

pub(super) type OsHost = AsyncCOsHost<AppleOps>;
