//! Native OS clipboard backends delegating to:
//! - Apple (macOS `NSPasteboard` / iOS `UIPasteboard`): canonical `core.m`
//! - Windows (`CF_UNICODETEXT`, `HTML Format`, `Rich Text Format`): canonical hardened `core.c`
//! - Linux: native Wayland (`wl_data_device_manager`) + X11 (`x11rb` ICCCM/`INCR`)
//! - Other targets (WASM/Android native crate): honest [`ServiceError::Unsupported`].

use core::ffi::c_void;
use std::sync::Arc;

use nativeview_abi::NvModStatus;
use nativeview_host_services::ServiceError;

use crate::{ClipboardAsyncBackend, ClipboardBackend, ClipboardFormat, RichClipboardPayload};

#[cfg(any(target_os = "macos", target_os = "ios"))]
use crate::apple as platform;
#[cfg(target_os = "windows")]
use crate::windows as platform;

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

    fn os_read_rich(&self) -> Result<Option<RichClipboardPayload>, ServiceError> {
        #[cfg(target_os = "linux")]
        {
            self.linux.read_rich()
        }
        #[cfg(not(target_os = "linux"))]
        {
            platform::read_rich()
        }
    }

    fn os_write_rich(&self, payload: RichClipboardPayload) -> Result<(), ServiceError> {
        #[cfg(target_os = "linux")]
        {
            self.linux.write_rich(payload)
        }
        #[cfg(not(target_os = "linux"))]
        {
            platform::write_rich(payload)
        }
    }

    fn os_has_format(&self, format: ClipboardFormat) -> Result<bool, ServiceError> {
        #[cfg(target_os = "linux")]
        {
            self.linux.has_format(format)
        }
        #[cfg(not(target_os = "linux"))]
        {
            platform::has_format(format)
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

    fn read_rich(&self) -> Result<Option<RichClipboardPayload>, NvModStatus> {
        self.os_read_rich().map_err(NvModStatus::from)
    }

    fn write_rich(&self, payload: RichClipboardPayload) -> Result<(), NvModStatus> {
        self.os_write_rich(payload).map_err(NvModStatus::from)
    }

    fn has_format(&self, format: ClipboardFormat) -> Result<bool, NvModStatus> {
        self.os_has_format(format).map_err(NvModStatus::from)
    }
}

impl ClipboardAsyncBackend for NativeClipboard {}

#[cfg(any(target_os = "macos", target_os = "ios", target_os = "windows"))]
pub(crate) fn map_c_core_status(rc: i32, op: &str) -> ServiceError {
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
pub(crate) unsafe extern "C" fn collect_utf8_callback(ctx: *mut c_void, ptr: *const u8, len: usize) {
    if ctx.is_null() {
        return;
    }
    // SAFETY: `ctx` points to a local `Option<String>` owned by `read_*`.
    let out = unsafe { &mut *(ctx as *mut Option<String>) };
    if len == 0 || ptr.is_null() {
        *out = Some(String::new());
    } else {
        // SAFETY: Core guarantees `(ptr, len)` is valid UTF-8 for the duration of the callback.
        let bytes = unsafe { core::slice::from_raw_parts(ptr, len) };
        *out = Some(String::from_utf8_lossy(bytes).into_owned());
    }
}

#[cfg(not(any(target_os = "macos", target_os = "ios", target_os = "windows", target_os = "linux")))]
mod platform {
    use nativeview_host_services::ServiceError;

    use crate::{ClipboardFormat, RichClipboardPayload};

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
    pub fn read_rich() -> Result<Option<RichClipboardPayload>, ServiceError> {
        Err(ServiceError::Unsupported)
    }
    pub fn write_rich(_payload: RichClipboardPayload) -> Result<(), ServiceError> {
        Err(ServiceError::Unsupported)
    }
    pub fn has_format(_format: ClipboardFormat) -> Result<bool, ServiceError> {
        Err(ServiceError::Unsupported)
    }
}

#[cfg(all(test, target_os = "macos"))]
mod apple_core_tests {
    use super::platform;
    use crate::{ClipboardFormat, RichClipboardPayload};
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

    #[test]
    fn rust_apple_core_rich_multiformat_roundtrip() {
        let name = format!("io.github.nativeview.test.clipboard.rich.{}", std::process::id());
        let _guard = NamedPasteboardGuard(name.clone());

        platform::clear_named(Some(&name)).unwrap();
        assert!(!platform::has_format_named(Some(&name), ClipboardFormat::PlainText).unwrap());
        assert!(!platform::has_format_named(Some(&name), ClipboardFormat::Html).unwrap());
        assert!(!platform::has_format_named(Some(&name), ClipboardFormat::Rtf).unwrap());
        assert_eq!(platform::read_rich_named(Some(&name)).unwrap(), None);

        let rich = RichClipboardPayload {
            plain_text: Some("Hello café 🚀".to_owned()),
            html: Some("<b>Hello caf\u{e9} 🚀</b>".to_owned()),
            rtf: Some(r"{\rtf1\ansi Hello}".to_owned()),
        };
        platform::write_rich_named(Some(&name), &rich).unwrap();
        assert!(platform::has_format_named(Some(&name), ClipboardFormat::PlainText).unwrap());
        assert!(platform::has_format_named(Some(&name), ClipboardFormat::Html).unwrap());
        assert!(platform::has_format_named(Some(&name), ClipboardFormat::Rtf).unwrap());
        assert_eq!(platform::read_rich_named(Some(&name)).unwrap(), Some(rich));
        assert_eq!(
            platform::read_text_named(Some(&name)).unwrap().as_deref(),
            Some("Hello café 🚀")
        );

        // Partial representation (HTML only).
        let html_only = RichClipboardPayload {
            plain_text: None,
            html: Some("<em>only html</em>".to_owned()),
            rtf: None,
        };
        platform::write_rich_named(Some(&name), &html_only).unwrap();
        assert!(!platform::has_format_named(Some(&name), ClipboardFormat::PlainText).unwrap());
        assert!(platform::has_format_named(Some(&name), ClipboardFormat::Html).unwrap());
        assert!(!platform::has_format_named(Some(&name), ClipboardFormat::Rtf).unwrap());
        assert_eq!(platform::read_rich_named(Some(&name)).unwrap(), Some(html_only));

        // Empty payload rejected.
        let empty = RichClipboardPayload { plain_text: None, html: None, rtf: None };
        assert!(matches!(
            platform::write_rich_named(Some(&name), &empty),
            Err(ServiceError::InvalidArg(_))
        ));

        platform::clear_named(Some(&name)).unwrap();
        assert_eq!(platform::read_rich_named(Some(&name)).unwrap(), None);
    }
}
