use std::ffi::c_void;

use super::{AuthDoneRawCb, COsHost, PlatformAuthOps};

#[repr(C)]
pub(super) struct NvWebAuthAppleHost {
    _private: [u8; 0],
}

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

pub(super) struct AppleAuthOps;

impl PlatformAuthOps for AppleAuthOps {
    type RawHost = NvWebAuthAppleHost;

    unsafe fn create() -> *mut Self::RawHost {
        // SAFETY: allocates an opaque Apple web-auth host handle owned until `destroy`.
        unsafe { nv_web_auth_apple_rs_create() }
    }

    unsafe fn destroy(host: *mut Self::RawHost) {
        // SAFETY: caller passes a live handle returned by `create` and never uses it again.
        unsafe { nv_web_auth_apple_rs_destroy(host) };
    }

    unsafe fn can_authenticate(host: *mut Self::RawHost) -> u8 {
        // SAFETY: caller passes a live handle returned by `create`.
        unsafe { nv_web_auth_apple_rs_can_authenticate(host) }
    }

    unsafe fn authenticate(
        host: *mut Self::RawHost,
        url: *const u8,
        url_len: usize,
        callback_scheme: *const u8,
        callback_scheme_len: usize,
        ephemeral_session: u8,
        on_done: AuthDoneRawCb,
        ctx: *mut c_void,
    ) -> i32 {
        // SAFETY: caller ensures `host` is live, byte slices are valid for the call, and `ctx`
        // matches `on_done`'s ownership contract.
        unsafe {
            nv_web_auth_apple_rs_authenticate(
                host,
                url,
                url_len,
                callback_scheme,
                callback_scheme_len,
                ephemeral_session,
                on_done,
                ctx,
            )
        }
    }

    unsafe fn cancel(host: *mut Self::RawHost) -> i32 {
        // SAFETY: caller passes a live handle returned by `create`.
        unsafe { nv_web_auth_apple_rs_cancel(host) }
    }
}

pub(super) type OsHost = COsHost<AppleAuthOps>;
