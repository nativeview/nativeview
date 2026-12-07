//! Apple (macOS `NSPasteboard` / iOS `UIPasteboard`) Rust FFI wrapper over `core.m`.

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
    fn nv_clip_apple_rs_read_text(
        pb_name: *const u8,
        pb_name_len: usize,
        on_bytes: BytesCb,
        ctx: *mut c_void,
    ) -> i32;
    fn nv_clip_apple_rs_write_text(
        pb_name: *const u8,
        pb_name_len: usize,
        text: *const u8,
        text_len: usize,
    ) -> i32;
    fn nv_clip_apple_rs_has_text(
        pb_name: *const u8,
        pb_name_len: usize,
        out_has: *mut u8,
    ) -> i32;
    fn nv_clip_apple_rs_clear(pb_name: *const u8, pb_name_len: usize) -> i32;
    fn nv_clip_apple_rs_read_format(
        pb_name: *const u8,
        pb_name_len: usize,
        format: u8,
        on_bytes: BytesCb,
        ctx: *mut c_void,
    ) -> i32;
    fn nv_clip_apple_rs_write_rich(
        pb_name: *const u8,
        pb_name_len: usize,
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
    fn nv_clip_apple_rs_has_format(
        pb_name: *const u8,
        pb_name_len: usize,
        format: u8,
        out_has: *mut u8,
    ) -> i32;
    fn nv_clip_apple_rs_read_image_png(
        pb_name: *const u8,
        pb_name_len: usize,
        on_bytes: BytesCb,
        ctx: *mut c_void,
    ) -> i32;
    fn nv_clip_apple_rs_write_image_png(
        pb_name: *const u8,
        pb_name_len: usize,
        png: *const u8,
        png_len: usize,
    ) -> i32;
    fn nv_clip_apple_rs_read_files(
        pb_name: *const u8,
        pb_name_len: usize,
        on_bytes: BytesCb,
        ctx: *mut c_void,
    ) -> i32;
    fn nv_clip_apple_rs_write_files(
        pb_name: *const u8,
        pb_name_len: usize,
        nul_paths: *const u8,
        total_len: usize,
    ) -> i32;
    #[cfg(test)]
    fn nv_clip_apple_rs_release_named(pb_name: *const u8, pb_name_len: usize);
}

fn name_slice(pb_name: Option<&str>) -> (*const u8, usize) {
    pb_name
        .filter(|s| !s.is_empty())
        .map_or((core::ptr::null(), 0), |s| (s.as_ptr(), s.len()))
}

pub(crate) fn read_text_named(pb_name: Option<&str>) -> Result<Option<String>, ServiceError> {
    let (name_ptr, name_len) = name_slice(pb_name);
    let mut out: Option<String> = None;
    // SAFETY: `out` stays alive for the synchronous callback invocation.
    let rc = unsafe {
        nv_clip_apple_rs_read_text(
            name_ptr,
            name_len,
            collect_utf8_callback,
            (&raw mut out).cast::<c_void>(),
        )
    };
    match rc {
        STATUS_OK => Ok(out),
        STATUS_OK_NONE => Ok(None),
        _ => Err(map_c_core_status(rc, "Apple clipboard read_text")),
    }
}

pub(crate) fn write_text_named(pb_name: Option<&str>, text: &str) -> Result<(), ServiceError> {
    let (name_ptr, name_len) = name_slice(pb_name);
    let text_ptr = if text.is_empty() { core::ptr::null() } else { text.as_ptr() };
    // SAFETY: Both slices are valid UTF-8 for the duration of the FFI call.
    let rc = unsafe { nv_clip_apple_rs_write_text(name_ptr, name_len, text_ptr, text.len()) };
    if rc == STATUS_OK {
        Ok(())
    } else {
        Err(map_c_core_status(rc, "Apple clipboard write_text"))
    }
}

pub(crate) fn has_text_named(pb_name: Option<&str>) -> Result<bool, ServiceError> {
    let (name_ptr, name_len) = name_slice(pb_name);
    let mut has = 0u8;
    // SAFETY: `has` is a valid stack output pointer.
    let rc = unsafe { nv_clip_apple_rs_has_text(name_ptr, name_len, &raw mut has) };
    if rc == STATUS_OK {
        Ok(has != 0)
    } else {
        Err(map_c_core_status(rc, "Apple clipboard has_text"))
    }
}

pub(crate) fn clear_named(pb_name: Option<&str>) -> Result<(), ServiceError> {
    let (name_ptr, name_len) = name_slice(pb_name);
    // SAFETY: Name slice is valid for the duration of the call.
    let rc = unsafe { nv_clip_apple_rs_clear(name_ptr, name_len) };
    if rc == STATUS_OK {
        Ok(())
    } else {
        Err(map_c_core_status(rc, "Apple clipboard clear"))
    }
}

pub(crate) fn read_format_named(
    pb_name: Option<&str>,
    format: ClipboardFormat,
) -> Result<Option<String>, ServiceError> {
    let (name_ptr, name_len) = name_slice(pb_name);
    let mut out: Option<String> = None;
    // SAFETY: `out` stays alive for the synchronous callback invocation.
    let rc = unsafe {
        nv_clip_apple_rs_read_format(
            name_ptr,
            name_len,
            format as u8,
            collect_utf8_callback,
            (&raw mut out).cast::<c_void>(),
        )
    };
    match rc {
        STATUS_OK => Ok(out),
        STATUS_OK_NONE => Ok(None),
        _ => Err(map_c_core_status(rc, "Apple clipboard read_format")),
    }
}

pub(crate) fn read_rich_named(
    pb_name: Option<&str>,
) -> Result<Option<RichClipboardPayload>, ServiceError> {
    let plain_text = read_format_named(pb_name, ClipboardFormat::PlainText)?;
    let html = read_format_named(pb_name, ClipboardFormat::Html)?;
    let rtf = read_format_named(pb_name, ClipboardFormat::Rtf)?;
    if plain_text.is_none() && html.is_none() && rtf.is_none() {
        return Ok(None);
    }
    Ok(Some(RichClipboardPayload { plain_text, html, rtf }))
}

pub(crate) fn write_rich_named(
    pb_name: Option<&str>,
    payload: &RichClipboardPayload,
) -> Result<(), ServiceError> {
    let (name_ptr, name_len) = name_slice(pb_name);
    let (pp, pl, hp) = opt_slice(payload.plain_text.as_deref());
    let (hp_ptr, hl, hh) = opt_slice(payload.html.as_deref());
    let (rp, rl, hr) = opt_slice(payload.rtf.as_deref());
    // SAFETY: All slices are valid UTF-8 for the duration of the FFI call.
    let rc = unsafe {
        nv_clip_apple_rs_write_rich(name_ptr, name_len, pp, pl, hp, hp_ptr, hl, hh, rp, rl, hr)
    };
    if rc == STATUS_OK {
        Ok(())
    } else {
        Err(map_c_core_status(rc, "Apple clipboard write_rich"))
    }
}

pub(crate) fn has_format_named(
    pb_name: Option<&str>,
    format: ClipboardFormat,
) -> Result<bool, ServiceError> {
    let (name_ptr, name_len) = name_slice(pb_name);
    let mut has = 0u8;
    // SAFETY: `has` is a valid stack output pointer.
    let rc = unsafe { nv_clip_apple_rs_has_format(name_ptr, name_len, format as u8, &raw mut has) };
    if rc == STATUS_OK {
        Ok(has != 0)
    } else {
        Err(map_c_core_status(rc, "Apple clipboard has_format"))
    }
}

pub(crate) fn read_image_png_named(pb_name: Option<&str>) -> Result<Option<Vec<u8>>, ServiceError> {
    let (name_ptr, name_len) = name_slice(pb_name);
    let mut out: Option<Vec<u8>> = None;
    // SAFETY: `out` stays alive for the synchronous callback invocation.
    let rc = unsafe {
        nv_clip_apple_rs_read_image_png(
            name_ptr,
            name_len,
            collect_bytes_callback,
            (&raw mut out).cast::<c_void>(),
        )
    };
    match rc {
        STATUS_OK => Ok(out),
        STATUS_OK_NONE => Ok(None),
        _ => Err(map_c_core_status(rc, "Apple clipboard read_image_png")),
    }
}

pub(crate) fn write_image_png_named(pb_name: Option<&str>, png: &[u8]) -> Result<(), ServiceError> {
    let (name_ptr, name_len) = name_slice(pb_name);
    let ptr = if png.is_empty() { core::ptr::null() } else { png.as_ptr() };
    // SAFETY: Both slices remain valid for the duration of the FFI call.
    let rc = unsafe { nv_clip_apple_rs_write_image_png(name_ptr, name_len, ptr, png.len()) };
    if rc == STATUS_OK {
        Ok(())
    } else {
        Err(map_c_core_status(rc, "Apple clipboard write_image_png"))
    }
}

pub(crate) fn read_files_named(pb_name: Option<&str>) -> Result<Option<Vec<String>>, ServiceError> {
    let (name_ptr, name_len) = name_slice(pb_name);
    let mut raw: Option<Vec<u8>> = None;
    // SAFETY: `raw` stays alive for the synchronous callback invocation.
    let rc = unsafe {
        nv_clip_apple_rs_read_files(
            name_ptr,
            name_len,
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
        _ => Err(map_c_core_status(rc, "Apple clipboard read_files")),
    }
}

pub(crate) fn write_files_named(pb_name: Option<&str>, paths: &[String]) -> Result<(), ServiceError> {
    let nul_buf = encode_nul_paths(paths)?;
    let (name_ptr, name_len) = name_slice(pb_name);
    // SAFETY: Both slices remain valid for the duration of the FFI call.
    let rc = unsafe {
        nv_clip_apple_rs_write_files(name_ptr, name_len, nul_buf.as_ptr(), nul_buf.len())
    };
    if rc == STATUS_OK {
        Ok(())
    } else {
        Err(map_c_core_status(rc, "Apple clipboard write_files"))
    }
}

#[cfg(test)]
pub(crate) fn release_named(pb_name: &str) {
    if !pb_name.is_empty() {
        // SAFETY: Name slice is valid for the duration of the call.
        unsafe { nv_clip_apple_rs_release_named(pb_name.as_ptr(), pb_name.len()) };
    }
}

pub fn read_text() -> Result<Option<String>, ServiceError> {
    read_text_named(None)
}

pub fn write_text(text: &str) -> Result<(), ServiceError> {
    write_text_named(None, text)
}

pub fn has_text() -> Result<bool, ServiceError> {
    has_text_named(None)
}

pub fn clear() -> Result<(), ServiceError> {
    clear_named(None)
}

pub fn read_rich() -> Result<Option<RichClipboardPayload>, ServiceError> {
    read_rich_named(None)
}

pub fn write_rich(payload: RichClipboardPayload) -> Result<(), ServiceError> {
    write_rich_named(None, &payload)
}

pub fn has_format(format: ClipboardFormat) -> Result<bool, ServiceError> {
    has_format_named(None, format)
}

pub fn read_image_png() -> Result<Option<Vec<u8>>, ServiceError> {
    read_image_png_named(None)
}

pub fn write_image_png(png: &[u8]) -> Result<(), ServiceError> {
    write_image_png_named(None, png)
}

pub fn read_files() -> Result<Option<Vec<String>>, ServiceError> {
    read_files_named(None)
}

pub fn write_files(paths: &[String]) -> Result<(), ServiceError> {
    write_files_named(None, paths)
}
