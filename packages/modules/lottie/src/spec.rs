//! Declarative Hybrid FFI specification for `nativeview-lottie`.
//!
//! Compiles standard Lottie JSON into canonical validated flat `nv.res.lottie` asset bytes and
//! inspects/validates compiled assets across Rust, C++20, Swift 6, Kotlin, Dart, and TypeScript.

#![allow(missing_docs)]

#[nativeview_hybrid_macros::nativeview_hybrid_spec(namespace = "lottie")]
pub mod ffi {
    /// Decoded header metadata of a validated flat `nv.res.lottie` asset.
    #[nv_hybrid_struct]
    pub struct LottieAssetInfo {
        /// Lower 32 bits of the deterministic XXH64 content hash.
        pub hash_lo: u32,
        /// Upper 32 bits of the deterministic XXH64 content hash.
        pub hash_hi: u32,
        /// Composition width in Lottie coordinate units.
        pub width: f32,
        /// Composition height in Lottie coordinate units.
        pub height: f32,
        /// Frame rate in frames per second (`fr`).
        pub fps: f32,
        /// Composition start frame (`ip`).
        pub in_frame: f32,
        /// Composition end frame (`op`).
        pub out_frame: f32,
        /// Composition duration in seconds.
        pub duration_secs: f32,
        /// Total layer count across root and precompositions.
        pub layer_count: u32,
        /// Total flat shape item count.
        pub shape_count: u32,
        /// Total composition count (`>= 1`; `0` is root).
        pub comp_count: u32,
        /// Total 32-bit word count of the flat `nv.res.lottie` buffer.
        pub word_count: u32,
    }

    /// Stateless Lottie JSON compiler and flat `nv.res.lottie` asset inspector.
    #[nv_hybrid_module(name = "Lottie", binding = "direct", impl = "rust")]
    pub trait LottieHybridSpec {
        /// Parses standard Lottie JSON into canonical validated little-endian `nv.res.lottie` bytes.
        fn parse_json(json: String) -> Result<Vec<u8>, NvModStatus>;

        /// Parses standard Lottie JSON from UTF-8 bytes into canonical validated little-endian `nv.res.lottie` bytes.
        fn parse_json_bytes(json_bytes: Vec<u8>) -> Result<Vec<u8>, NvModStatus>;

        /// Validates canonical little-endian `nv.res.lottie` bytes and returns decoded header metadata.
        fn inspect_asset(asset_bytes: Vec<u8>) -> Result<LottieAssetInfo, NvModStatus>;

        /// Returns true when `asset_bytes` is a valid canonical little-endian `nv.res.lottie` buffer.
        fn validate_asset(asset_bytes: Vec<u8>) -> bool;
    }
}

pub use ffi::*;
