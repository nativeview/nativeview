//! `asset://<rel>` bundled-resource capability: [`BundleAssetSource`] resolves application-bundled
//! files for the process-wide [`nativeview_resources::AssetSourceChain`] (Apple NSBundle resources
//! via the `native` core, `<exe dir>/assets` on Linux/Windows and unbundled runs), and
//! [`asset_web_url`] maps the same URIs to document-base-relative URLs for the web leaf. Native
//! image leaves that resolve `asset://` without Rust share the C policy in
//! `cxx/include/nv/assets/path.h`.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

#[cfg(all(feature = "native", any(target_os = "macos", target_os = "ios")))]
mod apple;
mod font;
mod source;
mod status;
mod web;

pub use font::{
    register_bundle_fonts, BundleFontSource, BUNDLE_FONT_SOURCE_NAME, DEFAULT_BUNDLE_FONTS_DIR,
};
pub use source::{bundle_asset_root, register_bundle_assets, BundleAssetSource, BUNDLE_ASSET_SOURCE_NAME};
pub use status::{asset_status_result, NV_ASSET_STATUS_NAMES};
pub use web::{asset_web_url, WEB_ASSET_BASE};

/// The bundled-resource URI scheme (matched ASCII case-insensitively).
pub const ASSET_SCHEME: &str = "asset://";

pub use nativeview_resources::APP_ASSET_DIR;

/// The percent-encoded relative payload of an `asset://` URI
/// ([`nativeview_resources::trim_uri_ascii`]-trimmed, scheme matched case-insensitively), or
/// `None` for any other URI.
#[inline]
pub fn strip_asset_scheme(uri: &str) -> Option<&str> {
    nativeview_resources::strip_uri_scheme(uri, ASSET_SCHEME)
}
