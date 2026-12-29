//! Native OS URL launcher & inbound deep-link backend backed by the canonical per-OS C/ObjC
//! cores (`NativeViewLinkingAppleCore`, `nv_linking_win_core`, `nv_linking_linux_core`).

use std::fmt;
use std::sync::{Arc, Mutex};

use nativeview_abi::{NvDirectEventSink, NvModStatus, SurfaceToken};
use nativeview_host_services::ServiceError;

use crate::{
    emit_linking_url_received, validate_linking_url, AppClipOverlayPosition, LinkingBackend,
    PendingUrlQueue, BROADCAST_SURFACE,
};

type WakeCallback = Arc<dyn Fn() + Send + Sync>;

struct NativeLinkingInner {
    pending: Mutex<PendingUrlQueue>,
    event_sink: Mutex<Option<NvDirectEventSink>>,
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

/// RAII guard for the opt-in OS inbound deep-link hook (`kAEGetURL` on macOS, POSIX `AF_UNIX`
/// single-instance listener on Linux, Win32 `WM_COPYDATA` `HWND_MESSAGE` listener on Windows),
/// used by standalone shells such as `skia-shell`. Uninstalls automatically on drop.
pub struct OsDeepLinkHookGuard {
    #[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
    _inner: Option<platform::RawInboundHook>,
}

impl fmt::Debug for OsDeepLinkHookGuard {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OsDeepLinkHookGuard").finish()
    }
}

/// Native OS [`LinkingBackend`] backed by canonical Apple, Win32, and Linux C/ObjC cores plus an
/// in-process [`PendingUrlQueue`] and opt-in inbound OS deep-link hooks for standalone shells.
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
    /// Creates a native OS linking backend with an empty pending deep-link queue.
    pub fn new() -> Self {
        Self {
            inner: Arc::new(NativeLinkingInner {
                pending: Mutex::new(PendingUrlQueue::default()),
                event_sink: Mutex::new(None),
                wake_cb: Mutex::new(None),
            }),
        }
    }

    /// Creates a native OS linking backend pre-bound to `sink` for `url_received` push events.
    pub fn with_event_sink(sink: NvDirectEventSink) -> Self {
        let this = Self::new();
        this.set_event_sink(Some(sink));
        this
    }

    /// Binds or clears the Direct-FFI push event sink notified when inbound URLs arrive.
    pub fn set_event_sink(&self, sink: Option<NvDirectEventSink>) {
        *self.inner.event_sink.lock().unwrap_or_else(|e| e.into_inner()) = sink;
    }

    /// Registers or clears a host event-loop wake callback invoked after inbound URL delivery.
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

    /// Validates a single CLI/IPC argument as a deep-link URI, excluding flags (`-...`) and
    /// single-letter Windows drive prefixes (`C:\...`, `D:/...`).
    pub fn parse_deep_link_uri(raw: &str) -> Option<&str> {
        let s = raw.trim();
        if s.is_empty() || s.starts_with('-') {
            return None;
        }
        let valid = validate_linking_url(s).ok()?;
        let colon = valid.find(':')?;
        (colon >= 2).then_some(valid)
    }

    /// Formats a sanitized app-scoped IPC channel identifier (for Linux `AF_UNIX` runtime dir
    /// sockets and Win32 `HWND_MESSAGE` window titles) so distinct apps never collide.
    pub fn scoped_ipc_channel(app_id: &str) -> String {
        let mut out = String::from("nv-linking-");
        let mut count = 0usize;
        for b in app_id.bytes() {
            if count >= 48 {
                break;
            }
            let c = if b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-') {
                b.to_ascii_lowercase() as char
            } else {
                '_'
            };
            out.push(c);
            count += 1;
        }
        if count == 0 {
            out.push_str("default");
        }
        out
    }

    /// Delivers explicit pre-parsed launch URIs into `self`. Returns delivered count.
    pub fn deliver_launch_urls<I, S>(&self, urls: I) -> usize
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let mut delivered = 0usize;
        for url in urls {
            if self.deliver_launch_url(url.as_ref()).is_ok() {
                delivered += 1;
            }
        }
        delivered
    }

    /// Installs the opt-in OS inbound deep-link hook (`kAEGetURL` on macOS, POSIX `AF_UNIX`
    /// listener on Linux, Win32 `WM_COPYDATA` `HWND_MESSAGE` window on Windows). Uninstalls on drop.
    pub fn install_os_deep_link_guard(linking: &Arc<Self>) -> OsDeepLinkHookGuard {
        Self::install_os_deep_link_guard_with_channel(linking, None)
    }

    /// Same as [`Self::install_os_deep_link_guard`] with an explicit IPC channel override (socket
    /// path or app channel on Linux, `HWND_MESSAGE` channel name on Windows; ignored on macOS).
    pub fn install_os_deep_link_guard_with_channel(
        linking: &Arc<Self>,
        channel: Option<&str>,
    ) -> OsDeepLinkHookGuard {
        #[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
        {
            OsDeepLinkHookGuard {
                _inner: platform::install_inbound_hook(Arc::downgrade(&linking.inner), channel),
            }
        }
        #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
        {
            let _ = (linking, channel);
            OsDeepLinkHookGuard {}
        }
    }

    /// Attempts to forward `url` to an already-running single-instance listener on `channel` (or
    /// the platform default). Returns `Ok(true)` if delivered, `Ok(false)` if no listener exists
    /// or forwarding is not applicable on this OS.
    pub fn try_forward_url_to_running_instance(
        channel: Option<&str>,
        url: &str,
    ) -> Result<bool, ServiceError> {
        let valid = validate_linking_url(url)?;
        platform::forward_url(channel, valid)
    }

    /// Forwards every URI in `urls` to a running instance on `channel`, returning `true` iff
    /// `urls` is non-empty and every URI was accepted by an existing instance.
    pub fn try_forward_all_to_running_instance<I, S>(channel: Option<&str>, urls: I) -> bool
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let mut any = false;
        for u in urls {
            any = true;
            if !Self::try_forward_url_to_running_instance(channel, u.as_ref()).unwrap_or(false) {
                return false;
            }
        }
        any
    }
}

impl LinkingBackend for NativeLinking {
    fn open_url(&self, url: &str) -> Result<(), NvModStatus> {
        platform::open_url(url).map_err(NvModStatus::from)
    }

    fn can_open_url(&self, url: &str) -> Result<bool, NvModStatus> {
        platform::can_open_url(url).map_err(NvModStatus::from)
    }

    fn take_pending_url(&self) -> Result<Option<String>, NvModStatus> {
        Ok(self
            .inner
            .pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take(BROADCAST_SURFACE))
    }

    fn is_app_clip(&self) -> Result<bool, NvModStatus> {
        platform::is_app_clip().map_err(NvModStatus::from)
    }

    fn present_app_clip_overlay(&self, position: AppClipOverlayPosition) -> Result<(), NvModStatus> {
        platform::present_app_clip_overlay(position).map_err(NvModStatus::from)
    }

    fn dismiss_app_clip_overlay(&self) -> Result<(), NvModStatus> {
        platform::dismiss_app_clip_overlay().map_err(NvModStatus::from)
    }
}

#[cfg(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "windows",
    target_os = "linux"
))]
fn map_status(code: i32, op: &str) -> ServiceError {
    match code {
        -2 => ServiceError::Unsupported,
        -3 => ServiceError::PermissionDenied,
        -4 => ServiceError::InvalidArg(format!("{op} rejected invalid URL")),
        -5 => ServiceError::NotFound,
        -7 => ServiceError::IoError(format!("{op} failed")),
        other => ServiceError::IoError(format!("{op} failed with status {other}")),
    }
}

#[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
type UrlCallback = unsafe extern "C" fn(ctx: *mut std::ffi::c_void, ptr: *const u8, len: usize);

#[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
unsafe extern "C" fn on_inbound_url(ctx: *mut std::ffi::c_void, ptr: *const u8, len: usize) {
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if ctx.is_null() || ptr.is_null() || len == 0 {
            return;
        }
        // SAFETY: `ctx` is a valid `Weak<NativeLinkingInner>` alive until uninstall completes.
        let weak = unsafe { &*(ctx as *const std::sync::Weak<NativeLinkingInner>) };
        // SAFETY: `ptr..ptr+len` is a valid byte slice for the duration of this synchronous callback.
        let bytes = unsafe { std::slice::from_raw_parts(ptr, len) };
        if let (Some(inner), Ok(url)) = (weak.upgrade(), std::str::from_utf8(bytes)) {
            let _ = inner.deliver(url, false);
        }
    }));
}

#[cfg(any(target_os = "linux", target_os = "windows"))]
fn channel_to_cstr(channel: Option<&str>) -> Option<std::ffi::CString> {
    channel
        .filter(|s| !s.is_empty())
        .and_then(|s| std::ffi::CString::new(s).ok())
}

#[cfg(any(target_os = "linux", target_os = "windows"))]
pub(super) struct CInboundHook<H> {
    hook: *mut H,
    ctx: *mut std::sync::Weak<NativeLinkingInner>,
    uninstall: unsafe extern "C" fn(*mut H),
}

#[cfg(any(target_os = "linux", target_os = "windows"))]
// SAFETY: OS inbound hook owns its listener thread and `uninstall` joins it before freeing `ctx`.
unsafe impl<H> Send for CInboundHook<H> {}

#[cfg(any(target_os = "linux", target_os = "windows"))]
// SAFETY: `CInboundHook` is immutable after construction and only mutates `hook`/`ctx` in `Drop`.
unsafe impl<H> Sync for CInboundHook<H> {}

#[cfg(any(target_os = "linux", target_os = "windows"))]
impl<H> Drop for CInboundHook<H> {
    fn drop(&mut self) {
        // SAFETY: `uninstall` wakes and joins the listener thread before freeing `ctx`.
        unsafe {
            (self.uninstall)(self.hook);
            if !self.ctx.is_null() {
                drop(Box::from_raw(self.ctx));
                self.ctx = std::ptr::null_mut();
            }
        }
    }
}

#[cfg(any(target_os = "linux", target_os = "windows"))]
pub(super) fn install_c_inbound_hook<H>(
    weak: std::sync::Weak<NativeLinkingInner>,
    channel: Option<&str>,
    install: unsafe extern "C" fn(
        *const std::ffi::c_char,
        UrlCallback,
        *mut std::ffi::c_void,
    ) -> *mut H,
    uninstall: unsafe extern "C" fn(*mut H),
) -> Option<CInboundHook<H>> {
    let c_ch = channel_to_cstr(channel);
    let ch_ptr = c_ch.as_ref().map_or(std::ptr::null(), |c| c.as_ptr());
    let ctx = Box::into_raw(Box::new(weak));
    // SAFETY: `ctx` remains valid until `CInboundHook::drop` joins the listener thread.
    let hook = unsafe { install(ch_ptr, on_inbound_url, ctx.cast()) };
    if hook.is_null() {
        // SAFETY: install failed so no listener holds `ctx`.
        unsafe { drop(Box::from_raw(ctx)) };
        return None;
    }
    Some(CInboundHook {
        hook,
        ctx,
        uninstall,
    })
}

#[cfg(any(target_os = "macos", target_os = "ios"))]
#[path = "apple.rs"]
mod platform;

#[cfg(target_os = "windows")]
#[path = "windows.rs"]
mod platform;

#[cfg(target_os = "linux")]
#[path = "linux.rs"]
mod platform;

#[cfg(not(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "windows",
    target_os = "linux"
)))]
mod platform {
    use nativeview_host_services::ServiceError;
    use crate::AppClipOverlayPosition;

    pub fn open_url(_url: &str) -> Result<(), ServiceError> {
        Err(ServiceError::Unsupported)
    }

    pub fn can_open_url(_url: &str) -> Result<bool, ServiceError> {
        Ok(false)
    }

    pub fn forward_url(_channel: Option<&str>, _url: &str) -> Result<bool, ServiceError> {
        Ok(false)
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
}
