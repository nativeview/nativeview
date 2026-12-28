//! Core data types for [`super::OriginPolicyProxy`]: [`OriginId`], [`PostReplyAction`],
//! [`ProxyAction`], and [`OriginPolicyConfig`].

use std::borrow::Cow;
use std::fmt;

use nativeview_abi::{NvModStatus, SurfaceId};
use sha2::{Digest, Sha256};

use super::DEFAULT_ORIGIN_STORAGE_QUOTA_BYTES;

/// Cryptographic 128-bit origin identifier: `SHA-256(canonical_origin)[0..16]` (32-char lowercase hex).
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct OriginId {
    bytes: [u8; 16],
    hex: String,
}

impl OriginId {
    /// Derives the 128-bit [`OriginId`] from a canonical origin string (e.g. `"https://nativeview.org"`).
    #[must_use]
    pub fn from_canonical_origin(canonical_origin: &str) -> Self {
        let digest = Sha256::digest(canonical_origin.as_bytes());
        let mut bytes = [0u8; 16];
        bytes.copy_from_slice(&digest[..16]);
        let mut hex = String::with_capacity(32);
        const HEX: &[u8; 16] = b"0123456789abcdef";
        for b in bytes {
            hex.push(HEX[(b >> 4) as usize] as char);
            hex.push(HEX[(b & 0x0F) as usize] as char);
        }
        Self { bytes, hex }
    }

    /// Returns the 32-character lowercase hex representation.
    #[must_use]
    #[inline]
    pub fn as_hex(&self) -> &str {
        &self.hex
    }

    /// Returns the raw 16-byte truncated SHA-256 prefix.
    #[must_use]
    #[inline]
    pub const fn as_bytes(&self) -> [u8; 16] {
        self.bytes
    }
}

impl fmt::Debug for OriginId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "OriginId({})", self.hex)
    }
}

impl fmt::Display for OriginId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.hex)
    }
}

/// Post-reply action applied by [`super::OriginPolicyProxy::apply_post_reply`] after a forwarded call returns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PostReplyAction {
    /// Pass reply bytes through verbatim.
    None,
    /// Record newly created camera `session_id` returned as `u32`.
    RecordCameraSession,
    /// Commit or cancel a prepared network route when the host replies.
    Route(super::proxy::PendingRoute),
    /// Release an owned session once the host closed it or reports it unknown.
    CloseSession {
        /// Service that owns the session.
        service: u32,
        /// Session the guest closed.
        sid: u32,
    },
    /// Record newly created embedded media-picker `picker_id` returned as `u32`.
    RecordMediaPicker,
    /// Record newly opened HTTP `stream_id` returned as `u64`.
    RecordHttpStream,
    /// Filter/translate notification read replies (`list_pending`, `list_delivered`).
    FilterNotifications {
        /// Method ID (`7` or `8`).
        method_id: u32,
    },
}

/// Decision returned by [`super::OriginPolicyProxy::evaluate_call`].
pub enum ProxyAction<'a> {
    /// Reject the call immediately with `NvModStatus`.
    Deny(NvModStatus),
    /// Fulfill the call locally without invoking the global host registry.
    LocalReply {
        /// Status returned to the guest.
        status: NvModStatus,
        /// Encoded wire reply bytes.
        payload: Vec<u8>,
    },
    /// Cancel each listed opaque OS notification ID via `cancel_notification` (method 5).
    CancelNotifications {
        /// Opaque OS notification IDs owned by this origin.
        os_ids: Vec<String>,
    },
    /// Forward `req` (possibly rewritten) through `DirectWireDispatcher` and apply `post_reply`.
    Forward {
        /// Original or rewritten request payload.
        req: Cow<'a, [u8]>,
        /// Post-reply hook to track created session IDs or filter reply payloads.
        post_reply: PostReplyAction,
    },
}

/// Configuration for [`super::OriginPolicyProxy`].
#[derive(Debug, Clone)]
pub struct OriginPolicyConfig {
    /// Canonical origin string (`https://example.com`).
    pub canonical_origin: String,
    /// Surface identifier owned by this guest (`gpu-canvas` and `app-scene::set_surface_title`
    /// scope `surface_id` strictly to this handle; `None` denies surface-scoped calls).
    pub surface_id: Option<SurfaceId>,
    /// Optional `manifest.asset_base` URL used to rewrite `asset://<rel>` notification attachments.
    pub asset_base: Option<String>,
    /// Explicit local dev mode permitting loopback `http://`.
    pub allow_local_dev: bool,
    /// Additional cross-origin HTTP origins approved from `manifest.permissions.http`.
    pub allowed_http_origins: Vec<String>,
    /// Per-origin `storage` (`0x0018`) quota in bytes (default 32 MiB).
    pub storage_quota_bytes: usize,
}

impl OriginPolicyConfig {
    /// Creates a strict default policy config for `canonical_origin`.
    #[must_use]
    pub fn new(canonical_origin: impl Into<String>) -> Self {
        Self {
            canonical_origin: canonical_origin.into(),
            surface_id: None,
            asset_base: None,
            allow_local_dev: false,
            allowed_http_origins: Vec::new(),
            storage_quota_bytes: DEFAULT_ORIGIN_STORAGE_QUOTA_BYTES,
        }
    }
}
