<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-storage-web`

[![crates.io](https://img.shields.io/crates/v/nativeview-storage-web.svg)](https://crates.io/crates/nativeview-storage-web)
[![docs.rs](https://docs.rs/nativeview-storage-web/badge.svg)](https://docs.rs/nativeview-storage-web)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-storage-web) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/storage/web)

Browser `wasm32` leaf for `nativeview-storage` implementing:
- [`BrowserStorage`](https://docs.rs/nativeview-storage-web/latest/nativeview_storage_web/?search=BrowserStorage) over `window.localStorage`
- [`BrowserSessionStorage`](https://docs.rs/nativeview-storage-web/latest/nativeview_storage_web/?search=BrowserSessionStorage) over `window.sessionStorage`
- [`BrowserCookieStore`](https://docs.rs/nativeview-storage-web/latest/nativeview_storage_web/?search=BrowserCookieStore) over `document.cookie`
- [`BrowserIndexedDb`](https://docs.rs/nativeview-storage-web/latest/nativeview_storage_web/?search=BrowserIndexedDb) transactional [`nativeview_storage::AsyncObjectStore`](https://docs.rs/nativeview-storage/latest/nativeview_storage/?search=AsyncObjectStore) over `IndexedDB`
- [`BrowserBroadcastChannel`](https://docs.rs/nativeview-storage-web/latest/nativeview_storage_web/?search=BrowserBroadcastChannel) over native `BroadcastChannel` with `storage`-event fallback

All browser bindings use zero-`web-sys` `wasm_bindgen(inline_js)` bridges and fall back to
deterministic in-memory implementations on non-`wasm32` hosts so portable app code and host
tests share one surface.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
