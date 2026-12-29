use std::ffi::c_void;

use super::async_ffi::{AsyncCOsHost, AsyncShareHostOps, ShareDoneCb};
use super::RawSharePayload;

#[repr(C)]
pub(super) struct NvShareLinuxHost {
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

pub(super) struct LinuxOps;

impl AsyncShareHostOps for LinuxOps {
    type RawHost = NvShareLinuxHost;

    unsafe fn create() -> *mut Self::RawHost {
        // SAFETY: allocates the opaque Linux share host.
        unsafe { nv_share_linux_rs_create() }
    }

    unsafe fn destroy(host: *mut Self::RawHost) {
        // SAFETY: frees the opaque Linux share host.
        unsafe { nv_share_linux_rs_destroy(host) };
    }

    unsafe fn can_share(host: *mut Self::RawHost, out_can: *mut u8) -> i32 {
        // SAFETY: `host` and `out_can` are valid for the call.
        unsafe { nv_share_linux_rs_can_share(host, out_can) }
    }

    unsafe fn share(
        host: *mut Self::RawHost,
        payload: *const RawSharePayload,
        on_done: ShareDoneCb,
        ctx: *mut c_void,
    ) {
        // SAFETY: copies payload synchronously before spawning worker and invokes `on_done` once.
        unsafe { nv_share_linux_rs_share(host, payload, on_done, ctx) };
    }
}

pub(super) type OsHost = AsyncCOsHost<LinuxOps>;
