use std::ffi::{c_char, c_void};
use std::sync::Weak;

use nativeview_host_services::ServiceError;

use crate::AppClipOverlayPosition;
use super::{
    channel_to_cstr, install_c_inbound_hook, map_status, CInboundHook, NativeLinkingInner,
    UrlCallback,
};

#[repr(C)]
pub struct NvLinkingWinUrlHook {
    _private: [u8; 0],
}

unsafe extern "C" {
    fn nv_linking_win_rs_open_url(
        owner_hwnd: *mut c_void,
        url: *const u8,
        url_len: usize,
        out_shell_rc: *mut isize,
    ) -> i32;
    fn nv_linking_win_rs_can_open_url(
        url: *const u8,
        url_len: usize,
        out_can: *mut u8,
    ) -> i32;
    fn nv_linking_win_rs_install_inbound_hook(
        channel_name: *const c_char,
        on_url: UrlCallback,
        ctx: *mut c_void,
    ) -> *mut NvLinkingWinUrlHook;
    fn nv_linking_win_rs_uninstall_inbound_hook(hook: *mut NvLinkingWinUrlHook);
    fn nv_linking_win_rs_forward_url(
        channel_name: *const c_char,
        url: *const u8,
        url_len: usize,
    ) -> i32;
}

pub fn open_url(url: &str) -> Result<(), ServiceError> {
    let mut shell_rc: isize = 0;
    // SAFETY: `url` bytes and `&mut shell_rc` are valid for the duration of the FFI call.
    let rc = unsafe {
        nv_linking_win_rs_open_url(
            std::ptr::null_mut(),
            url.as_ptr(),
            url.len(),
            &mut shell_rc,
        )
    };
    if rc == 0 {
        Ok(())
    } else if rc == -7 && shell_rc != 0 {
        Err(ServiceError::IoError(format!(
            "ShellExecuteW failed ({shell_rc})"
        )))
    } else {
        Err(map_status(rc, "Win32 linking open_url"))
    }
}

pub fn can_open_url(url: &str) -> Result<bool, ServiceError> {
    let mut can: u8 = 0;
    // SAFETY: `url` bytes and `&mut can` are valid for the duration of the FFI call.
    let rc = unsafe { nv_linking_win_rs_can_open_url(url.as_ptr(), url.len(), &mut can) };
    if rc == 0 {
        Ok(can != 0)
    } else {
        Err(map_status(rc, "Win32 linking can_open_url"))
    }
}

pub fn forward_url(channel: Option<&str>, url: &str) -> Result<bool, ServiceError> {
    let c_ch = channel_to_cstr(channel);
    let ch_ptr = c_ch.as_ref().map_or(std::ptr::null(), |c| c.as_ptr());
    // SAFETY: `ch_ptr` (NULL or NUL-terminated) and `url` bytes remain valid during the call.
    let rc = unsafe { nv_linking_win_rs_forward_url(ch_ptr, url.as_ptr(), url.len()) };
    match rc {
        0 => Ok(true),
        -5 => Ok(false),
        other => Err(map_status(other, "Win32 linking forward_url")),
    }
}

pub fn is_app_clip() -> Result<bool, ServiceError> {
    Ok(false)
}

pub fn present_app_clip_overlay(_position: AppClipOverlayPosition) -> Result<(), ServiceError> {
    Err(ServiceError::Unsupported)
}

pub fn dismiss_app_clip_overlay() -> Result<(), ServiceError> {
    Err(ServiceError::Unsupported)
}

pub(super) type RawInboundHook = CInboundHook<NvLinkingWinUrlHook>;

pub fn install_inbound_hook(
    weak: Weak<NativeLinkingInner>,
    channel: Option<&str>,
) -> Option<RawInboundHook> {
    install_c_inbound_hook(
        weak,
        channel,
        nv_linking_win_rs_install_inbound_hook,
        nv_linking_win_rs_uninstall_inbound_hook,
    )
}
