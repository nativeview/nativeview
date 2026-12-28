//! Native OS web-auth backend wrapping the canonical Apple (`ASWebAuthenticationSession`),
//! Linux (RFC 8252 ephemeral TCP loopback + GIO/xdg-open), and Windows (RFC 8252 Winsock2 loopback
//! + ShellExecuteW) cores.

use std::fmt;

use nativeview_abi::NvModStatus;

use crate::contract::validate_web_auth_request_if_unchecked;
use crate::spec::{
    WebAuthAsyncBackend, WebAuthBackend, WebAuthOutcome, WebAuthRequest, WebAuthResult,
};

#[cfg(any(target_os = "macos", target_os = "ios"))]
mod apple;
#[cfg(any(target_os = "macos", target_os = "ios"))]
use apple as platform;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
use linux as platform;

#[cfg(target_os = "windows")]
mod windows;
#[cfg(target_os = "windows")]
use windows as platform;

#[cfg(not(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "linux",
    target_os = "windows"
)))]
mod platform {
    use nativeview_abi::NvModStatus;
    use crate::spec::{WebAuthRequest, WebAuthResult};
    pub struct OsHost;
    impl OsHost {
        pub fn new() -> Self { Self }
        pub fn can_authenticate(&self) -> Result<bool, NvModStatus> { Ok(false) }
        pub fn authenticate(
            &self,
            _req: &WebAuthRequest,
            on_done: Box<dyn FnOnce(Result<WebAuthResult, NvModStatus>) + Send>,
        ) -> Option<u64> {
            on_done(Err(NvModStatus::Unsupported));
            None
        }
        pub fn cancel_request(&self, _request_id: u64) {}
    }
}

/// Native OS [`WebAuthBackend`] + [`WebAuthAsyncBackend`] backed by canonical Apple, Linux, and
/// Windows OS cores.
pub struct NativeWebAuth {
    os_host: platform::OsHost,
}

impl fmt::Debug for NativeWebAuth {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NativeWebAuth").finish()
    }
}

impl Default for NativeWebAuth {
    fn default() -> Self {
        Self::new()
    }
}

impl NativeWebAuth {
    /// Creates a native OS web-auth backend.
    #[must_use]
    pub fn new() -> Self {
        Self { os_host: platform::OsHost::new() }
    }
}

impl WebAuthBackend for NativeWebAuth {
    fn can_authenticate(&self) -> Result<bool, NvModStatus> {
        #[cfg(any(
            target_os = "macos",
            target_os = "ios",
            target_os = "linux",
            target_os = "windows"
        ))]
        {
            self.os_host.can_authenticate()
        }
        #[cfg(not(any(
            target_os = "macos",
            target_os = "ios",
            target_os = "linux",
            target_os = "windows"
        )))]
        {
            Ok(false)
        }
    }

    fn cancel_session(&self) -> Result<(), NvModStatus> {
        #[cfg(any(
            target_os = "macos",
            target_os = "ios",
            target_os = "linux",
            target_os = "windows"
        ))]
        {
            self.os_host.cancel_session()
        }
        #[cfg(not(any(
            target_os = "macos",
            target_os = "ios",
            target_os = "linux",
            target_os = "windows"
        )))]
        {
            Ok(())
        }
    }
}

impl WebAuthAsyncBackend for NativeWebAuth {
    fn authenticate(
        &self,
        request: WebAuthRequest,
        on_done: Box<dyn FnOnce(Result<WebAuthResult, NvModStatus>) + Send>,
    ) -> Option<u64> {
        if let Err(status) = validate_web_auth_request_if_unchecked(&request) {
            on_done(Err(status));
            return None;
        }
        #[cfg(any(
            target_os = "macos",
            target_os = "ios",
            target_os = "linux",
            target_os = "windows"
        ))]
        {
            self.os_host.authenticate(&request, on_done)
        }
        #[cfg(not(any(
            target_os = "macos",
            target_os = "ios",
            target_os = "linux",
            target_os = "windows"
        )))]
        {
            on_done(Err(NvModStatus::Unsupported));
            None
        }
    }

    fn cancel(&self, request_id: u64) {
        self.os_host.cancel_request(request_id);
    }
}

#[cfg(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "linux",
    target_os = "windows"
))]
pub(super) type AuthCallback = Box<dyn FnOnce(Result<WebAuthResult, NvModStatus>) + Send>;
#[cfg(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "linux",
    target_os = "windows"
))]
pub(super) type PendingAuthSlot =
    std::sync::Mutex<Option<(u64, std::sync::Arc<std::sync::atomic::AtomicBool>)>>;

#[cfg(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "linux",
    target_os = "windows"
))]
pub(super) struct AuthRequestState {
    pub(super) request_id: u64,
    pub(super) cancelled: std::sync::Arc<std::sync::atomic::AtomicBool>,
    pub(super) pending: std::sync::Weak<PendingAuthSlot>,
    pub(super) on_done: AuthCallback,
}

#[cfg(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "linux",
    target_os = "windows"
))]
pub(super) unsafe extern "C" fn on_auth_done(
    ctx: *mut core::ffi::c_void,
    status: i32,
    outcome: u8,
    cb_url: *const u8,
    cb_url_len: usize,
) {
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if ctx.is_null() {
            return;
        }
        // SAFETY: `ctx` was boxed via `Box::into_raw(Box::new(AuthRequestState))` and fires once.
        let state: Box<AuthRequestState> = unsafe { Box::from_raw(ctx.cast()) };
        if let Some(pending) = state.pending.upgrade() {
            let mut slot = nativeview_abi::lock_unpoison(&pending);
            if slot.as_ref().is_some_and(|(id, _)| *id == state.request_id) {
                *slot = None;
            }
        }
        if state.cancelled.load(std::sync::atomic::Ordering::Acquire) {
            return;
        }
        (state.on_done)(decode_callback_result(status, outcome, cb_url, cb_url_len));
    }));
}

#[cfg(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "linux",
    target_os = "windows"
))]
pub(super) fn cancel_pending_request(
    pending: &PendingAuthSlot,
    request_id: u64,
    cancel_os: impl FnOnce(),
) {
    let should_cancel = {
        let mut slot = nativeview_abi::lock_unpoison(pending);
        if let Some((id, flag)) = slot.as_ref()
            && *id == request_id
        {
            flag.store(true, std::sync::atomic::Ordering::Release);
            *slot = None;
            true
        } else {
            false
        }
    };
    if should_cancel {
        cancel_os();
    }
}

#[cfg(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "linux",
    target_os = "windows"
))]
pub(crate) fn decode_callback_result(
    status: i32,
    outcome: u8,
    cb_url: *const u8,
    cb_url_len: usize,
) -> Result<WebAuthResult, NvModStatus> {
    if status != 0 {
        return Err(NvModStatus::from_i32(status));
    }
    let mapped_outcome = WebAuthOutcome::from_repr(outcome).unwrap_or(WebAuthOutcome::Cancelled);
    let callback_url = if mapped_outcome == WebAuthOutcome::Completed
        && !cb_url.is_null()
        && cb_url_len > 0
    {
        // SAFETY: `cb_url..cb_url+cb_url_len` is valid for the synchronous C callback.
        let slice = unsafe { std::slice::from_raw_parts(cb_url, cb_url_len) };
        let s = std::str::from_utf8(slice).map_err(|_| NvModStatus::Codec)?;
        Some(s.to_owned())
    } else {
        None
    };
    Ok(WebAuthResult {
        outcome: mapped_outcome,
        callback_url,
    })
}
