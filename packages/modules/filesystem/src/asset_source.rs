//! [`nativeview_resources::AssetSource`] resolving `nv-path://<category>/<rel>` URIs against OS
//! standard directories supplied by a [`FilesystemBackend`].

use std::sync::Arc;

use nativeview_host_services::ServiceError;
use nativeview_resources::{AssetError, AssetPayload, AssetSource, AssetSourceChain, DEFAULT_MAX_ASSET_BYTES};
use nativeview_store::strip_prefix_ascii_ci;

use crate::{FilesystemBackend, StandardPathKind};

/// Categories served by default: app-owned directories only. The user's documents and downloads
/// and the config directory (which can hold credentials) are opt-in via
/// [`StandardPathAssetSource::with_kinds`], so arbitrary markup cannot read them.
pub const DEFAULT_ASSET_PATH_KINDS: &[StandardPathKind] =
    &[StandardPathKind::Data, StandardPathKind::Cache, StandardPathKind::Temp];

/// [`AssetSource`] resolving `nv-path://<category>/<rel>` (`data`, `cache`, `temp` by default;
/// `config`, `documents`, `downloads` when allowed) through any [`FilesystemBackend`], with
/// strict percent-decoding, traversal and symlink containment, and bounded regular-file reads.
pub struct StandardPathAssetSource<B: FilesystemBackend> {
    backend: Arc<B>,
    kinds: &'static [StandardPathKind],
    max_bytes: usize,
}

impl<B: FilesystemBackend> std::fmt::Debug for StandardPathAssetSource<B> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StandardPathAssetSource")
            .field("kinds", &self.kinds)
            .field("max_bytes", &self.max_bytes)
            .finish()
    }
}

impl<B: FilesystemBackend> StandardPathAssetSource<B> {
    /// Serves [`DEFAULT_ASSET_PATH_KINDS`] capped at [`DEFAULT_MAX_ASSET_BYTES`].
    pub fn new(backend: Arc<B>) -> Self {
        Self::with_kinds(backend, DEFAULT_ASSET_PATH_KINDS, DEFAULT_MAX_ASSET_BYTES)
    }

    /// Serves exactly `kinds`, reading at most `max_bytes` per asset.
    pub fn with_kinds(backend: Arc<B>, kinds: &'static [StandardPathKind], max_bytes: usize) -> Self {
        Self { backend, kinds, max_bytes }
    }

    fn resolve(&self, rest: &str) -> Result<AssetPayload, AssetError> {
        let (category, rel) = rest
            .split_once('/')
            .ok_or_else(|| AssetError::InvalidUri("nv-path:// needs <category>/<path>".into()))?;
        let kind = parse_kind(category)
            .filter(|kind| self.kinds.contains(kind))
            .ok_or(AssetError::Unsupported)?;
        let root = self.backend.standard_path(kind).map_err(|err| match err {
            ServiceError::Unsupported => AssetError::Unsupported,
            ServiceError::NotFound => AssetError::NotFound,
            other => AssetError::Io(other.to_string()),
        })?;
        read_under(&root, rel, self.max_bytes)
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn read_under(root: &str, rel: &str, max_bytes: usize) -> Result<AssetPayload, AssetError> {
    nativeview_resources::read_contained_file(std::path::Path::new(root), rel, max_bytes)
}

#[cfg(target_arch = "wasm32")]
fn read_under(_root: &str, rel: &str, _max_bytes: usize) -> Result<AssetPayload, AssetError> {
    nativeview_resources::decode_relative_asset_path(rel)?;
    Err(AssetError::Unsupported)
}

fn parse_kind(segment: &str) -> Option<StandardPathKind> {
    [
        ("data", StandardPathKind::Data),
        ("cache", StandardPathKind::Cache),
        ("config", StandardPathKind::Config),
        ("temp", StandardPathKind::Temp),
        ("documents", StandardPathKind::Documents),
        ("downloads", StandardPathKind::Downloads),
    ]
    .into_iter()
    .find_map(|(name, kind)| segment.eq_ignore_ascii_case(name).then_some(kind))
}

#[inline]
fn strip_scheme(uri: &str) -> Option<&str> {
    strip_prefix_ascii_ci(uri.trim(), "nv-path://")
}

impl<B: FilesystemBackend + 'static> AssetSource for StandardPathAssetSource<B> {
    fn name(&self) -> &'static str {
        "standard-path"
    }

    #[inline]
    fn can_load(&self, uri: &str) -> bool {
        strip_scheme(uri).is_some()
    }

    fn load(&self, uri: &str) -> Option<Result<AssetPayload, AssetError>> {
        strip_scheme(uri).map(|rest| self.resolve(rest))
    }
}

/// Registers `nv-path://` ([`DEFAULT_ASSET_PATH_KINDS`]) over `backend` in the process-wide
/// [`AssetSourceChain::global`], replacing an earlier registration.
pub fn register_standard_path_assets<B: FilesystemBackend + 'static>(backend: Arc<B>) {
    AssetSourceChain::global().register(Arc::new(StandardPathAssetSource::new(backend)));
}
