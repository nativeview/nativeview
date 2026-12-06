//! Native OS clipboard backends delegating to:
//! - Apple (macOS `NSPasteboard` / iOS `UIPasteboard`): canonical `core.m`
//! - Windows (`CF_UNICODETEXT`): canonical hardened `core.c`
//! - Linux: native Wayland (`wl_data_device_manager`) + X11 (`x11rb` ICCCM/`INCR`)
//! - Other targets (WASM/Android native crate): honest [`ServiceError::Unsupported`].

use core::ffi::c_void;
use std::sync::Arc;

use nativeview_host_services::ServiceError;

use nativeview_abi::NvModStatus;

use crate::{ClipboardAsyncBackend, ClipboardBackend};

/// Platform display handle supplied by desktop windowing hosts (e.g. `winit`) to bind OS
/// clipboards that require the active display connection (Linux Wayland `wl_display*` or X11).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NativeDisplayHandle {
    /// Raw Wayland `struct wl_display*` pointer; must remain valid until
    /// [`NativeClipboard::detach_display`] or drop.
    Wayland(*mut c_void),
    /// X11 display server (connects via `$DISPLAY`).
    X11,
}

/// RAII guard that calls [`NativeClipboard::detach_display`] on drop so windowing hosts detach
/// clipboard workers strictly before tearing down their display handle / event loop.
#[derive(Debug)]
pub struct NativeDisplayGuard(Arc<NativeClipboard>);

impl Drop for NativeDisplayGuard {
    fn drop(&mut self) {
        self.0.detach_display();
    }
}

/// Native OS [`ClipboardBackend`].
#[derive(Debug)]
pub struct NativeClipboard {
    #[cfg(target_os = "linux")]
    linux: crate::linux::LinuxClipboard,
}

impl Default for NativeClipboard {
    fn default() -> Self {
        Self::new()
    }
}

impl NativeClipboard {
    pub fn new() -> Self {
        Self {
            #[cfg(target_os = "linux")]
            linux: crate::linux::LinuxClipboard::new(),
        }
    }

    /// Binds a live OS display handle (used on Linux Wayland/X11; no-op on macOS/iOS/Windows).
    ///
    /// # Safety
    /// When `handle` is [`NativeDisplayHandle::Wayland(ptr)`], `ptr` must be a valid `wl_display*`
    /// that stays alive until [`Self::detach_display`] is called or `self` is dropped.
    pub unsafe fn bind_display_handle(&self, handle: NativeDisplayHandle) {
        #[cfg(target_os = "linux")]
        // SAFETY: Caller guarantees Wayland display lifetime per method contract.
        unsafe {
            self.linux.bind_display_handle(handle);
        }
        #[cfg(not(target_os = "linux"))]
        let _ = handle;
    }

    /// Detaches any bound display handle and stops background clipboard threads before the
    /// windowing display shuts down.
    pub fn detach_display(&self) {
        #[cfg(target_os = "linux")]
        self.linux.detach_display();
    }

    /// Binds `handle` to `this` and returns an RAII [`NativeDisplayGuard`] that calls
    /// [`Self::detach_display`] on drop.
    ///
    /// # Safety
    /// Same lifetime guarantee as [`Self::bind_display_handle`]: the returned guard must drop
    /// before the underlying display handle becomes invalid.
    pub unsafe fn bind_display_guard(
        this: &Arc<Self>,
        handle: NativeDisplayHandle,
    ) -> NativeDisplayGuard {
        // SAFETY: Caller guarantees `handle` stays valid until the returned guard drops.
        unsafe { this.bind_display_handle(handle) };
        NativeDisplayGuard(Arc::clone(this))
    }
}

impl NativeClipboard {
    fn os_read_text(&self) -> Result<Option<String>, ServiceError> {
        #[cfg(target_os = "linux")]
        {
            self.linux.read_text()
        }
        #[cfg(not(target_os = "linux"))]
        {
            platform::read_text()
        }
    }

    fn os_write_text(&self, text: &str) -> Result<(), ServiceError> {
        #[cfg(target_os = "linux")]
        {
            self.linux.write_text(text)
        }
        #[cfg(not(target_os = "linux"))]
        {
            platform::write_text(text)
        }
    }

    fn os_has_text(&self) -> Result<bool, ServiceError> {
        #[cfg(target_os = "linux")]
        {
            self.linux.has_text()
        }
        #[cfg(not(target_os = "linux"))]
        {
            platform::has_text()
        }
    }

    fn os_clear(&self) -> Result<(), ServiceError> {
        #[cfg(target_os = "linux")]
        {
            self.linux.clear()
        }
        #[cfg(not(target_os = "linux"))]
        {
            platform::clear()
        }
    }
}

impl ClipboardBackend for NativeClipboard {
    fn read_text(&self) -> Result<Option<String>, NvModStatus> {
        self.os_read_text().map_err(NvModStatus::from)
    }

    fn write_text(&self, text: &str) -> Result<(), NvModStatus> {
        self.os_write_text(text).map_err(NvModStatus::from)
    }

    fn has_text(&self) -> Result<bool, NvModStatus> {
        self.os_has_text().map_err(NvModStatus::from)
    }

    fn clear(&self) -> Result<(), NvModStatus> {
        self.os_clear().map_err(NvModStatus::from)
    }
}

impl ClipboardAsyncBackend for NativeClipboard {}

#[cfg(any(target_os = "macos", target_os = "ios", target_os = "windows"))]
fn map_c_core_status(rc: i32, op: &str) -> ServiceError {
    use nativeview_abi::NvModStatus;
    match rc {
        x if x == NvModStatus::Unsupported.as_i32() => ServiceError::Unsupported,
        x if x == NvModStatus::PermissionDenied.as_i32() => ServiceError::PermissionDenied,
        x if x == NvModStatus::InvalidArg.as_i32() => {
            ServiceError::InvalidArg(format!("{op}: invalid clipboard text or argument"))
        }
        x if x == NvModStatus::NotFound.as_i32() => ServiceError::NotFound,
        x if x == NvModStatus::Cancelled.as_i32() => ServiceError::Cancelled,
        x if x == NvModStatus::Codec.as_i32() => {
            ServiceError::Codec(format!("{op}: clipboard text encoding error"))
        }
        _ => ServiceError::IoError(format!("{op} failed (status {rc})")),
    }
}

#[cfg(any(target_os = "macos", target_os = "ios", target_os = "windows"))]
unsafe extern "C" fn collect_utf8_callback(ctx: *mut c_void, ptr: *const u8, len: usize) {
    if ctx.is_null() {
        return;
    }
    // SAFETY: `ctx` points to a local `Option<String>` owned by `read_text*`.
    let out = unsafe { &mut *(ctx as *mut Option<String>) };
    if len == 0 || ptr.is_null() {
        *out = Some(String::new());
    } else {
        // SAFETY: Core guarantees `(ptr, len)` is valid UTF-8 for the duration of the callback.
        let bytes = unsafe { core::slice::from_raw_parts(ptr, len) };
        *out = Some(String::from_utf8_lossy(bytes).into_owned());
    }
}

#[cfg(any(target_os = "macos", target_os = "ios"))]
mod platform {
    use core::ffi::c_void;

    use nativeview_abi::NvModStatus;
    use nativeview_host_services::ServiceError;

    use super::{collect_utf8_callback, map_c_core_status};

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
        #[cfg(test)]
        fn nv_clip_apple_rs_release_named(pb_name: *const u8, pb_name_len: usize);
    }

    pub(crate) fn read_text_named(pb_name: Option<&str>) -> Result<Option<String>, ServiceError> {
        let (name_ptr, name_len) = pb_name
            .filter(|s| !s.is_empty())
            .map_or((core::ptr::null(), 0), |s| (s.as_ptr(), s.len()));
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
        let (name_ptr, name_len) = pb_name
            .filter(|s| !s.is_empty())
            .map_or((core::ptr::null(), 0), |s| (s.as_ptr(), s.len()));
        let text_ptr = if text.is_empty() {
            core::ptr::null()
        } else {
            text.as_ptr()
        };
        // SAFETY: Both slices are valid UTF-8 for the duration of the FFI call.
        let rc = unsafe { nv_clip_apple_rs_write_text(name_ptr, name_len, text_ptr, text.len()) };
        if rc == STATUS_OK {
            Ok(())
        } else {
            Err(map_c_core_status(rc, "Apple clipboard write_text"))
        }
    }

    pub(crate) fn has_text_named(pb_name: Option<&str>) -> Result<bool, ServiceError> {
        let (name_ptr, name_len) = pb_name
            .filter(|s| !s.is_empty())
            .map_or((core::ptr::null(), 0), |s| (s.as_ptr(), s.len()));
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
        let (name_ptr, name_len) = pb_name
            .filter(|s| !s.is_empty())
            .map_or((core::ptr::null(), 0), |s| (s.as_ptr(), s.len()));
        // SAFETY: Name slice is valid for the duration of the call.
        let rc = unsafe { nv_clip_apple_rs_clear(name_ptr, name_len) };
        if rc == STATUS_OK {
            Ok(())
        } else {
            Err(map_c_core_status(rc, "Apple clipboard clear"))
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
}

#[cfg(target_os = "windows")]
mod platform {
    use core::ffi::c_void;

    use nativeview_abi::NvModStatus;
    use nativeview_host_services::ServiceError;

    use super::{collect_utf8_callback, map_c_core_status};

    const STATUS_OK: i32 = 0;
    const STATUS_OK_NONE: i32 = 1;

    const _: () = {
        assert!(STATUS_OK == NvModStatus::Ok.as_i32());
        assert!(STATUS_OK_NONE == NvModStatus::OkNone.as_i32());
    };

    type BytesCb = unsafe extern "C" fn(ctx: *mut c_void, ptr: *const u8, len: usize);

    unsafe extern "C" {
        fn nv_clip_win_rs_read_text(
            owner_hwnd: *mut c_void,
            on_bytes: BytesCb,
            ctx: *mut c_void,
        ) -> i32;
        fn nv_clip_win_rs_write_text(
            owner_hwnd: *mut c_void,
            text: *const u8,
            text_len: usize,
        ) -> i32;
        fn nv_clip_win_rs_has_text(owner_hwnd: *mut c_void, out_has: *mut u8) -> i32;
        fn nv_clip_win_rs_clear(owner_hwnd: *mut c_void) -> i32;
    }

    pub fn read_text() -> Result<Option<String>, ServiceError> {
        let mut out: Option<String> = None;
        // SAFETY: `out` stays alive for the synchronous callback invocation.
        let rc = unsafe {
            nv_clip_win_rs_read_text(
                core::ptr::null_mut(),
                collect_utf8_callback,
                (&raw mut out).cast::<c_void>(),
            )
        };
        match rc {
            STATUS_OK => Ok(out),
            STATUS_OK_NONE => Ok(None),
            _ => Err(map_c_core_status(rc, "Win32 clipboard read_text")),
        }
    }

    pub fn write_text(text: &str) -> Result<(), ServiceError> {
        let ptr = if text.is_empty() {
            core::ptr::null()
        } else {
            text.as_ptr()
        };
        // SAFETY: `text` is valid UTF-8 for the duration of the FFI call.
        let rc = unsafe { nv_clip_win_rs_write_text(core::ptr::null_mut(), ptr, text.len()) };
        if rc == STATUS_OK {
            Ok(())
        } else {
            Err(map_c_core_status(rc, "Win32 clipboard write_text"))
        }
    }

    pub fn has_text() -> Result<bool, ServiceError> {
        let mut has = 0u8;
        // SAFETY: `has` is a valid stack output pointer.
        let rc = unsafe { nv_clip_win_rs_has_text(core::ptr::null_mut(), &raw mut has) };
        if rc == STATUS_OK {
            Ok(has != 0)
        } else {
            Err(map_c_core_status(rc, "Win32 clipboard has_text"))
        }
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
}

#[cfg(not(any(target_os = "macos", target_os = "ios", target_os = "windows", target_os = "linux")))]
mod platform {
    use nativeview_host_services::ServiceError;

    pub fn read_text() -> Result<Option<String>, ServiceError> {
        Err(ServiceError::Unsupported)
    }

    pub fn write_text(_text: &str) -> Result<(), ServiceError> {
        Err(ServiceError::Unsupported)
    }

    pub fn has_text() -> Result<bool, ServiceError> {
        Err(ServiceError::Unsupported)
    }

    pub fn clear() -> Result<(), ServiceError> {
        Err(ServiceError::Unsupported)
    }
}

#[cfg(all(test, target_os = "macos"))]
mod apple_core_tests {
    use super::platform;
    use nativeview_host_services::ServiceError;

    struct NamedPasteboardGuard(String);

    impl Drop for NamedPasteboardGuard {
        fn drop(&mut self) {
            platform::release_named(&self.0);
        }
    }

    #[test]
    fn rust_apple_core_roundtrip_large_empty_nul_and_clear() {
        let name = format!("io.github.nativeview.test.clipboard.rs.{}", std::process::id());
        let _guard = NamedPasteboardGuard(name.clone());

        platform::clear_named(Some(&name)).unwrap();
        assert!(!platform::has_text_named(Some(&name)).unwrap());
        assert_eq!(platform::read_text_named(Some(&name)).unwrap(), None);

        let large = format!("{}-rust-apple-core-🚀-\u{FEFF}", "R".repeat(20_480));
        platform::write_text_named(Some(&name), &large).unwrap();
        assert!(platform::has_text_named(Some(&name)).unwrap());
        assert_eq!(
            platform::read_text_named(Some(&name)).unwrap().as_deref(),
            Some(large.as_str())
        );

        platform::write_text_named(Some(&name), "").unwrap();
        assert!(!platform::has_text_named(Some(&name)).unwrap());
        assert_eq!(
            platform::read_text_named(Some(&name)).unwrap().as_deref(),
            Some("")
        );

        assert!(matches!(
            platform::write_text_named(Some(&name), "abc\0def"),
            Err(ServiceError::InvalidArg(_))
        ));

        platform::clear_named(Some(&name)).unwrap();
        assert!(!platform::has_text_named(Some(&name)).unwrap());
        assert_eq!(platform::read_text_named(Some(&name)).unwrap(), None);
    }
}
