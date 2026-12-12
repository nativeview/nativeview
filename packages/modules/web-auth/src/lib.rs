//! Browser-based OAuth 2.0, OIDC, and SSO authentication for NativeView applications.
//!
//! Presents an OS-managed browser session ([`WebAuthService`] / [`DirectWebAuthClient`]),
//! validates authorization URLs and callback schemes via [`WebAuthRules`], enforces one active
//! session per host, and returns the redirect callback URL so your app can extract the
//! authorization code with [`extract_query_param`].
//!
//! # Quickstart
//!
//! ```rust
//! use std::sync::{Arc, Mutex};
//! use nativeview_web_auth::{
//!     extract_query_param, MemoryWebAuth, WebAuthError, WebAuthOutcome, WebAuthRequest,
//!     WebAuthService,
//! };
//!
//! fn main() -> Result<(), WebAuthError> {
//!     let service = WebAuthService::new(Arc::new(MemoryWebAuth::new()));
//!     assert!(service.can_authenticate()?);
//!
//!     let req = WebAuthRequest::new(
//!         "https://accounts.example.com/authorize?client_id=demo&redirect_uri=myapp%3A%2F%2Fcallback",
//!         "myapp",
//!     )
//!     .with_ephemeral_session(true);
//!
//!     let out = Arc::new(Mutex::new(None));
//!     let slot = Arc::clone(&out);
//!     service.authenticate(req, Box::new(move |res| *slot.lock().expect("lock") = Some(res)));
//!
//!     let auth = out.lock().expect("lock").take().expect("fired")?;
//!     if auth.outcome == WebAuthOutcome::Completed {
//!         let code = extract_query_param(auth.callback_url.as_deref().unwrap(), "code");
//!         assert!(code.is_some());
//!     }
//!     Ok(())
//! }
//! ```
//!
//! # Platforms
//!
//! - **macOS & iOS**: `ASWebAuthenticationSession` (`AuthenticationServices.framework`).
//! - **Android**: Custom Tabs (`Intent.ACTION_VIEW`, zero AndroidX) with default-browser fallback.
//! - **Web (WASM)**: Browser popup (`window.open`) + same-origin `postMessage` / `BroadcastChannel` via `nativeview-web-auth-web`.
//! - **Linux & Windows**: RFC 8252 ephemeral TCP loopback (`127.0.0.1:0`) + `GIO`/`xdg-open` (Linux) or `ShellExecuteW` (Windows), enabled via the `native` feature.
//! - **Headless / Tests**: Deterministic [`MemoryWebAuth`].
//!
//! See the module guides in `docs/` (`index.mdx`, `getting-started.mdx`,
//! `validation-and-callbacks.mdx`, `testing-and-platforms.mdx`) for full setup and recipes.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![warn(missing_docs)]

use std::fmt;

/// Generated Direct-FFI hybrid specification for browser web authentication.
pub mod spec;
/// Shared web-auth URL and callback-scheme validation policy.
pub mod contract;
/// Opt-in NativeView DevTools OAuth/OIDC simulator plugin (`devtools` feature).
#[cfg(feature = "devtools")]
pub mod devtools;
mod memory;
/// Native OS web-auth backends (Apple `ASWebAuthenticationSession`, Linux & Windows RFC 8252 loopback).
#[cfg(feature = "native")]
pub mod native;

pub use contract::{
    is_in_web_auth_contract_scope, validate_auth_url, validate_callback_scheme,
    validate_callback_url, validate_web_auth_request, validate_web_auth_request_if_unchecked,
    WebAuthRules, MAX_WEB_AUTH_CALLBACK_SCHEME_BYTES, MAX_WEB_AUTH_CALLBACK_URL_BYTES,
    MAX_WEB_AUTH_LOOPBACK_HTTP_BYTES, MAX_WEB_AUTH_URL_BYTES, WEB_AUTH_POLICY,
};
pub use memory::{MemoryAuthMode, MemoryWebAuth};
#[cfg(feature = "devtools")]
pub use devtools::{WEB_AUTH_PLUGIN_ID, register_web_auth_devtools, web_auth_devtools_plugin};
#[cfg(feature = "native")]
pub use native::NativeWebAuth;
pub use spec::{
    box_web_auth_host_ops, DirectWebAuthClient, NvModWebAuthHostOps, WebAuthAsyncBackend,
    WebAuthBackend, WebAuthContract, WebAuthOutcome, WebAuthProvider, WebAuthRequest,
    WebAuthResult, WebAuthService, NV_MOD_WEB_AUTH_SCHEMA_HASH, NV_MOD_WEB_AUTH_SERVICE_ID,
};

use nativeview_abi::NvModStatus;
use nativeview_host_services::{ServiceSlot, ServiceSlotId, SLOT_WEB_AUTH};

/// Wire method ID for [`WebAuthBackend::can_authenticate`].
pub const METHOD_CAN_AUTHENTICATE: u32 = spec::NV_MOD_WEB_AUTH_METHOD_CAN_AUTHENTICATE;
/// Wire method ID for [`WebAuthAsyncBackend::authenticate`].
pub const METHOD_AUTHENTICATE: u32 = spec::NV_MOD_WEB_AUTH_METHOD_AUTHENTICATE;
/// Wire method ID for [`WebAuthBackend::cancel_session`].
pub const METHOD_CANCEL_SESSION: u32 = spec::NV_MOD_WEB_AUTH_METHOD_CANCEL_SESSION;

/// Ergonomic error type wrapping [`NvModStatus`] for web authentication operations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WebAuthError {
    /// Browser authentication is unavailable in this environment (e.g. headless process or no browser).
    Unsupported,
    /// Popup was blocked or presentation context was denied by the OS/browser.
    PermissionDenied,
    /// Invalid URL, invalid callback scheme, or another authentication session is already active.
    InvalidArg,
    /// The authentication session was cancelled by the caller or runtime.
    Cancelled,
    /// Underlying network, socket, or platform browser I/O error.
    IoError,
    /// Internal host or platform error with raw [`NvModStatus`].
    Status(NvModStatus),
}

const STATUS_MAPPINGS: [(WebAuthError, NvModStatus); 5] = [
    (WebAuthError::Unsupported, NvModStatus::Unsupported),
    (WebAuthError::PermissionDenied, NvModStatus::PermissionDenied),
    (WebAuthError::InvalidArg, NvModStatus::InvalidArg),
    (WebAuthError::Cancelled, NvModStatus::Cancelled),
    (WebAuthError::IoError, NvModStatus::IoError),
];

impl WebAuthError {
    /// Converts this error back to its canonical [`NvModStatus`].
    #[must_use]
    #[inline]
    pub fn to_status(self) -> NvModStatus {
        if let Self::Status(status) = self {
            return status;
        }
        for (err, status) in STATUS_MAPPINGS {
            if self == err {
                return status;
            }
        }
        NvModStatus::InternalError
    }
}

impl From<NvModStatus> for WebAuthError {
    #[inline]
    fn from(status: NvModStatus) -> Self {
        for (err, mapped) in STATUS_MAPPINGS {
            if status as i32 == mapped as i32 {
                return err;
            }
        }
        Self::Status(status)
    }
}

impl fmt::Display for WebAuthError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unsupported => f.write_str("web authentication is unavailable on this host"),
            Self::PermissionDenied => {
                f.write_str("web authentication presentation was denied or popup blocked")
            }
            Self::InvalidArg => {
                f.write_str("invalid web authentication request or session already active")
            }
            Self::Cancelled => f.write_str("web authentication session was cancelled"),
            Self::IoError => f.write_str("web authentication platform I/O error"),
            Self::Status(status) => write!(f, "web authentication failed ({status:?})"),
        }
    }
}

impl std::error::Error for WebAuthError {}

impl WebAuthRequest {
    /// Constructs a new [`WebAuthRequest`] with `ephemeral_session = false`.
    #[must_use]
    pub fn new(url: impl Into<String>, callback_scheme: impl Into<String>) -> Self {
        Self {
            url: url.into(),
            callback_scheme: callback_scheme.into(),
            ephemeral_session: false,
        }
    }

    /// Configures whether the browser should use an ephemeral/private session (no shared cookies).
    #[must_use]
    pub const fn with_ephemeral_session(mut self, ephemeral: bool) -> Self {
        self.ephemeral_session = ephemeral;
        self
    }
}

/// Extracts and percent-decodes the first query parameter matching `key` from `callback_url`.
///
/// Handles query strings before an optional `#fragment` and decodes `+` as space and `%XX` UTF-8
/// escapes cleanly without external dependencies.
#[must_use]
pub fn extract_query_param(callback_url: &str, key: &str) -> Option<String> {
    if key.is_empty() {
        return None;
    }
    let before_fragment = callback_url.split('#').next()?;
    let query = before_fragment.split_once('?')?.1;
    for pair in query.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (raw_k, raw_v) = match pair.split_once('=') {
            Some((k, v)) => (k, v),
            None => (pair, ""),
        };
        if percent_decode(raw_k).as_deref() == Some(key) {
            return percent_decode(raw_v);
        }
    }
    None
}

fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn percent_decode(input: &str) -> Option<String> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < bytes.len() => {
                let hi = hex_nibble(bytes[i + 1])?;
                let lo = hex_nibble(bytes[i + 2])?;
                out.push((hi << 4) | lo);
                i += 3;
            }
            b'%' => return None,
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8(out).ok()
}

impl ServiceSlot for WebAuthService {
    const SLOT: ServiceSlotId = SLOT_WEB_AUTH;
}

#[cfg(doctest)]
mod mdx_doctests {
    #[doc = include_str!("../docs/index.mdx")]
    mod index {}

    #[doc = include_str!("../docs/getting-started.mdx")]
    mod getting_started {}

    #[doc = include_str!("../docs/validation-and-callbacks.mdx")]
    mod validation_and_callbacks {}

    #[doc = include_str!("../docs/testing-and-platforms.mdx")]
    mod testing_and_platforms {}
}
