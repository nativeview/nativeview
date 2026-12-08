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

/// Native OS [`WebAuthBackend`] + [`WebAuthAsyncBackend`] backed by canonical Apple, Linux, and
/// Windows OS cores.
pub struct NativeWebAuth {
    #[cfg(any(
        target_os = "macos",
        target_os = "ios",
        target_os = "linux",
        target_os = "windows"
    ))]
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
        Self {
            #[cfg(any(
                target_os = "macos",
                target_os = "ios",
                target_os = "linux",
                target_os = "windows"
            ))]
            os_host: platform::OsHost::new(),
        }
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
        #[cfg(any(
            target_os = "macos",
            target_os = "ios",
            target_os = "linux",
            target_os = "windows"
        ))]
        {
            self.os_host.cancel_request(request_id);
        }
        #[cfg(not(any(
            target_os = "macos",
            target_os = "ios",
            target_os = "linux",
            target_os = "windows"
        )))]
        {
            let _ = request_id;
        }
    }
}

#[cfg(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "linux",
    target_os = "windows"
))]
#[inline]
pub(crate) fn map_status(code: i32) -> NvModStatus {
    NvModStatus::from_i32(code)
}

#[cfg(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "linux",
    target_os = "windows"
))]
#[inline]
pub(crate) fn map_outcome(code: u8) -> WebAuthOutcome {
    WebAuthOutcome::from_repr(code).unwrap_or(WebAuthOutcome::Cancelled)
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
        return Err(map_status(status));
    }
    let mapped_outcome = map_outcome(outcome);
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
