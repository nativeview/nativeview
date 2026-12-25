<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-storage-web`

[![crates.io](https://img.shields.io/crates/v/nativeview-storage-web.svg)](https://crates.io/crates/nativeview-storage-web)
[![docs.rs](https://docs.rs/nativeview-storage-web/badge.svg)](https://docs.rs/nativeview-storage-web)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-storage-web) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/storage/web)

Browser `wasm32` leaf for `nativeview-storage` implementing [`nativeview_storage::StorageBackend`](https://docs.rs/nativeview-storage/latest/nativeview_storage/?search=StorageBackend)
over `window.localStorage` via a zero-`web-sys` `wasm_bindgen(inline_js)` bridge.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
