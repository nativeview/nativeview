//! Pure-Rust web asset packer for Native View Engine (`nativeview-web-pack`).
//!
//! Provides:
//! - `wasm_opt` (`wasm-opt` feature): single-source WAT function size-sorting (`sort_wat`/`sort_funcs`)
//!   and compression-tuned `wasm-opt` pass list (`WASM_OPT_PASSES`), without `oxc` or compression.
//! - `wasm_split` (`bundle` feature): pure-Rust multi-chunk WebAssembly splitter consuming
//!   `__nv_split_<chunk_id>` exports with shared memory & `__indirect_function_table`.
//! - `js_bundle`: `oxc`-based pure-Rust ESM glue flattener & minifier (zero Node/Bun/terser).
//! - `compress`: per-file `xxh64` 12-hex content hashing, `sha384-` SRI, and pure-Rust `.br`
//!   (q11) / `.gz` (level 9) precompression.
//! - `manifest` (`manifest` feature): backend-agnostic canonical `AssetManifest`
//!   (`assets.manifest.json`, schema v1), HTML preload/script tag helpers, brotli budget checking,
//!   and size table formatting.
//! - `html`: standalone HTML entry URL rewriting and preload tag injection.

#[cfg(feature = "wasm-opt")]
pub mod wasm_opt;

#[cfg(feature = "manifest")]
pub mod boot_plan;
#[cfg(feature = "manifest")]
pub mod font;
#[cfg(feature = "manifest")]
pub mod hosting;
#[cfg(feature = "manifest")]
pub mod manifest;

#[cfg(feature = "manifest")]
pub use boot_plan::{
    AdaptiveBootPolicy, DeviceTier, EarlyCacheMode, EarlyCredentials, EarlyFetchMethod,
    EarlyFetchSpec, EarlySyncSpec, IslandAssetSpec, PreconnectOrigin, SpeculationPolicy,
    WebBootPlan, WebHydrationMode,
};
#[cfg(feature = "manifest")]
pub use font::{
    DEFAULT_INLINE_FONT_MAX_BYTES, FontAssetRecord, FontAssetSpec, FontDelivery, FontDisplay,
    FontPreload,
};

#[cfg(feature = "bundle")]
pub mod cache;
#[cfg(feature = "bundle")]
pub mod compress;
#[cfg(feature = "bundle")]
pub mod dictionary;
#[cfg(feature = "bundle")]
pub mod html;
#[cfg(feature = "bundle")]
pub mod js_bundle;
#[cfg(feature = "bundle")]
mod pack;
#[cfg(feature = "bundle")]
mod pack_wasm;
#[cfg(feature = "bundle")]
pub mod wasm_split;

#[cfg(feature = "bundle")]
pub use pack::{BundleInput, ExtraAssetInput, PackError, PackOptions, PackResult, pack_web_bundle};
