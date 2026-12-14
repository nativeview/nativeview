//! Web mapping of `asset://<rel>`: the browser fetches bundled assets from `assets/<rel>` and
//! remote-only manifest entries directly from `<base_url>/<sha256_hex>/<rel>`, under the same
//! strict decoding and traversal validation as every native resolver.

use std::fmt::Write;
use std::sync::{Arc, OnceLock, RwLock};

use nativeview_resources::{decode_relative_asset_path, AssetError};

use crate::manifest::{AssetManifest, AssetManifestError};
use crate::strip_asset_scheme;

/// Directory, relative to the document base URL, the web host serves bundled assets from.
pub const WEB_ASSET_BASE: &str = "assets/";

fn web_manifest_slot() -> &'static RwLock<Option<Arc<AssetManifest>>> {
    static MANIFEST: OnceLock<RwLock<Option<Arc<AssetManifest>>>> = OnceLock::new();
    MANIFEST.get_or_init(|| RwLock::new(None))
}

/// Installs (or clears when `None`) the active [`AssetManifest`] used by [`asset_web_url`] to
/// route remote-only `asset://<rel>` entries to `<base_url>/<sha256_hex>/<rel>`.
pub fn set_web_asset_manifest(manifest: Option<Arc<AssetManifest>>) {
    *web_manifest_slot().write().unwrap_or_else(|e| e.into_inner()) = manifest;
}

/// Decodes a binary `NVAM0001` `assets.nvmanifest` buffer and installs it for [`asset_web_url`].
pub fn load_web_asset_manifest_bytes(bytes: &[u8]) -> Result<Arc<AssetManifest>, AssetManifestError> {
    let manifest = Arc::new(AssetManifest::decode(bytes)?);
    set_web_asset_manifest(Some(Arc::clone(&manifest)));
    Ok(manifest)
}

/// Returns the currently installed web [`AssetManifest`], if any.
#[must_use]
pub fn web_asset_manifest() -> Option<Arc<AssetManifest>> {
    web_manifest_slot().read().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Maps `asset://<rel>` to a browser URL using `base` for bundled assets and `manifest` for
/// remote-only entries (`<base_url>/<sha256_hex>/<rel>`).
///
/// `rel` is strictly decoded, validated, and re-encoded (only RFC 3986 unreserved bytes and `/`
/// stay literal, so `?`, `#`, `%`, and `:` can never change the URL's meaning). Returns `None` for
/// any non-`asset://` URI.
pub fn asset_web_url_with_base(
    uri: &str,
    base: &str,
    manifest: Option<&AssetManifest>,
) -> Option<Result<String, AssetError>> {
    let rel = strip_asset_scheme(uri)?;
    Some(decode_relative_asset_path(rel).and_then(|decoded| {
        if let Some(m) = manifest
            && !m.base_url().is_empty()
            && let Some(entry) = m.lookup(&decoded)?
            && !entry.is_bundled()
            && entry.is_remote()
        {
            return Ok(m.remote_url(entry));
        }
        let needs_slash = !base.is_empty() && !base.ends_with('/');
        let mut url =
            String::with_capacity(base.len() + usize::from(needs_slash) + decoded.len());
        url.push_str(base);
        if needs_slash {
            url.push('/');
        }
        for byte in decoded.bytes() {
            if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~' | b'/') {
                url.push(char::from(byte));
            } else {
                let _ = write!(url, "%{byte:02X}");
            }
        }
        Ok(url)
    }))
}

/// Maps `asset://<rel>` to `assets/<rel>` (bundled) or `<base_url>/<sha256_hex>/<rel>`
/// (remote-only when a manifest is installed via [`set_web_asset_manifest`] /
/// [`load_web_asset_manifest_bytes`]). `None` for any other URI.
pub fn asset_web_url(uri: &str) -> Option<Result<String, AssetError>> {
    let manifest = web_asset_manifest();
    asset_web_url_with_base(uri, WEB_ASSET_BASE, manifest.as_deref())
}
