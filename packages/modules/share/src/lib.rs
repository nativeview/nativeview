//! Cross-platform native OS share sheet and Web Share API capability module (`SLOT_SHARE`).
//!
//! `nativeview-share` provides a single Direct-FFI specification ([`spec`]), shared payload
//! validation ([`contract`]), a deterministic [`MemoryShare`] backend for headless tests,
//! [`SharePayload`] builders, [`ShareError`] mappings, and opt-in native OS backends behind the
//! `native` Cargo feature (`NativeShare`):
//!
//! - **iOS**: `UIActivityViewController` on the top-most view controller (iPad popover centered).
//! - **macOS**: `NSSharingServicePicker` anchored to the active key or main window.
//! - **Android**: Pure Android SDK `Intent.ACTION_SEND` / `Intent.ACTION_SEND_MULTIPLE` via
//!   `Intent.createChooser` (zero AndroidX; `content://` URIs for files on API 24+).
//! - **Windows**: Win32 `IDataTransferManagerInterop::ShowShareUIForWindow` (`combase.dll`) with
//!   `ShellExecuteW` `mailto:` fallback.
//! - **Linux**: XDG Desktop Portal (`org.freedesktop.portal.OpenURI`) over GIO with `xdg-email`
//!   and `xdg-open` fallbacks.
//! - **Web**: Browser Web Share API (`navigator.share` / `navigator.canShare`) via
//!   `nativeview-share-web`.
//!
//! See `packages/modules/share/docs/` for the full app-developer guides.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![warn(missing_docs)]

/// Generated Direct-FFI hybrid specification for native OS sharing.
pub mod spec;
/// Shared share-payload validation policy and contract rules.
pub mod contract;
/// Opt-in NativeView DevTools share-sheet simulator plugin (`devtools` feature).
#[cfg(feature = "devtools")]
pub mod devtools;
mod memory;
/// Native OS share backends (Apple, Linux XDG Portal/CLI, Windows Win32).
#[cfg(feature = "native")]
pub mod native;

use std::fmt;

use nativeview_abi::NvModStatus;
use nativeview_host_services::{ServiceSlot, ServiceSlotId, SLOT_SHARE};

pub use contract::{
    is_in_share_contract_scope, validate_share_file_path, validate_share_payload,
    validate_share_payload_if_unchecked, validate_share_url, ShareRules,
    MAX_SHARE_ACTIVITY_TYPE_BYTES, MAX_SHARE_FILE_PATHS, MAX_SHARE_FILE_PATH_BYTES,
    MAX_SHARE_SUBJECT_BYTES, MAX_SHARE_TEXT_BYTES, MAX_SHARE_TITLE_BYTES, MAX_SHARE_URL_BYTES,
    SHARE_POLICY,
};
pub use memory::MemoryShare;
#[cfg(feature = "devtools")]
pub use devtools::{SHARE_PLUGIN_ID, register_share_devtools, share_devtools_plugin};
#[cfg(feature = "native")]
pub use native::NativeShare;
pub use spec::{
    box_share_host_ops, DirectShareClient, NvModShareHostOps, ShareAsyncBackend, ShareBackend,
    ShareContract, ShareOutcome, SharePayload, ShareProvider, ShareResult, ShareService,
    NV_MOD_SHARE_SCHEMA_HASH, NV_MOD_SHARE_SERVICE_ID,
};

/// Wire method ID for [`ShareBackend::can_share`].
pub const METHOD_CAN_SHARE: u32 = spec::NV_MOD_SHARE_METHOD_CAN_SHARE;
/// Wire method ID for [`ShareAsyncBackend::share`].
pub const METHOD_SHARE: u32 = spec::NV_MOD_SHARE_METHOD_SHARE;

/// Ergonomic Rust error mapped losslessly from [`NvModStatus`] for share operations.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ShareError {
    /// The share payload failed [`validate_share_payload`] (empty content, blocked URL scheme,
    /// oversized field, control character, or too many files).
    Validation,
    /// The current OS/runtime does not support presenting a share sheet for this payload.
    Unsupported,
    /// The user or OS policy denied permission (e.g., Web `NotAllowedError` without user gesture).
    PermissionDenied,
    /// The in-flight share request was cancelled programmatically before settling.
    Cancelled,
    /// An OS or I/O error occurred while invoking the share target.
    Io,
    /// An unexpected internal host error occurred.
    Internal,
    /// Any other [`NvModStatus`] code returned by the host.
    Status(NvModStatus),
}

const SHARE_ERROR_STATUS_MAP: &[(u8, ShareError, NvModStatus)] = &[
    (1, ShareError::Validation, NvModStatus::InvalidArg),
    (2, ShareError::Unsupported, NvModStatus::Unsupported),
    (3, ShareError::PermissionDenied, NvModStatus::PermissionDenied),
    (4, ShareError::Cancelled, NvModStatus::Cancelled),
    (5, ShareError::Io, NvModStatus::IoError),
    (6, ShareError::Internal, NvModStatus::InternalError),
];

impl ShareError {
    #[inline]
    const fn kind_id(self) -> u8 {
        match self {
            Self::Validation => 1,
            Self::Unsupported => 2,
            Self::PermissionDenied => 3,
            Self::Cancelled => 4,
            Self::Io => 5,
            Self::Internal => 6,
            Self::Status(_) => 0,
        }
    }

    /// Converts this error back into its canonical [`NvModStatus`].
    #[must_use]
    #[inline]
    pub const fn status(self) -> NvModStatus {
        if let Self::Status(st) = self {
            return st;
        }
        let target = self.kind_id();
        let mut i = 0;
        while i < SHARE_ERROR_STATUS_MAP.len() {
            let (id, _, st) = SHARE_ERROR_STATUS_MAP[i];
            if id == target {
                return st;
            }
            i += 1;
        }
        NvModStatus::InternalError
    }
}

impl From<NvModStatus> for ShareError {
    #[inline]
    fn from(status: NvModStatus) -> Self {
        let mut i = 0;
        while i < SHARE_ERROR_STATUS_MAP.len() {
            let (_, err, st) = SHARE_ERROR_STATUS_MAP[i];
            if st as i32 == status as i32 {
                return err;
            }
            i += 1;
        }
        Self::Status(status)
    }
}

impl From<ShareError> for NvModStatus {
    #[inline]
    fn from(err: ShareError) -> Self {
        err.status()
    }
}

impl fmt::Display for ShareError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Validation => f.write_str("invalid share payload"),
            Self::Unsupported => f.write_str("native share sheet is unsupported on this runtime"),
            Self::PermissionDenied => f.write_str("share permission denied"),
            Self::Cancelled => f.write_str("share request cancelled"),
            Self::Io => f.write_str("share I/O failure"),
            Self::Internal => f.write_str("internal share host error"),
            Self::Status(st) => write!(f, "share host error ({st:?})"),
        }
    }
}

impl std::error::Error for ShareError {}

impl SharePayload {
    /// Creates an empty [`SharePayload`] for incremental builder chaining.
    #[must_use]
    pub const fn empty() -> Self {
        Self {
            title: None,
            text: None,
            url: None,
            file_paths: Vec::new(),
            subject: None,
        }
    }

    /// Creates a [`SharePayload`] containing plain text.
    #[must_use]
    pub fn text(text: impl Into<String>) -> Self {
        Self {
            text: Some(text.into()),
            ..Self::empty()
        }
    }

    /// Creates a [`SharePayload`] containing a URL (`http://`, `https://`, or `mailto:`).
    #[must_use]
    pub fn url(url: impl Into<String>) -> Self {
        Self {
            url: Some(url.into()),
            ..Self::empty()
        }
    }

    /// Creates a [`SharePayload`] containing one or more local file paths / `content://` URIs.
    #[must_use]
    pub fn files<I, S>(paths: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Self {
            file_paths: paths.into_iter().map(Into::into).collect(),
            ..Self::empty()
        }
    }

    /// Sets the optional chooser/sheet title.
    #[must_use]
    pub fn with_title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }

    /// Sets the optional body text.
    #[must_use]
    pub fn with_text(mut self, text: impl Into<String>) -> Self {
        self.text = Some(text.into());
        self
    }

    /// Sets the optional URL (`http://`, `https://`, or `mailto:`).
    #[must_use]
    pub fn with_url(mut self, url: impl Into<String>) -> Self {
        self.url = Some(url.into());
        self
    }

    /// Sets the optional email/message subject line.
    #[must_use]
    pub fn with_subject(mut self, subject: impl Into<String>) -> Self {
        self.subject = Some(subject.into());
        self
    }

    /// Appends a single file path or `content://` URI to `file_paths`.
    #[must_use]
    pub fn with_file_path(mut self, path: impl Into<String>) -> Self {
        self.file_paths.push(path.into());
        self
    }

    /// Replaces `file_paths` with `paths`.
    #[must_use]
    pub fn with_file_paths<I, S>(mut self, paths: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.file_paths = paths.into_iter().map(Into::into).collect();
        self
    }

    /// Validates this payload against [`ShareRules`] with zero heap allocation.
    #[inline]
    pub fn validate(&self) -> Result<(), ShareError> {
        validate_share_payload(self).map_err(ShareError::from)
    }
}

impl ServiceSlot for ShareService {
    const SLOT: ServiceSlotId = SLOT_SHARE;
}

#[cfg(doctest)]
mod mdx_doctests {
    #[doc = include_str!("../docs/index.mdx")]
    mod index {}
    #[doc = include_str!("../docs/getting-started.mdx")]
    mod getting_started {}
    #[doc = include_str!("../docs/testing-and-platforms.mdx")]
    mod testing_and_platforms {}
}
