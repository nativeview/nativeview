use nativeview_host_services::ServiceError;

#[cfg(target_os = "macos")]
use std::ffi::c_void;
#[cfg(target_os = "macos")]
use std::sync::Weak;

use crate::AppClipOverlayPosition;
use super::map_status;
#[cfg(target_os = "macos")]
use super::{on_inbound_url, NativeLinkingInner, UrlCallback};

#[cfg(target_os = "macos")]
#[repr(C)]
pub struct NvLinkingAppleUrlHook {
    _private: [u8; 0],
}

unsafe extern "C" {
    fn nv_linking_apple_rs_open_url(url: *const u8, url_len: usize) -> i32;
    fn nv_linking_apple_rs_can_open_url(
        url: *const u8,
        url_len: usize,
        out_can: *mut u8,
    ) -> i32;
    fn nv_linking_apple_rs_is_app_clip() -> u8;
    fn nv_linking_apple_rs_present_app_clip_overlay(position: u8) -> i32;
    fn nv_linking_apple_rs_dismiss_app_clip_overlay() -> i32;
    #[cfg(target_os = "macos")]
    fn nv_linking_apple_rs_install_get_url_hook(
        on_url: UrlCallback,
        ctx: *mut c_void,
    ) -> *mut NvLinkingAppleUrlHook;
    #[cfg(target_os = "macos")]
    fn nv_linking_apple_rs_uninstall_get_url_hook(hook: *mut NvLinkingAppleUrlHook);
}

pub fn open_url(url: &str) -> Result<(), ServiceError> {
    // SAFETY: `url.as_ptr()` is valid for `url.len()` bytes for the duration of the FFI call.
    let rc = unsafe { nv_linking_apple_rs_open_url(url.as_ptr(), url.len()) };
    if rc == 0 {
        Ok(())
    } else {
        Err(map_status(rc, "Apple linking open_url"))
    }
}

pub fn can_open_url(url: &str) -> Result<bool, ServiceError> {
    let mut can: u8 = 0;
    // SAFETY: `url` bytes and `&mut can` are valid for the duration of the FFI call.
    let rc = unsafe { nv_linking_apple_rs_can_open_url(url.as_ptr(), url.len(), &mut can) };
    if rc == 0 {
        Ok(can != 0)
    } else {
        Err(map_status(rc, "Apple linking can_open_url"))
    }
}

pub fn forward_url(_channel: Option<&str>, _url: &str) -> Result<bool, ServiceError> {
    Ok(false)
}

pub fn is_app_clip() -> Result<bool, ServiceError> {
    // SAFETY: pure read-only query against `NSBundle.mainBundle`.
    Ok(unsafe { nv_linking_apple_rs_is_app_clip() } != 0)
}

pub fn present_app_clip_overlay(position: AppClipOverlayPosition) -> Result<(), ServiceError> {
    // SAFETY: passes a valid `u8` overlay position discriminant to the Apple core.
    let rc = unsafe { nv_linking_apple_rs_present_app_clip_overlay(position as u8) };
    if rc == 0 {
        Ok(())
    } else {
        Err(map_status(rc, "Apple linking present_app_clip_overlay"))
    }
}

pub fn dismiss_app_clip_overlay() -> Result<(), ServiceError> {
    // SAFETY: invokes the Apple core dismiss helper on the main queue.
    let rc = unsafe { nv_linking_apple_rs_dismiss_app_clip_overlay() };
    if rc == 0 {
        Ok(())
    } else {
        Err(map_status(rc, "Apple linking dismiss_app_clip_overlay"))
    }
}

#[cfg(target_os = "macos")]
pub struct RawInboundHook {
    hook: *mut NvLinkingAppleUrlHook,
    ctx: *mut Weak<NativeLinkingInner>,
}

// SAFETY: `NvLinkingAppleUrlHook` synchronizes handler access internally with a mutex and
// `Weak<NativeLinkingInner>` is `Send + Sync`.
#[cfg(target_os = "macos")]
unsafe impl Send for RawInboundHook {}
// SAFETY: `RawInboundHook` is immutable after construction and only mutates `hook`/`ctx` in `Drop`.
#[cfg(target_os = "macos")]
unsafe impl Sync for RawInboundHook {}

#[cfg(target_os = "macos")]
impl Drop for RawInboundHook {
    fn drop(&mut self) {
        // SAFETY: uninstall detaches the ObjC handler before freeing the heap-allocated `Weak`.
        unsafe {
            nv_linking_apple_rs_uninstall_get_url_hook(self.hook);
            if !self.ctx.is_null() {
                drop(Box::from_raw(self.ctx));
                self.ctx = std::ptr::null_mut();
            }
        }
    }
}

#[cfg(target_os = "macos")]
pub fn install_inbound_hook(
    weak: Weak<NativeLinkingInner>,
    _channel: Option<&str>,
) -> Option<RawInboundHook> {
    let ctx = Box::into_raw(Box::new(weak));
    // SAFETY: `ctx` remains valid until `RawInboundHook::drop` uninstalls the hook first.
    let hook = unsafe { nv_linking_apple_rs_install_get_url_hook(on_inbound_url, ctx.cast()) };
    if hook.is_null() {
        // SAFETY: install failed so no handler holds `ctx`.
        unsafe { drop(Box::from_raw(ctx)) };
        return None;
    }
    Some(RawInboundHook { hook, ctx })
}
