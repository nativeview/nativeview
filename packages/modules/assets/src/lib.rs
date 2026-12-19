//! Read-only bundled application assets via `asset://<rel>` URIs across Apple, Linux, Windows,
//! Android, Web, and Flutter. [`BundleAssetSource`] and [`BundleFontSource`] plug into
//! [`nativeview_resources::AssetSourceChain`] and [`nativeview_resources::FontSourceChain`], and
//! [`asset_web_url`] maps the same URIs to document-base-relative `assets/<rel>` URLs for Web
//! hosts under one traversal-safe, 32 MiB-capped policy.
//!
//! ## Quickstart
//!
//! ```rust
//! use nativeview_assets::{asset_web_url, BundleAssetSource};
//! use nativeview_resources::{AssetError, AssetSource};
//!
//! let dir = std::env::temp_dir().join(format!("nv_assets_doc_{}", std::process::id()));
//! std::fs::create_dir_all(dir.join("icons")).unwrap();
//! std::fs::write(dir.join("icons/logo.txt"), b"nativeview").unwrap();
//!
//! let bundle = BundleAssetSource::from_dir(&dir);
//! let payload = bundle.load("asset://icons/logo.txt").unwrap().unwrap();
//! assert_eq!(&*payload.bytes, b"nativeview");
//! assert_eq!(bundle.load("asset://../secret.txt"), Some(Err(AssetError::PathTraversal)));
//! assert_eq!(asset_web_url("asset://icons/a b.png").unwrap().unwrap(), "assets/icons/a%20b.png");
//!
//! let _ = std::fs::remove_dir_all(&dir);
//! ```
//!
//! ## Platforms
//!
//! - **macOS / iOS (`native` feature)**: `NSBundle` core (`Contents/Resources` on macOS `.app`,
//!   `<bundle>/assets` on iOS `.app`, `<exe dir>/assets` when unbundled).
//! - **Linux & Windows**: `<exe dir>/assets` via Rust `BundleAssetSource` and C++20 `file.hpp`.
//! - **Web (`wasm32`)**: `asset_web_url` maps to document-base-relative `assets/<rel>` fetched by
//!   the browser (`BundleAssetSource::load` validates paths then returns `AssetError::Unsupported`).
//! - **Android & Flutter**: Native leaves resolve `asset://` via `AssetManager` / `AssetBundle`
//!   using the same path policy and 32 MiB cap.
//!
//! See the guides in `packages/modules/assets/docs/` (`index.mdx`, `getting-started.mdx`, and
//! `testing-and-platforms.mdx`) for setup, bundled fonts, headless testing, and platform details.

#[cfg(doctest)]
#[allow(rustdoc::invalid_codeblock_attributes)]
mod mdx_doctests {
    #[doc = include_str!("../docs/index.mdx")]
    mod index {}

    #[doc = include_str!("../docs/getting-started.mdx")]
    mod getting_started {}

    #[doc = include_str!("../docs/testing-and-platforms.mdx")]
    mod testing_and_platforms {}
}

#[macro_use]
pub mod spec;

#[cfg(all(feature = "native", any(target_os = "macos", target_os = "ios")))]
mod apple;
#[cfg(not(target_arch = "wasm32"))]
mod async_font;
#[cfg(not(target_arch = "wasm32"))]
mod cache;
#[cfg(not(target_arch = "wasm32"))]
pub mod c_api;
#[cfg(all(feature = "cdylib", nv_runtime_module))]
mod cdylib_exports;
#[cfg(feature = "devtools")]
pub mod devtools;
pub mod direct;
mod font;
mod manifest;
#[cfg(not(target_arch = "wasm32"))]
mod remote;
pub mod runtime_service;
mod source;
mod status;
mod web;

#[cfg(all(feature = "native", any(target_os = "macos", target_os = "ios")))]
pub use apple::register_apple_font_bytes;
#[cfg(not(target_arch = "wasm32"))]
pub use async_font::{AsyncFontLoader, AsyncFontStatus, FontRegisterFn};
#[cfg(not(target_arch = "wasm32"))]
pub use cache::{AssetDiskCache, DEFAULT_ASSET_CACHE_MAX_BYTES};
pub use font::{
    register_bundle_fonts, BundleFontSource, BUNDLE_FONT_SOURCE_NAME, DEFAULT_BUNDLE_FONTS_DIR,
};
pub use manifest::{
    asset_path_hash, validate_manifest_rel_path, AssetManifest,
    AssetManifestEntry, AssetManifestError, ASSET_FLAG_BUNDLED, ASSET_FLAG_REMOTE,
    ASSET_MANIFEST_ENTRY_STRIDE, ASSET_MANIFEST_FILENAME, ASSET_MANIFEST_HEADER_LEN,
    ASSET_MANIFEST_MAGIC, ASSET_MANIFEST_VERSION,
};
#[cfg(not(target_arch = "wasm32"))]
pub use remote::{
    default_asset_cache_dir, discover_manifest_for_root, is_loopback_base_url, HybridAssetSource,
    RemoteAssetConfig, RemoteAssetSource, HYBRID_ASSET_SOURCE_NAME, REMOTE_ASSET_SOURCE_NAME,
};
#[cfg(not(target_arch = "wasm32"))]
pub use source::register_assets_from_dir;
pub use source::{
    bundle_asset_root, register_bundle_assets, BundleAssetSource, BUNDLE_ASSET_SOURCE_NAME,
};
pub use direct::DirectAssetsEngine;
pub use runtime_service::{
    assets_runtime_service, register_assets_direct_service, unregister_assets_direct_service,
    wire_to_direct_assets_service,
};
pub use status::{asset_status_result, NV_ASSET_STATUS_NAMES};
pub use web::{
    asset_web_url, asset_web_url_with_base, load_web_asset_manifest_bytes, set_web_asset_manifest,
    web_asset_manifest, WEB_ASSET_BASE,
};
#[cfg(feature = "devtools")]
pub use devtools::{
    assets_devtools_plugin, register_assets_devtools_plugin, AssetKind, AssetLoadEvent,
    AssetLoadSample, AssetRecord, AssetsDevToolsRecorder, AssetsDevToolsStats,
    InstrumentedAssetSource, InstrumentedFontSource, ASSETS_DEVTOOLS_PLUGIN_ID,
    DEFAULT_ASSETS_LOG_CAPACITY,
};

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
