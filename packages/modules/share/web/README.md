<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-share-web`

[![crates.io](https://img.shields.io/crates/v/nativeview-share-web.svg)](https://crates.io/crates/nativeview-share-web)
[![docs.rs](https://docs.rs/nativeview-share-web/badge.svg)](https://docs.rs/nativeview-share-web)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-share-web) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/share/web)

Browser leaf of `nativeview-share`: generated `export_share_web_host!` binding (ADR-018) over
`js/host.js`, which bridges `navigator.canShare(...)` and `navigator.share(...)`.

[`WebShare`](https://docs.rs/nativeview-share-web/latest/nativeview_share_web/?search=WebShare) wraps `WebShareHost` on `wasm32` with [`ShareRules`](https://docs.rs/nativeview-share-web/latest/nativeview_share_web/?search=ShareRules) validation so direct calls
enforce the shared contract, and aliases [`nativeview_share::MemoryShare`](https://docs.rs/nativeview-share/latest/nativeview_share/?search=MemoryShare) elsewhere so hosts
name one type and box it with [`web_share_host_ops`](https://docs.rs/nativeview-share-web/latest/nativeview_share_web/?search=web_share_host_ops).

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
