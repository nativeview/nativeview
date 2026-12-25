<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-http-browser`

[![crates.io](https://img.shields.io/crates/v/nativeview-http-browser.svg)](https://crates.io/crates/nativeview-http-browser)
[![docs.rs](https://docs.rs/nativeview-http-browser/badge.svg)](https://docs.rs/nativeview-http-browser)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-http-browser) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/http/web)

Browser `wasm32` leaf for `nativeview-http` implementing [`nativeview_http::HttpAsyncBackend`](https://docs.rs/nativeview-http/latest/nativeview_http/?search=HttpAsyncBackend)
over `globalThis.fetch` via a zero-`web-sys` `wasm_bindgen(inline_js)` bridge.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
