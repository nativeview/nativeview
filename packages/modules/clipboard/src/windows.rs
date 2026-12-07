//! Win32 clipboard Rust FFI wrapper over `windows/core.c`.

use core::ffi::c_void;

use nativeview_abi::NvModStatus;
use nativeview_host_services::ServiceError;

use crate::native::{
    collect_bytes_callback, collect_utf8_callback, decode_nul_paths, encode_nul_paths,
    map_c_core_status, opt_slice,
};
use crate::{ClipboardFormat, RichClipboardPayload};

const STATUS_OK: i32 = 0;
const STATUS_OK_NONE: i32 = 1;

const _: () = {
    assert!(STATUS_OK == NvModStatus::Ok.as_i32());
    assert!(STATUS_OK_NONE == NvModStatus::OkNone.as_i32());
};

type BytesCb = unsafe extern "C" fn(ctx: *mut c_void, ptr: *const u8, len: usize);

unsafe extern "C" {
    fn nv_clip_win_rs_write_text(owner_hwnd: *mut c_void, text: *const u8, text_len: usize) -> i32;
    fn nv_clip_win_rs_clear(owner_hwnd: *mut c_void) -> i32;
    fn nv_clip_win_rs_read_format(
        owner_hwnd: *mut c_void,
        format: u8,
        on_bytes: BytesCb,
        ctx: *mut c_void,
    ) -> i32;
    fn nv_clip_win_rs_write_rich(
        owner_hwnd: *mut c_void,
        plain: *const u8,
        plain_len: usize,
        has_plain: u8,
        html: *const u8,
        html_len: usize,
        has_html: u8,
        rtf: *const u8,
        rtf_len: usize,
        has_rtf: u8,
    ) -> i32;
    fn nv_clip_win_rs_has_format(owner_hwnd: *mut c_void, format: u8, out_has: *mut u8) -> i32;
    fn nv_clip_win_rs_read_image_png(
        owner_hwnd: *mut c_void,
        on_bytes: BytesCb,
        ctx: *mut c_void,
    ) -> i32;
    fn nv_clip_win_rs_write_image_png(
        owner_hwnd: *mut c_void,
        png: *const u8,
        png_len: usize,
    ) -> i32;
    fn nv_clip_win_rs_read_files(
        owner_hwnd: *mut c_void,
        on_bytes: BytesCb,
        ctx: *mut c_void,
    ) -> i32;
    fn nv_clip_win_rs_write_files(
        owner_hwnd: *mut c_void,
        nul_paths: *const u8,
        total_len: usize,
    ) -> i32;
}

fn read_format(format: ClipboardFormat) -> Result<Option<String>, ServiceError> {
    let mut out: Option<String> = None;
    // SAFETY: `out` stays alive for the synchronous callback invocation.
    let rc = unsafe {
        nv_clip_win_rs_read_format(
            core::ptr::null_mut(),
            format as u8,
            collect_utf8_callback,
            (&raw mut out).cast::<c_void>(),
        )
    };
    match rc {
        STATUS_OK => Ok(out),
        STATUS_OK_NONE => Ok(None),
        _ => Err(map_c_core_status(rc, "Win32 clipboard read_format")),
    }
}

pub fn read_text() -> Result<Option<String>, ServiceError> {
    read_format(ClipboardFormat::PlainText)
}

pub fn write_text(text: &str) -> Result<(), ServiceError> {
    let ptr = if text.is_empty() { core::ptr::null() } else { text.as_ptr() };
    // SAFETY: `text` is valid UTF-8 for the duration of the FFI call.
    let rc = unsafe { nv_clip_win_rs_write_text(core::ptr::null_mut(), ptr, text.len()) };
    if rc == STATUS_OK {
        Ok(())
    } else {
        Err(map_c_core_status(rc, "Win32 clipboard write_text"))
    }
}

pub fn has_text() -> Result<bool, ServiceError> {
    has_format(ClipboardFormat::PlainText)
}

pub fn clear() -> Result<(), ServiceError> {
    // SAFETY: Null owner HWND is valid for `OpenClipboard(NULL)`.
    let rc = unsafe { nv_clip_win_rs_clear(core::ptr::null_mut()) };
    if rc == STATUS_OK {
        Ok(())
    } else {
        Err(map_c_core_status(rc, "Win32 clipboard clear"))
    }
}

pub fn read_rich() -> Result<Option<RichClipboardPayload>, ServiceError> {
    let plain_text = read_format(ClipboardFormat::PlainText)?;
    let html = read_format(ClipboardFormat::Html)?;
    let rtf = read_format(ClipboardFormat::Rtf)?;
    if plain_text.is_none() && html.is_none() && rtf.is_none() {
        return Ok(None);
    }
    Ok(Some(RichClipboardPayload { plain_text, html, rtf }))
}

pub fn write_rich(payload: RichClipboardPayload) -> Result<(), ServiceError> {
    let (pp, pl, hp) = opt_slice(payload.plain_text.as_deref());
    let (hp_ptr, hl, hh) = opt_slice(payload.html.as_deref());
    let (rp, rl, hr) = opt_slice(payload.rtf.as_deref());
    // SAFETY: All slices are valid UTF-8 for the duration of the FFI call.
    let rc = unsafe {
        nv_clip_win_rs_write_rich(
            core::ptr::null_mut(),
            pp,
            pl,
            hp,
            hp_ptr,
            hl,
            hh,
            rp,
            rl,
            hr,
        )
    };
    if rc == STATUS_OK {
        Ok(())
    } else {
        Err(map_c_core_status(rc, "Win32 clipboard write_rich"))
    }
}

pub fn has_format(format: ClipboardFormat) -> Result<bool, ServiceError> {
    let mut has = 0u8;
    // SAFETY: `has` is a valid stack output pointer.
    let rc =
        unsafe { nv_clip_win_rs_has_format(core::ptr::null_mut(), format as u8, &raw mut has) };
    if rc == STATUS_OK {
        Ok(has != 0)
    } else {
        Err(map_c_core_status(rc, "Win32 clipboard has_format"))
    }
}

pub fn read_image_png() -> Result<Option<Vec<u8>>, ServiceError> {
    let mut out: Option<Vec<u8>> = None;
    // SAFETY: `out` stays alive for the synchronous callback invocation.
    let rc = unsafe {
        nv_clip_win_rs_read_image_png(
            core::ptr::null_mut(),
            collect_bytes_callback,
            (&raw mut out).cast::<c_void>(),
        )
    };
    match rc {
        STATUS_OK => Ok(out),
        STATUS_OK_NONE => Ok(None),
        _ => Err(map_c_core_status(rc, "Win32 clipboard read_image_png")),
    }
}

pub fn write_image_png(png: &[u8]) -> Result<(), ServiceError> {
    let ptr = if png.is_empty() { core::ptr::null() } else { png.as_ptr() };
    // SAFETY: `png` remains valid for the duration of the FFI call.
    let rc = unsafe { nv_clip_win_rs_write_image_png(core::ptr::null_mut(), ptr, png.len()) };
    if rc == STATUS_OK {
        Ok(())
    } else {
        Err(map_c_core_status(rc, "Win32 clipboard write_image_png"))
    }
}

pub fn read_files() -> Result<Option<Vec<String>>, ServiceError> {
    let mut raw: Option<Vec<u8>> = None;
    // SAFETY: `raw` stays alive for the synchronous callback invocation.
    let rc = unsafe {
        nv_clip_win_rs_read_files(
            core::ptr::null_mut(),
            collect_bytes_callback,
            (&raw mut raw).cast::<c_void>(),
        )
    };
    match rc {
        STATUS_OK => match raw {
            Some(buf) => decode_nul_paths(&buf),
            None => Ok(None),
        },
        STATUS_OK_NONE => Ok(None),
        _ => Err(map_c_core_status(rc, "Win32 clipboard read_files")),
    }
}

pub fn write_files(paths: &[String]) -> Result<(), ServiceError> {
    let nul_buf = encode_nul_paths(paths)?;
    // SAFETY: `nul_buf` remains valid for the duration of the FFI call.
    let rc = unsafe {
        nv_clip_win_rs_write_files(core::ptr::null_mut(), nul_buf.as_ptr(), nul_buf.len())
    };
    if rc == STATUS_OK {
        Ok(())
    } else {
        Err(map_c_core_status(rc, "Win32 clipboard write_files"))
    }
}
