//! Declarative Hybrid FFI specification for `nativeview-assets`.
//!
//! Traversal-safe `asset://<rel>` bundled and remote-manifest (`NVAM0001`) asset loading,
//! SHA-256 verified disk caching, manifest inspection, and browser URL mapping shared across
//! Rust, C++20, Swift 6, Kotlin, Dart, and TypeScript.

#![allow(missing_docs)]

#[nativeview_hybrid_macros::nativeview_hybrid_spec(namespace = "assets")]
pub mod ffi {
    /// Opaque handle to a configured bundled or hybrid asset source.
    #[nv_hybrid_handle(close = "close_source")]
    pub struct AssetSourceHandle;

    /// Configuration used when opening a bundled or hybrid asset source.
    #[nv_hybrid_struct]
    pub struct AssetSourceConfig {
        /// Optional filesystem root directory for bundled assets (empty uses the platform bundle root).
        pub root_dir: Option<String>,
        /// Optional directory for the SHA-256 remote asset disk cache (empty uses the platform cache directory).
        pub cache_dir: Option<String>,
        /// Maximum total disk cache budget in bytes (`0` uses the default 64 MiB budget).
        pub cache_max_bytes: u64,
        /// Maximum single asset payload size in bytes (`0` uses the default 32 MiB cap).
        pub max_asset_bytes: u32,
        /// Enables plaintext HTTP strictly for loopback hosts during local development and tests.
        pub allow_loopback: bool,
    }

    /// One validated entry looked up from an `NVAM0001` binary asset manifest.
    #[nv_hybrid_struct]
    pub struct AssetManifestEntry {
        /// Normalized relative asset path without a leading slash.
        pub rel_path: String,
        /// Uncompressed asset payload size in bytes.
        pub size_bytes: u64,
        /// Lowercase 64-character hexadecimal SHA-256 digest of the asset bytes.
        pub sha256_hex: String,
        /// True when the asset is packaged inside the local application bundle.
        pub bundled: bool,
        /// True when the asset can be fetched from the manifest remote base URL.
        pub remote: bool,
    }

    /// Summary header decoded from a binary `NVAM0001` asset manifest buffer.
    #[nv_hybrid_struct]
    pub struct AssetManifestSummary {
        /// Remote base URL without a trailing slash, or empty for bundle-only manifests.
        pub base_url: String,
        /// Number of asset entries indexed in the manifest.
        pub entry_count: u32,
    }

    /// Loaded asset payload bytes together with a deterministic MIME type hint.
    #[nv_hybrid_struct]
    pub struct AssetPayload {
        /// Raw uncompressed asset bytes.
        pub bytes: Vec<u8>,
        /// Best-effort MIME type derived from the asset path extension.
        pub mime_hint: String,
    }

    /// Stateful bundled and hybrid `asset://` loader, manifest query, and web URL mapping service.
    #[nv_hybrid_module(name = "Assets", binding = "direct", impl = "rust")]
    pub trait AssetsSpec {
        /// Opens a bundled or manifest-backed hybrid asset source and returns its handle.
        fn open_source(&self, cfg: AssetSourceConfig) -> Result<AssetSourceHandle, NvModStatus>;

        /// Closes an asset source handle and releases its backing state.
        fn close_source(&self, source: AssetSourceHandle) -> Result<(), NvModStatus>;

        /// Synchronously loads an `asset://<rel>` URI from `source` enforcing `max_bytes` (`0` uses source default).
        fn load(
            &self,
            source: AssetSourceHandle,
            uri: String,
            max_bytes: u32,
        ) -> Result<AssetPayload, NvModStatus>;

        /// Asynchronously loads an `asset://<rel>` URI off the UI thread (including remote CDN fetch and SHA-256 verification).
        async fn load_async(
            &self,
            source: AssetSourceHandle,
            uri: String,
            max_bytes: u32,
        ) -> Result<AssetPayload, NvModStatus>;

        /// Decodes and validates a binary `NVAM0001` manifest buffer, returning its base URL and entry count.
        fn decode_manifest(&self, bytes: Vec<u8>) -> Result<AssetManifestSummary, NvModStatus>;

        /// Looks up a normalized relative path inside `source`'s active manifest, returning empty when absent.
        fn lookup_manifest(
            &self,
            source: AssetSourceHandle,
            rel_path: String,
        ) -> Result<Option<AssetManifestEntry>, NvModStatus>;

        /// Returns the content-addressed remote URL for `rel_path` when marked remote in `source`'s manifest.
        fn remote_url_for(
            &self,
            source: AssetSourceHandle,
            rel_path: String,
        ) -> Result<Option<String>, NvModStatus>;

        /// Maps an `asset://<rel>` URI to a percent-encoded web URL under `base` (defaults to `"assets/"`), or empty for non-`asset://` URIs.
        fn asset_web_url(
            &self,
            uri: String,
            base: Option<String>,
        ) -> Result<Option<String>, NvModStatus>;

        /// Validates a normalized relative asset path against traversal, control characters, and reserved device names.
        fn validate_rel_path(&self, rel_path: String) -> Result<(), NvModStatus>;
    }
}

pub use ffi::*;
