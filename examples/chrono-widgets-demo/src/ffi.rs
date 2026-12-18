//! C FFI entrypoints linked into the experimental iOS Simulator `.app` / `.appex` for on-device
//! compilation and state persistence.

use core::ffi::{c_char, CStr};
use std::path::Path;

use crate::app::compile_widget_archive;
use crate::model::DemoState;

/// Frees a buffer previously allocated by [`nv_chrono_demo_splice`].
///
/// # Safety
/// `(ptr, len, cap)` must have been returned by [`nv_chrono_demo_splice`] and not yet freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_chrono_demo_free(ptr: *mut u8, len: usize, cap: usize) {
    if !ptr.is_null() && cap > 0 {
        // SAFETY: `ptr`, `len`, and `cap` originated from `Vec::into_raw_parts` in `nv_chrono_demo_splice`.
        unsafe {
            let _ = Vec::from_raw_parts(ptr, len, cap);
        }
    }
}

/// Compiles the full NativeView demo widget (`kind_utf8`) directly on-device into `dummy_ptr[..dummy_len]`
/// using persistent state loaded from `state_dir_utf8`.
///
/// Writes `(ptr, len, cap)` into the out pointers and returns `0` on success, `-1` on error.
///
/// # Safety
/// `dummy_ptr` must be valid for `dummy_len` bytes; out pointers must be valid and non-null;
/// string pointers must be valid NUL-terminated UTF-8 or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_chrono_demo_splice(
    dummy_ptr: *const u8,
    dummy_len: usize,
    kind_utf8: *const c_char,
    state_dir_utf8: *const c_char,
    out_ptr: *mut *mut u8,
    out_len: *mut usize,
    out_cap: *mut usize,
) -> i32 {
    if dummy_ptr.is_null()
        || dummy_len < 24
        || out_ptr.is_null()
        || out_len.is_null()
        || out_cap.is_null()
    {
        return -1;
    }
    // SAFETY: Caller guarantees non-null out pointers.
    unsafe {
        *out_ptr = core::ptr::null_mut();
        *out_len = 0;
        *out_cap = 0;
    }
    // SAFETY: Caller guarantees `dummy_ptr` points to `dummy_len` valid readable bytes.
    let dummy = unsafe { core::slice::from_raw_parts(dummy_ptr, dummy_len) };
    let kind_arg = cstr_or(kind_utf8, "");
    let resolved_kind: String = if !kind_arg.is_empty() {
        kind_arg.to_owned()
    } else {
        nativeview_widgets_chrono_archive::ArchiveTemplate::from_archive_bytes(dummy)
            .ok()
            .and_then(|t| t.widget_kind)
            .unwrap_or_else(|| "holo_studio".to_owned())
    };
    let state_dir = cstr_or(state_dir_utf8, "");
    let state = if state_dir.is_empty() {
        DemoState::default()
    } else {
        DemoState::load_from_dir(Path::new(state_dir))
    };
    match compile_widget_archive(&resolved_kind, dummy, &state) {
        Ok(mut bytes) => {
            let ptr = bytes.as_mut_ptr();
            let len = bytes.len();
            let cap = bytes.capacity();
            core::mem::forget(bytes);
            // SAFETY: Caller guarantees valid non-null out pointers.
            unsafe {
                *out_ptr = ptr;
                *out_len = len;
                *out_cap = cap;
            }
            0
        }
        Err(_) => -1,
    }
}

/// Applies an interactive tap action to persisted on-device state in `state_dir_utf8`.
///
/// # Safety
/// String pointers must be valid NUL-terminated UTF-8 or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_chrono_demo_dispatch_action(
    action_id_utf8: *const c_char,
    payload_utf8: *const c_char,
    state_dir_utf8: *const c_char,
) -> i32 {
    let action_id = cstr_or(action_id_utf8, "");
    let payload = cstr_or(payload_utf8, "");
    let state_dir = cstr_or(state_dir_utf8, "");
    if action_id.is_empty() || state_dir.is_empty() {
        return -1;
    }
    let dir = Path::new(state_dir);
    let mut state = DemoState::load_from_dir(dir);
    state.apply_action(action_id, payload);
    state.save_to_dir(dir);
    0
}

fn cstr_or<'a>(ptr: *const c_char, fallback: &'a str) -> &'a str {
    if ptr.is_null() {
        return fallback;
    }
    // SAFETY: Caller guarantees NUL-terminated C string when non-null.
    unsafe { CStr::from_ptr(ptr) }.to_str().unwrap_or(fallback)
}
