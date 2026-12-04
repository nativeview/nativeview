//! [`nativeview_resources::AssetSource`] resolving `nv-path://<category>/<rel>` URIs against OS
//! standard directories supplied by a [`FilesystemBackend`].

use std::sync::Arc;

use nativeview_host_services::ServiceError;
use nativeview_resources::{
    strip_uri_scheme, validate_relative_asset_path, AssetError, AssetPayload, AssetSource, AssetSourceChain, DEFAULT_MAX_ASSET_BYTES,
};


use crate::{FilesystemBackend, StandardPathKind};

/// Categories served by default. Each resolves to the app's own subdirectory of the OS directory
/// (`<data>/<app_dir>/...`), never the shared directory itself (which holds other apps' data,
/// keyrings, and caches). Documents, downloads, and config are opt-in via
/// [`StandardPathAssetSource::with_kinds`].
pub const DEFAULT_ASSET_PATH_KINDS: &[StandardPathKind] =
    &[StandardPathKind::Data, StandardPathKind::Cache, StandardPathKind::Temp];

/// [`AssetSource`] resolving `nv-path://<category>/<rel>` to `<OS dir>/<app_dir>/<rel>` (`data`,
/// `cache`, `temp` by default; `config`, `documents`, `downloads` when allowed) through any
/// [`FilesystemBackend`], with strict percent-decoding, traversal and symlink containment, and
/// bounded regular-file reads.
pub struct StandardPathAssetSource<B: FilesystemBackend> {
    backend: Arc<B>,
    app_dir: Arc<str>,
    kinds: &'static [StandardPathKind],
    max_bytes: usize,
}

impl<B: FilesystemBackend> std::fmt::Debug for StandardPathAssetSource<B> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StandardPathAssetSource")
            .field("app_dir", &self.app_dir)
            .field("kinds", &self.kinds)
            .field("max_bytes", &self.max_bytes)
            .finish()
    }
}

impl<B: FilesystemBackend> StandardPathAssetSource<B> {
    /// Serves [`DEFAULT_ASSET_PATH_KINDS`] under `app_dir` (the app's directory name, e.g. its
    /// bundle identifier: one path segment) capped at [`DEFAULT_MAX_ASSET_BYTES`].
    pub fn new(backend: Arc<B>, app_dir: &str) -> Result<Self, AssetError> {
        Self::with_kinds(backend, app_dir, DEFAULT_ASSET_PATH_KINDS, DEFAULT_MAX_ASSET_BYTES)
    }

    /// Serves exactly `kinds` under `app_dir`, reading at most `max_bytes` per asset.
    pub fn with_kinds(
        backend: Arc<B>,
        app_dir: &str,
        kinds: &'static [StandardPathKind],
        max_bytes: usize,
    ) -> Result<Self, AssetError> {
        validate_relative_asset_path(app_dir)?;
        if app_dir.contains('/') {
            return Err(AssetError::InvalidUri(format!("app directory '{app_dir}' must be one path segment")));
        }
        Ok(Self { backend, app_dir: Arc::from(app_dir), kinds, max_bytes })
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
        read_under(&std::path::Path::new(&root).join(&*self.app_dir), rel, self.max_bytes)
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn read_under(root: &std::path::Path, rel: &str, max_bytes: usize) -> Result<AssetPayload, AssetError> {
    nativeview_resources::read_contained_file(root, rel, max_bytes)
}

#[cfg(target_arch = "wasm32")]
fn read_under(_root: &std::path::Path, rel: &str, _max_bytes: usize) -> Result<AssetPayload, AssetError> {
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
    strip_uri_scheme(uri, "nv-path://")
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

/// Registers `nv-path://` ([`DEFAULT_ASSET_PATH_KINDS`] under `app_dir`) over `backend` in the
/// process-wide [`AssetSourceChain::global`], replacing an earlier registration.
pub fn register_standard_path_assets<B: FilesystemBackend + 'static>(backend: Arc<B>, app_dir: &str) -> Result<(), AssetError> {
    AssetSourceChain::global().register(Arc::new(StandardPathAssetSource::new(backend, app_dir)?));
    Ok(())
}
