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
pub(super) type AuthDoneRawCb = unsafe extern "C" fn(
    ctx: *mut core::ffi::c_void,
    status: i32,
    outcome: u8,
    callback_url: *const u8,
    callback_url_len: usize,
);

#[cfg(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "linux",
    target_os = "windows"
))]
pub(super) trait PlatformAuthOps {
    type RawHost;
    unsafe fn create() -> *mut Self::RawHost;
    unsafe fn destroy(host: *mut Self::RawHost);
    unsafe fn can_authenticate(host: *mut Self::RawHost) -> u8;
    #[allow(clippy::too_many_arguments)]
    unsafe fn authenticate(
        host: *mut Self::RawHost,
        url: *const u8,
        url_len: usize,
        callback_scheme: *const u8,
        callback_scheme_len: usize,
        ephemeral_session: u8,
        on_done: AuthDoneRawCb,
        ctx: *mut core::ffi::c_void,
    ) -> i32;
    unsafe fn cancel(host: *mut Self::RawHost) -> i32;
}

#[cfg(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "linux",
    target_os = "windows"
))]
pub(super) struct COsHost<P: PlatformAuthOps> {
    raw: *mut P::RawHost,
    next_id: std::sync::atomic::AtomicU64,
    pending: std::sync::Arc<PendingAuthSlot>,
    _marker: core::marker::PhantomData<P>,
}

#[cfg(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "linux",
    target_os = "windows"
))]
// SAFETY: platform OS web-auth cores synchronize internally; `raw` only mutates in `Drop`.
unsafe impl<P: PlatformAuthOps> Send for COsHost<P> {}

#[cfg(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "linux",
    target_os = "windows"
))]
// SAFETY: platform OS web-auth core methods are thread-safe and `raw` only mutates in `Drop`.
unsafe impl<P: PlatformAuthOps> Sync for COsHost<P> {}

#[cfg(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "linux",
    target_os = "windows"
))]
impl<P: PlatformAuthOps> Drop for COsHost<P> {
    fn drop(&mut self) {
        if let Some((_, flag)) = nativeview_abi::lock_unpoison(&self.pending).take() {
            flag.store(true, std::sync::atomic::Ordering::Release);
        }
        // SAFETY: destroy cancels any active session / joins worker thread before freeing.
        unsafe {
            if !self.raw.is_null() {
                P::destroy(self.raw);
                self.raw = std::ptr::null_mut();
            }
        }
    }
}

#[cfg(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "linux",
    target_os = "windows"
))]
impl<P: PlatformAuthOps> COsHost<P> {
    pub(super) fn new() -> Self {
        // SAFETY: allocates an OS auth host handle owned until `Drop`.
        let raw = unsafe { P::create() };
        Self {
            raw,
            next_id: std::sync::atomic::AtomicU64::new(1),
            pending: std::sync::Arc::new(std::sync::Mutex::new(None)),
            _marker: core::marker::PhantomData,
        }
    }

    pub(super) fn can_authenticate(&self) -> Result<bool, NvModStatus> {
        if self.raw.is_null() {
            return Ok(false);
        }
        // SAFETY: `self.raw` is a live handle.
        Ok(unsafe { P::can_authenticate(self.raw) != 0 })
    }

    pub(super) fn authenticate(
        &self,
        req: &WebAuthRequest,
        on_done: AuthCallback,
    ) -> Option<u64> {
        if self.raw.is_null() {
            on_done(Err(NvModStatus::Unsupported));
            return None;
        }
        let request_id = self.next_id.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let cancelled = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let busy = {
            let mut slot = nativeview_abi::lock_unpoison(&self.pending);
            if slot.is_some() {
                true
            } else {
                *slot = Some((request_id, std::sync::Arc::clone(&cancelled)));
                false
            }
        };
        if busy {
            on_done(Err(NvModStatus::InvalidArg));
            return None;
        }
        let boxed = Box::into_raw(Box::new(AuthRequestState {
            request_id,
            cancelled,
            pending: std::sync::Arc::downgrade(&self.pending),
            on_done,
        }));
        // SAFETY: pointers borrow from `req` for this call; core fires `on_auth_done` once iff rc == 0.
        let rc = unsafe {
            P::authenticate(
                self.raw,
                req.url.as_ptr(),
                req.url.len(),
                req.callback_scheme.as_ptr(),
                req.callback_scheme.len(),
                u8::from(req.ephemeral_session),
                on_auth_done,
                boxed.cast(),
            )
        };
        if rc != 0 {
            // SAFETY: non-zero `rc` means core never took ownership of `boxed`.
            let state: Box<AuthRequestState> = unsafe { Box::from_raw(boxed) };
            {
                let mut slot = nativeview_abi::lock_unpoison(&self.pending);
                if slot.as_ref().is_some_and(|(id, _)| *id == request_id) {
                    *slot = None;
                }
            }
            (state.on_done)(Err(NvModStatus::from_i32(rc)));
            return None;
        }
        let still_pending = nativeview_abi::lock_unpoison(&self.pending)
            .as_ref()
            .is_some_and(|(id, _)| *id == request_id);
        still_pending.then_some(request_id)
    }

    pub(super) fn cancel_session(&self) -> Result<(), NvModStatus> {
        if self.raw.is_null() {
            return Ok(());
        }
        // SAFETY: `self.raw` is a live handle.
        nativeview_abi::mod_status_result(unsafe { P::cancel(self.raw) })
    }

    pub(super) fn cancel_request(&self, request_id: u64) {
        cancel_pending_request(&self.pending, request_id, || {
            let _ = self.cancel_session();
        });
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

#[cfg(all(
    test,
    any(
        target_os = "macos",
        target_os = "ios",
        target_os = "linux",
        target_os = "windows"
    )
))]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};

    use super::*;

    struct FakeRawHost {
        cancels: AtomicUsize,
        pending_cb: Mutex<Option<(AuthDoneRawCb, usize)>>,
    }

    struct FakeAuthOps;

    impl PlatformAuthOps for FakeAuthOps {
        type RawHost = FakeRawHost;

        unsafe fn create() -> *mut Self::RawHost {
            Box::into_raw(Box::new(FakeRawHost {
                cancels: AtomicUsize::new(0),
                pending_cb: Mutex::new(None),
            }))
        }

        unsafe fn destroy(host: *mut Self::RawHost) {
            if host.is_null() {
                return;
            }
            // SAFETY: allocated by `FakeAuthOps::create` and uniquely owned on drop.
            let raw = unsafe { Box::from_raw(host) };
            if let Some((cb, ctx)) = raw.pending_cb.lock().expect("lock").take() {
                // SAFETY: completes the outstanding boxed `AuthRequestState` so it is freed.
                unsafe {
                    cb(
                        ctx as *mut core::ffi::c_void,
                        0,
                        WebAuthOutcome::Cancelled as u8,
                        core::ptr::null(),
                        0,
                    );
                }
            }
        }

        unsafe fn can_authenticate(_host: *mut Self::RawHost) -> u8 {
            1
        }

        unsafe fn authenticate(
            host: *mut Self::RawHost,
            _url: *const u8,
            _url_len: usize,
            _callback_scheme: *const u8,
            _callback_scheme_len: usize,
            _ephemeral_session: u8,
            on_done: AuthDoneRawCb,
            ctx: *mut core::ffi::c_void,
        ) -> i32 {
            // SAFETY: `host` is live for the duration of `COsHost`.
            let raw = unsafe { &*host };
            *raw.pending_cb.lock().expect("lock") = Some((on_done, ctx as usize));
            0
        }

        unsafe fn cancel(host: *mut Self::RawHost) -> i32 {
            // SAFETY: `host` is live for the duration of `COsHost`.
            let raw = unsafe { &*host };
            raw.cancels.fetch_add(1, Ordering::SeqCst);
            if let Some((cb, ctx)) = raw.pending_cb.lock().expect("lock").take() {
                // SAFETY: delivers cancellation once to release `AuthRequestState`.
                unsafe {
                    cb(
                        ctx as *mut core::ffi::c_void,
                        0,
                        WebAuthOutcome::Cancelled as u8,
                        core::ptr::null(),
                        0,
                    );
                }
            }
            0
        }
    }

    #[test]
    fn reentrant_cancel_inside_busy_callback_does_not_deadlock() {
        let host = Arc::new(COsHost::<FakeAuthOps>::new());
        let req = WebAuthRequest {
            url: "https://auth.example.com/authorize".to_owned(),
            callback_scheme: "myapp".to_owned(),
            ephemeral_session: true,
        };

        let first_id = host
            .authenticate(&req, Box::new(|_| {}))
            .expect("first auth request stays in flight");

        let host_for_cb = Arc::clone(&host);
        let observed = Arc::new(Mutex::new(None));
        let observed_cb = Arc::clone(&observed);
        let second_id = host.authenticate(
            &req,
            Box::new(move |res| {
                *observed_cb.lock().expect("lock") = Some(res);
                // Re-enters `self.pending` synchronously on the same thread; would deadlock if
                // `COsHost::authenticate` held `self.pending` while invoking `on_done`.
                host_for_cb.cancel_request(first_id);
            }),
        );

        assert_eq!(second_id, None);
        assert_eq!(
            *observed.lock().expect("lock"),
            Some(Err(NvModStatus::InvalidArg))
        );
        // SAFETY: `host.raw` is non-null and live while `host` is alive.
        assert_eq!(unsafe { (*host.raw).cancels.load(Ordering::SeqCst) }, 1);
        // Slot was cleared by reentrant `cancel_request`, so a follow-up auth can start cleanly.
        let third_id = host.authenticate(&req, Box::new(|_| {}));
        assert!(third_id.is_some());
    }
}
