//! Pure-Rust web asset packer for Native View Engine (`nativeview-web-pack`).
//!
//! Provides:
//! - `bindgen` (`bindgen` feature): in-process `wasm-bindgen --target web` glue generation
//!   (`bindgen_web`), keeping the default WASM URL the packer rewrites.
//! - `wasm_opt`: size-sorted function order (in process) and the compression-tuned `wasm-opt` pass
//!   list (`WASM_OPT_PASSES`).
//! - `wasm_split` (`bundle` feature): pure-Rust multi-chunk WebAssembly splitter consuming
//!   `__nv_split_<chunk_id>` exports with shared memory & `__indirect_function_table`.
//! - `js_bundle`: `oxc`-based pure-Rust ESM glue flattener & minifier (zero Node/Bun/terser).
//! - `compress`: per-file `xxh64` 12-hex content hashing, `sha384-` SRI, and pure-Rust `.br`
//!   (q11) / `.gz` (level 9) precompression.
//! - `manifest_json`: reads and writes the asset manifest defined in `nativeview-web-delivery`.
//! - `html`: standalone HTML entry URL rewriting and preload tag injection.

pub mod fs_util;
#[cfg(feature = "bindgen")]
pub mod bindgen;
#[cfg(feature = "bundle")]
pub mod font;
#[cfg(feature = "bundle")]
pub mod func_sort;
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
pub mod image_pipeline;
#[cfg(feature = "bundle")]
pub mod image_variants;
#[cfg(feature = "bundle")]
pub mod js_bundle;
#[cfg(feature = "bundle")]
pub mod js_codegen;
#[cfg(feature = "bundle")]
mod pack;
#[cfg(feature = "bundle")]
pub mod pwa_sw;
#[cfg(feature = "bundle")]
pub mod wasm_opt;
#[cfg(feature = "bundle")]
pub mod wasm_size;
#[cfg(feature = "bundle")]
pub mod wasm_split;

pub use fs_util::{atomic_replace_file, atomic_replace_file_io};
#[cfg(feature = "bundle")]
pub use image_pipeline::{
    DEFAULT_IMAGE_QUALITY, DEFAULT_RESPONSIVE_IMAGE_WIDTHS, ImagePipelineConfig, ImageSourceInput,
    ImageVariantEncoders, pack_image_assets,
};
#[cfg(feature = "bundle")]
pub use image_variants::{PackedImageVariant, ResponsiveImageSet};
#[cfg(feature = "bundle")]
pub use pack::{
    AssetWriter, BundleInput, ExtraAssetInput, PackError, PackOptions, PackResult, pack_web_bundle,
};
#[cfg(feature = "bundle")]
pub use pwa_sw::{
    NV_SKIP_WAITING_MESSAGE, PWA_SW_FILENAME, PwaSwOptions, SW_MUTABLE_CACHE_CONTROL,
    inject_sw_registration_html, render_pwa_service_worker_js, render_sw_register_script,
};
