//! `NV02` URI, font, link, and presentation-table session-ID sanitizer.
//!
//! Inspects every `NV02` commit emitted by a WASM guest before publication into `SurfaceRuntime`:
//! - Rejects `file://`, `nv-path://`, `content://`, `javascript:`, `nv://`, `data:image/svg+xml`,
//!   path traversal (`..` raw or percent-encoded), SSRF private/loopback IP literals, oversized
//!   `data:` URIs, and non-`https://`/`asset://` schemes (except loopback `http://` when
//!   `allow_local_dev` is explicitly enabled).
//! - Rewrites `asset://<rel>` against `manifest.asset_base` without ever touching process-wide
//!   `AssetSourceChain::global()` or `FontSourceChain::global()`.
//! - Sanitizes `TextRes` blobs referenced by `nv.typography.font_family` (base rows and patches)
//!   and `SetStrings` on `nv.video_player`, `nv.web_view`, and `nv.link`.
//! - Validates `session_id` / `picker_id` / `surface_id` in `Op::Patch` for presentation tables
//!   (`nv.video_player`, `nv.web_view`, `nv.camera.preview`, `nv.media_picker`, `nv.gpu_surface`)
//!   against the guest's owned IDs, zeroing foreign IDs.
//! - Fast path: frames needing no rewrites return `Cow::Borrowed(frame)` with zero allocations.

mod text_res;
pub(crate) mod uri;
mod wire;

use std::collections::HashSet;
use std::sync::Arc;

use nativeview_abi::table::MAX_TABLE_SLOTS;
use nativeview_abi::Key64;

use crate::error::SanitizeError;
use crate::policy::OriginPolicyProxy;

pub use uri::OTA_VERIFIED_ASSET_BASE;
pub(crate) use uri::{
    check_host_ssrf, is_loopback_host, normalize_asset_base, percent_decode_strict,
    starts_with_ascii_ci, validate_asset_rel, validate_http_or_https,
};

/// Default maximum byte length of an inline `data:` URI (256 KiB).
pub const DEFAULT_MAX_DATA_URI_BYTES: usize = 256 * 1024;

/// Default maximum byte length of an inline `ImageSrc::EncodedBytes` blob (32 MiB).
pub const DEFAULT_MAX_INLINE_IMAGE_BYTES: usize = 32 * 1024 * 1024;

/// Maximum URL length accepted in `ImageSrc` / font / presentation URIs (8 KiB).
pub const MAX_SANITIZED_URI_BYTES: usize = 8 * 1024;

pub(crate) const IMAGE_SRC_KIND: Key64 = Key64::of("nv.res.image_src");
pub(crate) const FONT_SRC_KIND: Key64 = Key64::of("nv.res.font_src");
pub(crate) const FONT_KIND: Key64 = Key64::of("nv.res.font");

pub(crate) const VIDEO_PLAYER_TABLE_KEY: Key64 = Key64::of("nv.video_player");
pub(crate) const WEB_VIEW_TABLE_KEY: Key64 = Key64::of("nv.web_view");
pub(crate) const LINK_TABLE_KEY: Key64 = Key64::of("nv.link");
pub(crate) const CAMERA_PREVIEW_TABLE_KEY: Key64 = Key64::of("nv.camera.preview");
pub(crate) const CAMERA_PREVIEW_ALT_KEY: Key64 = Key64::of("nv.camera_preview");
pub(crate) const MEDIA_PICKER_TABLE_KEY: Key64 = Key64::of("nv.media_picker");
pub(crate) const GPU_SURFACE_TABLE_KEY: Key64 = Key64::of("nv.gpu_surface");

/// Policy parameters for [`Nv02Sanitizer`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Nv02SanitizerConfig {
    /// Canonical base URL used to rewrite `asset://<rel>` URIs (from `manifest.asset_base`).
    pub asset_base: Option<String>,
    /// Permits loopback `http://` URIs only when explicit local dev mode is active.
    pub allow_local_dev: bool,
    /// Maximum accepted byte length for `data:` URIs.
    pub max_data_uri_bytes: usize,
    /// Maximum accepted byte length for `ImageSrc::EncodedBytes` inline blobs.
    pub max_inline_image_bytes: usize,
}

impl Default for Nv02SanitizerConfig {
    fn default() -> Self {
        Self {
            asset_base: None,
            allow_local_dev: false,
            max_data_uri_bytes: DEFAULT_MAX_DATA_URI_BYTES,
            max_inline_image_bytes: DEFAULT_MAX_INLINE_IMAGE_BYTES,
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct DeclaredTableInfo {
    pub(crate) key: Key64,
    pub(crate) has_events: bool,
    pub(crate) words: u8,
}

/// Stateful per-session `NV02` frame sanitizer tracking declared wire table slots across frames.
#[derive(Clone)]
pub struct Nv02Sanitizer {
    pub(crate) config: Nv02SanitizerConfig,
    /// Normalized `asset_base` guaranteed to end with `'/'` when present.
    pub(crate) normalized_asset_base: Option<String>,
    /// Wire slot -> declared table metadata (`Key64(0)` = undeclared).
    pub(crate) wire_tables: [DeclaredTableInfo; MAX_TABLE_SLOTS],
    /// `TextRes` resource IDs known to be referenced by `nv.typography.font_family` (base rows or
    /// `RowPatch`es) in this session.
    pub(crate) font_family_text_res_ids: HashSet<u32>,
    /// `TextRes` resource IDs defined without a `font_family` reference that would fail or require
    /// rewrite under `sanitize_font_family` (blocked if later aliased into `font_family`).
    pub(crate) unsafe_font_family_text_res_ids: HashSet<u32>,
    /// Reusable per-frame scratch holding `font_family` `TextRes` IDs referenced in the current frame.
    pub(crate) frame_font_family_ids: Vec<u32>,
    /// Reusable per-frame scratch holding `TextRes` IDs redefined in the current frame.
    pub(crate) frame_redefined_text_res_ids: Vec<u32>,
    /// Optional per-origin policy proxy consulted to validate owned session/picker/surface IDs.
    pub(crate) policy_proxy: Option<Arc<OriginPolicyProxy>>,
}

impl core::fmt::Debug for Nv02Sanitizer {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Nv02Sanitizer")
            .field("config", &self.config)
            .field("normalized_asset_base", &self.normalized_asset_base)
            .field("has_policy_proxy", &self.policy_proxy.is_some())
            .finish()
    }
}

impl Nv02Sanitizer {
    /// Creates a new sanitizer from `config`, validating `asset_base` if supplied.
    pub fn new(config: Nv02SanitizerConfig) -> Result<Self, SanitizeError> {
        let normalized_asset_base = match config.asset_base.as_deref() {
            None => None,
            Some(raw) => Some(normalize_asset_base(raw, config.allow_local_dev)?),
        };
        Ok(Self {
            config,
            normalized_asset_base,
            wire_tables: [DeclaredTableInfo::default(); MAX_TABLE_SLOTS],
            font_family_text_res_ids: HashSet::new(),
            unsafe_font_family_text_res_ids: HashSet::new(),
            frame_font_family_ids: Vec::new(),
            frame_redefined_text_res_ids: Vec::new(),
            policy_proxy: None,
        })
    }

    /// Attaches an [`OriginPolicyProxy`] so presentation-table `Op::Patch` session/picker/surface
    /// IDs are validated against this guest's owned IDs.
    #[must_use]
    pub fn with_policy_proxy(mut self, proxy: Arc<OriginPolicyProxy>) -> Self {
        self.policy_proxy = Some(proxy);
        self
    }

    /// Attaches or replaces the [`OriginPolicyProxy`] used for session ID ownership validation.
    pub fn set_policy_proxy(&mut self, proxy: Option<Arc<OriginPolicyProxy>>) {
        self.policy_proxy = proxy;
    }

    /// Resets per-session declared table mappings (e.g. after a keyframe reset).
    pub fn reset(&mut self) {
        self.wire_tables = [DeclaredTableInfo::default(); MAX_TABLE_SLOTS];
        self.font_family_text_res_ids.clear();
        self.unsafe_font_family_text_res_ids.clear();
        self.frame_font_family_ids.clear();
        self.frame_redefined_text_res_ids.clear();
    }

    pub(crate) fn owns_presentation_id(&self, table_key: Key64, id: u32) -> bool {
        let Some(proxy) = self.policy_proxy.as_deref() else {
            return false;
        };
        if table_key == VIDEO_PLAYER_TABLE_KEY {
            proxy.owns_video_session(id)
        } else if table_key == WEB_VIEW_TABLE_KEY {
            proxy.owns_webview_session(id)
        } else if table_key == CAMERA_PREVIEW_TABLE_KEY || table_key == CAMERA_PREVIEW_ALT_KEY {
            proxy.owns_camera_session(id)
        } else if table_key == MEDIA_PICKER_TABLE_KEY {
            proxy.owns_media_picker(id)
        } else if table_key == GPU_SURFACE_TABLE_KEY {
            proxy.owns_surface_id(id)
        } else {
            false
        }
    }
}
