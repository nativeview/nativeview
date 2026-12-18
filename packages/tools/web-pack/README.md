<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-web-pack`

[![crates.io](https://img.shields.io/crates/v/nativeview-web-pack.svg)](https://crates.io/crates/nativeview-web-pack)
[![docs.rs](https://docs.rs/nativeview-web-pack/badge.svg)](https://docs.rs/nativeview-web-pack)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-web-pack) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/tools/web-pack)

Pure-Rust web asset packer for Native View Engine (`nativeview-web-pack`).

Provides:
- `bindgen` (`bindgen` feature): in-process `wasm-bindgen --target web` glue generation
  (`bindgen_web`), keeping the default WASM URL the packer rewrites.
- `wasm_opt` (`wasm-opt` feature): single-source WAT function size-sorting (`sort_wat`/`sort_funcs`)
  and compression-tuned `wasm-opt` pass list (`WASM_OPT_PASSES`), without `oxc` or compression.
- `wasm_split` (`bundle` feature): pure-Rust multi-chunk WebAssembly splitter consuming
  `__nv_split_<chunk_id>` exports with shared memory & `__indirect_function_table`.
- `js_bundle`: `oxc`-based pure-Rust ESM glue flattener & minifier (zero Node/Bun/terser).
- `compress`: per-file `xxh64` 12-hex content hashing, `sha384-` SRI, and pure-Rust `.br`
  (q11) / `.gz` (level 9) precompression.
- `manifest_json`: reads and writes the asset manifest defined in `nativeview-web-delivery`.
- `html`: standalone HTML entry URL rewriting and preload tag injection.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
