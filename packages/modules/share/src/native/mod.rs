//! Native OS share sheet backend wrapping the canonical Apple (`NSSharingServicePicker` /
//! `UIActivityViewController`), Linux (XDG Desktop Portal / `xdg-email` / `xdg-open`), and
//! Windows (`IDataTransferManagerInterop` / `ShellExecuteW`) cores.

use std::fmt;

use nativeview_abi::NvModStatus;

use crate::contract::validate_share_payload_if_unchecked;
use crate::spec::{ShareAsyncBackend, ShareBackend, ShareOutcome, SharePayload, ShareResult};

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

/// Native OS [`ShareBackend`] + [`ShareAsyncBackend`] backed by canonical Apple, Linux, and
/// Windows C/ObjC cores.
pub struct NativeShare {
    #[cfg(any(
        target_os = "macos",
        target_os = "ios",
        target_os = "linux",
        target_os = "windows"
    ))]
    os_host: platform::OsHost,
}

impl fmt::Debug for NativeShare {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NativeShare").finish()
    }
}

impl Default for NativeShare {
    fn default() -> Self {
        Self::new()
    }
}

impl NativeShare {
    /// Creates a native OS share backend handle.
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

impl ShareBackend for NativeShare {
    fn can_share(&self) -> Result<bool, NvModStatus> {
        #[cfg(any(
            target_os = "macos",
            target_os = "ios",
            target_os = "linux",
            target_os = "windows"
        ))]
        {
            self.os_host.can_share()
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
}

impl ShareAsyncBackend for NativeShare {
    fn share(
        &self,
        payload: SharePayload,
        on_done: Box<dyn FnOnce(Result<ShareResult, NvModStatus>) + Send>,
    ) -> Option<u64> {
        if let Err(status) = validate_share_payload_if_unchecked(&payload) {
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
            self.os_host.share(&payload, on_done)
        }
        #[cfg(not(any(
            target_os = "macos",
            target_os = "ios",
            target_os = "linux",
            target_os = "windows"
        )))]
        {
            let _ = payload;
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
pub(crate) fn map_outcome(code: u8) -> ShareOutcome {
    ShareOutcome::from_repr(code).unwrap_or(ShareOutcome::Dismissed)
}

#[cfg(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "linux",
    target_os = "windows"
))]
#[inline]
pub(crate) fn decode_activity_type(ptr: *const u8, len: usize) -> Option<String> {
    if ptr.is_null() || len == 0 {
        return None;
    }
    let capped = len.min(crate::MAX_SHARE_ACTIVITY_TYPE_BYTES);
    // SAFETY: caller guarantees `ptr..ptr+len` is valid UTF-8 for the duration of the callback.
    let bytes = unsafe { std::slice::from_raw_parts(ptr, capped) };
    std::str::from_utf8(bytes)
        .ok()
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}
