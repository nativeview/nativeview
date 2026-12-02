//! Native OS URL launcher & inbound deep-link backend backed by the canonical per-OS C/ObjC
//! cores (`NveLinkingAppleCore`, `nve_linking_win_core`, `nve_linking_linux_core`).

use std::fmt;
use std::sync::{Arc, Mutex};

use nve_abi::{NveDirectEventSink, SurfaceToken};
use nve_host_services::ServiceError;

use crate::{
    emit_linking_url_received, validate_linking_url, LinkingBackend, PendingUrlQueue,
    BROADCAST_SURFACE,
};

type WakeCallback = Arc<dyn Fn() + Send + Sync>;

struct NativeLinkingInner {
    pending: Mutex<PendingUrlQueue>,
    event_sink: Mutex<Option<NveDirectEventSink>>,
    wake_cb: Mutex<Option<WakeCallback>>,
}

impl NativeLinkingInner {
    fn deliver(&self, url: &str, is_launch: bool) -> Result<(), ServiceError> {
        {
            let mut q = self.pending.lock().unwrap_or_else(|e| e.into_inner());
            if is_launch {
                q.enqueue_launch(BROADCAST_SURFACE, url)?;
            } else {
                q.enqueue(BROADCAST_SURFACE, url)?;
            }
        }
        let sink = *self.event_sink.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(sink) = sink {
            let _ = emit_linking_url_received(sink, SurfaceToken::NULL);
        }
        let wake = self
            .wake_cb
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        if let Some(cb) = wake {
            cb();
        }
        Ok(())
    }
}

/// RAII guard for the explicit opt-in macOS `NSAppleEventManager` (`kAEGetURL`) inbound deep-link
/// hook (used strictly by standalone shells such as `skia-shell`). Uninstalls automatically on drop.
pub struct MacOsGetUrlHookGuard {
    #[cfg(target_os = "macos")]
    _inner: Option<platform::RawGetUrlHook>,
}

impl fmt::Debug for MacOsGetUrlHookGuard {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MacOsGetUrlHookGuard").finish()
    }
}

/// Native OS [`LinkingBackend`] backed by canonical Apple, Win32, and Linux C/ObjC cores plus an
/// in-process [`PendingUrlQueue`] and optional opt-in macOS `kAEGetURL` hook for `skia-shell`.
#[derive(Clone)]
pub struct NativeLinking {
    inner: Arc<NativeLinkingInner>,
}

impl fmt::Debug for NativeLinking {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NativeLinking").finish()
    }
}

impl Default for NativeLinking {
    fn default() -> Self {
        Self::new()
    }
}

impl NativeLinking {
    pub fn new() -> Self {
        Self {
            inner: Arc::new(NativeLinkingInner {
                pending: Mutex::new(PendingUrlQueue::default()),
                event_sink: Mutex::new(None),
                wake_cb: Mutex::new(None),
            }),
        }
    }

    pub fn with_event_sink(sink: NveDirectEventSink) -> Self {
        let this = Self::new();
        this.set_event_sink(Some(sink));
        this
    }

    pub fn set_event_sink(&self, sink: Option<NveDirectEventSink>) {
        *self
            .inner
            .event_sink
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = sink;
    }

    pub fn set_wake_callback(&self, wake: Option<WakeCallback>) {
        *self.inner.wake_cb.lock().unwrap_or_else(|e| e.into_inner()) = wake;
    }

    /// Validates and enqueues an inbound deep link before emitting `url_received` and waking.
    pub fn deliver_incoming_url(&self, url: &str) -> Result<(), ServiceError> {
        self.inner.deliver(url, false)
    }

    /// Idempotent launch-URL replay (no-op while an identical entry is still pending).
    pub fn deliver_launch_url(&self, url: &str) -> Result<(), ServiceError> {
        self.inner.deliver(url, true)
    }

    /// Installs the explicit opt-in macOS `kAEGetURL` Apple Event hook forwarding OS deep links
    /// directly into `self`. No-op on non-macOS platforms; uninstalls when the returned guard drops.
    pub fn install_macos_get_url_guard(linking: &Arc<Self>) -> MacOsGetUrlHookGuard {
        #[cfg(target_os = "macos")]
        {
            MacOsGetUrlHookGuard {
                _inner: platform::install_get_url_hook(Arc::downgrade(&linking.inner)),
            }
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = linking;
            MacOsGetUrlHookGuard {}
        }
    }
}

impl LinkingBackend for NativeLinking {
    fn open_url(&self, url: &str) -> Result<(), ServiceError> {
        platform::open_url(validate_linking_url(url)?)
    }

    fn can_open_url(&self, url: &str) -> Result<bool, ServiceError> {
        platform::can_open_url(validate_linking_url(url)?)
    }

    fn take_pending_url(&self) -> Result<Option<String>, ServiceError> {
        Ok(self
            .inner
            .pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take(BROADCAST_SURFACE))
    }

    fn take_pending_url_for_surface(
        &self,
        surface: SurfaceToken,
    ) -> Result<Option<String>, ServiceError> {
        Ok(self
            .inner
            .pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take(surface.canonicalize().surface_id.raw()))
    }

    fn on_surface_teardown(&self, surface: SurfaceToken) {
        self.inner
            .pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .discard_surface(surface.canonicalize().surface_id.raw());
    }
}

#[cfg(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "windows",
    all(target_os = "linux", nve_linux_gio)
))]
fn map_status(code: i32, op: &str) -> ServiceError {
    match code {
        -2 => ServiceError::Unsupported,
        -3 => ServiceError::PermissionDenied,
        -4 => ServiceError::InvalidArg(format!("{op} rejected invalid URL")),
        -7 => ServiceError::IoError(format!("{op} failed")),
        other => ServiceError::IoError(format!("{op} failed with status {other}")),
    }
}

#[cfg(any(target_os = "macos", target_os = "ios"))]
mod platform {
    use nve_host_services::ServiceError;

    #[cfg(target_os = "macos")]
    use std::ffi::c_void;
    #[cfg(target_os = "macos")]
    use std::sync::Weak;

    #[cfg(target_os = "macos")]
    use super::NativeLinkingInner;
    use super::map_status;

    #[cfg(target_os = "macos")]
    #[repr(C)]
    pub struct NveLinkingAppleUrlHook {
        _private: [u8; 0],
    }

    #[cfg(target_os = "macos")]
    type UrlCallback = unsafe extern "C" fn(ctx: *mut c_void, ptr: *const u8, len: usize);

    unsafe extern "C" {
        fn nve_linking_apple_rs_open_url(url: *const u8, url_len: usize) -> i32;
        fn nve_linking_apple_rs_can_open_url(
            url: *const u8,
            url_len: usize,
            out_can: *mut u8,
        ) -> i32;
        #[cfg(target_os = "macos")]
        fn nve_linking_apple_rs_install_get_url_hook(
            on_url: UrlCallback,
            ctx: *mut c_void,
        ) -> *mut NveLinkingAppleUrlHook;
        #[cfg(target_os = "macos")]
        fn nve_linking_apple_rs_uninstall_get_url_hook(hook: *mut NveLinkingAppleUrlHook);
    }

    pub fn open_url(url: &str) -> Result<(), ServiceError> {
        // SAFETY: `url.as_ptr()` is valid for `url.len()` bytes for the duration of the FFI call.
        let rc = unsafe { nve_linking_apple_rs_open_url(url.as_ptr(), url.len()) };
        if rc == 0 {
            Ok(())
        } else {
            Err(map_status(rc, "Apple linking open_url"))
        }
    }

    pub fn can_open_url(url: &str) -> Result<bool, ServiceError> {
        let mut can: u8 = 0;
        // SAFETY: `url` bytes and `&mut can` are valid for the duration of the FFI call.
        let rc = unsafe { nve_linking_apple_rs_can_open_url(url.as_ptr(), url.len(), &mut can) };
        if rc == 0 {
            Ok(can != 0)
        } else {
            Err(map_status(rc, "Apple linking can_open_url"))
        }
    }

    #[cfg(target_os = "macos")]
    pub struct RawGetUrlHook {
        hook: *mut NveLinkingAppleUrlHook,
        ctx: *mut Weak<NativeLinkingInner>,
    }

    // SAFETY: `NveLinkingAppleUrlHook` synchronizes handler access internally with a mutex and
    // `Weak<NativeLinkingInner>` is `Send + Sync`.
    #[cfg(target_os = "macos")]
    unsafe impl Send for RawGetUrlHook {}
    // SAFETY: `RawGetUrlHook` is immutable after construction and only mutates `hook`/`ctx` in `Drop`.
    #[cfg(target_os = "macos")]
    unsafe impl Sync for RawGetUrlHook {}

    #[cfg(target_os = "macos")]
    impl Drop for RawGetUrlHook {
        fn drop(&mut self) {
            // SAFETY: uninstall detaches the ObjC handler before freeing the heap-allocated `Weak`.
            unsafe {
                nve_linking_apple_rs_uninstall_get_url_hook(self.hook);
                if !self.ctx.is_null() {
                    drop(Box::from_raw(self.ctx));
                    self.ctx = std::ptr::null_mut();
                }
            }
        }
    }

    #[cfg(target_os = "macos")]
    unsafe extern "C" fn on_apple_get_url(ctx: *mut c_void, ptr: *const u8, len: usize) {
        if ctx.is_null() || ptr.is_null() || len == 0 {
            return;
        }
        // SAFETY: `ctx` is a valid `Weak<NativeLinkingInner>` alive until uninstall completes.
        let weak = unsafe { &*(ctx as *const Weak<NativeLinkingInner>) };
        // SAFETY: `ptr..ptr+len` is a valid byte slice from `NSData` for this synchronous callback.
        let bytes = unsafe { std::slice::from_raw_parts(ptr, len) };
        if let (Some(inner), Ok(url)) = (weak.upgrade(), std::str::from_utf8(bytes)) {
            let _ = inner.deliver(url, false);
        }
    }

    #[cfg(target_os = "macos")]
    pub fn install_get_url_hook(weak: Weak<NativeLinkingInner>) -> Option<RawGetUrlHook> {
        let ctx = Box::into_raw(Box::new(weak));
        // SAFETY: `ctx` remains valid until `RawGetUrlHook::drop` uninstalls the hook first.
        let hook = unsafe { nve_linking_apple_rs_install_get_url_hook(on_apple_get_url, ctx.cast()) };
        if hook.is_null() {
            // SAFETY: install failed so no handler holds `ctx`.
            unsafe { drop(Box::from_raw(ctx)) };
            return None;
        }
        Some(RawGetUrlHook { hook, ctx })
    }
}

#[cfg(target_os = "windows")]
mod platform {
    use nve_host_services::ServiceError;

    use super::map_status;

    unsafe extern "C" {
        fn nve_linking_win_rs_open_url(
            owner_hwnd: *mut std::ffi::c_void,
            url: *const u8,
            url_len: usize,
            out_shell_rc: *mut isize,
        ) -> i32;
        fn nve_linking_win_rs_can_open_url(
            url: *const u8,
            url_len: usize,
            out_can: *mut u8,
        ) -> i32;
    }

    pub fn open_url(url: &str) -> Result<(), ServiceError> {
        let mut shell_rc: isize = 0;
        // SAFETY: `url` bytes and `&mut shell_rc` are valid for the duration of the FFI call.
        let rc = unsafe {
            nve_linking_win_rs_open_url(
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
        let rc = unsafe { nve_linking_win_rs_can_open_url(url.as_ptr(), url.len(), &mut can) };
        if rc == 0 {
            Ok(can != 0)
        } else {
            Err(map_status(rc, "Win32 linking can_open_url"))
        }
    }
}

#[cfg(all(target_os = "linux", nve_linux_gio))]
mod platform {
    use nve_host_services::ServiceError;

    use super::map_status;

    unsafe extern "C" {
        fn nve_linking_linux_rs_open_url(url: *const u8, url_len: usize) -> i32;
        fn nve_linking_linux_rs_can_open_url(
            url: *const u8,
            url_len: usize,
            out_can: *mut u8,
        ) -> i32;
    }

    pub fn open_url(url: &str) -> Result<(), ServiceError> {
        // SAFETY: `url` bytes are valid for the duration of the FFI call.
        let rc = unsafe { nve_linking_linux_rs_open_url(url.as_ptr(), url.len()) };
        if rc == 0 {
            Ok(())
        } else {
            Err(map_status(rc, "Linux linking open_url"))
        }
    }

    pub fn can_open_url(url: &str) -> Result<bool, ServiceError> {
        let mut can: u8 = 0;
        // SAFETY: `url` bytes and `&mut can` are valid for the duration of the FFI call.
        let rc = unsafe { nve_linking_linux_rs_can_open_url(url.as_ptr(), url.len(), &mut can) };
        if rc == 0 {
            Ok(can != 0)
        } else {
            Err(map_status(rc, "Linux linking can_open_url"))
        }
    }
}

#[cfg(all(
    not(any(target_os = "macos", target_os = "ios", target_os = "windows")),
    not(target_arch = "wasm32"),
    not(all(target_os = "linux", nve_linux_gio))
))]
mod platform {
    use std::process::Command;

    use nve_host_services::ServiceError;

    fn has_xdg_open() -> bool {
        let Some(paths) = std::env::var_os("PATH") else {
            return false;
        };
        std::env::split_paths(&paths).any(|dir| dir.join("xdg-open").is_file())
    }

    pub fn open_url(url: &str) -> Result<(), ServiceError> {
        if !has_xdg_open() {
            return Err(ServiceError::Unsupported);
        }
        let status = Command::new("xdg-open")
            .arg(url)
            .status()
            .map_err(|e| ServiceError::IoError(e.to_string()))?;
        if status.success() {
            Ok(())
        } else {
            Err(ServiceError::IoError(format!(
                "xdg-open exited with {status}"
            )))
        }
    }

    pub fn can_open_url(_url: &str) -> Result<bool, ServiceError> {
        Ok(has_xdg_open())
    }
}

#[cfg(target_arch = "wasm32")]
mod platform {
    use nve_host_services::ServiceError;

    pub fn open_url(_url: &str) -> Result<(), ServiceError> {
        Err(ServiceError::Unsupported)
    }

    pub fn can_open_url(_url: &str) -> Result<bool, ServiceError> {
        Ok(false)
    }
}
