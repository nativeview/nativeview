//! Pure-Rust web asset packer for Native View Engine (`nativeview-web-pack`).
//!
//! Provides:
//! - `bindgen` (`bindgen` feature): in-process `wasm-bindgen --target web` glue generation
//!   (`bindgen_web`), keeping the default WASM URL the packer rewrites.
//! - `wasm_opt` (`wasm-opt` feature): single-source WAT function size-sorting (`sort_wat`/`sort_funcs`)
//!   and compression-tuned `wasm-opt` pass list (`WASM_OPT_PASSES`), without `oxc` or compression.
//! - `wasm_split` (`bundle` feature): pure-Rust multi-chunk WebAssembly splitter consuming
//!   `__nv_split_<chunk_id>` exports with shared memory & `__indirect_function_table`.
//! - `js_bundle`: `oxc`-based pure-Rust ESM glue flattener & minifier (zero Node/Bun/terser).
//! - `compress`: per-file `xxh64` 12-hex content hashing, `sha384-` SRI, and pure-Rust `.br`
//!   (q11) / `.gz` (level 9) precompression.
//! - `manifest_json`: reads and writes the asset manifest defined in `nativeview-web-delivery`.
//! - `html`: standalone HTML entry URL rewriting and preload tag injection.

#[cfg(feature = "bindgen")]
pub mod bindgen;
#[cfg(feature = "wasm-opt")]
pub mod wasm_opt;

#[cfg(feature = "bundle")]
pub mod font;
#[cfg(feature = "bundle")]
pub mod hosting;
#[cfg(feature = "bundle")]
pub mod manifest_json;

#[cfg(feature = "bundle")]
pub mod cache;
#[cfg(feature = "bundle")]
pub mod compress;
#[cfg(feature = "bundle")]
pub mod css;
#[cfg(feature = "bundle")]
pub mod dictionary;
#[cfg(feature = "bundle")]
pub mod html;
#[cfg(feature = "bundle")]
pub mod js_bundle;
#[cfg(feature = "bundle")]
pub mod js_codegen;
#[cfg(feature = "bundle")]
mod pack;
#[cfg(feature = "bundle")]
pub mod wasm_split;

#[cfg(feature = "bundle")]
pub use pack::{BundleInput, ExtraAssetInput, PackError, PackOptions, PackResult, pack_web_bundle};
