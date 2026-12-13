# `nativeview-web-pack`

Pure-Rust web asset packer for Native View Engine web builds (`nv build -t web`, `nativeview-docs-site`, and multi-chunk web bundles).

## Capabilities

- **ESM glue flattening & minification (`js_bundle`)**: parses ES modules with `oxc_parser`, resolves and inlines relative `wasm-bindgen` snippets (`./snippets/...`) with `oxc_semantic` alpha-renaming to prevent identifier collisions, rewrites `new URL('<stem>_bg.wasm', import.meta.url)` to the hashed `.wasm` URL, and runs `oxc_minifier` + minified codegen in release builds.
- **WASM post-processing (`wasm_opt`)**: size-sorts defined WAT functions (`sort_wat` / `sort_funcs`) and applies the compression-tuned `wasm-opt` pass list (`WASM_OPT_PASSES`), skipping gracefully with a warning when `wasm-opt` or `wasm-tools` is absent (or failing when `strict_tools` is enabled).
- **Content hashing & precompression (`compress`)**: computes independent 12-hex `xxh64` content hashes per asset (`assets/<stem>.<12hex>.<ext>`), optional `sha384-` Subresource Integrity digests, and in-process `.br` (quality 11) + `.gz` (level 9) sidecars.
- **Canonical manifest & HTML helpers (`manifest`, `html`)**: emits `assets.manifest.json` (schema v1), generates `<link rel="modulepreload">` / `<link rel="preload">` / `<script type="module">` tags, validates brotli size budgets, and rewrites standalone HTML entry pages.

## Usage

```rust,no_run
use std::path::PathBuf;
use nativeview_web_pack::{BundleInput, PackOptions, pack_web_bundle};

let input = BundleInput::single_wasm_bindgen(
    PathBuf::from("pkg/app.js"),
    PathBuf::from("pkg/app_bg.wasm"),
);
let opts = PackOptions::release(PathBuf::from("dist"));
let packed = pack_web_bundle(&input, &opts)?;
println!("{}", packed.format_size_table());
# Ok::<(), nativeview_web_pack::PackError>(())
```
