<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-web-auth-web`

[![crates.io](https://img.shields.io/crates/v/nativeview-web-auth-web.svg)](https://crates.io/crates/nativeview-web-auth-web)
[![docs.rs](https://docs.rs/nativeview-web-auth-web/badge.svg)](https://docs.rs/nativeview-web-auth-web)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-web-auth-web) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/web-auth/web)

Browser leaf of `nativeview-web-auth`: generated `export_web_auth_web_host!` binding
(ADR-018) over `js/host.js`, driving a real browser popup (`window.open`), same-origin
`postMessage` and `BroadcastChannel` callback delivery, and `popup.closed` cancel polling.

[`WebWebAuth`](https://docs.rs/nativeview-web-auth-web/latest/nativeview_web_auth_web/?search=WebWebAuth) wraps `WebWebAuthHost` on `wasm32` with [`WebAuthRules`](https://docs.rs/nativeview-web-auth-web/latest/nativeview_web_auth_web/?search=WebAuthRules) validation so even
direct backend calls enforce the shared URL and callback-scheme contract, and aliases
[`nativeview_web_auth::MemoryWebAuth`](https://docs.rs/nativeview-web-auth/latest/nativeview_web_auth/?search=MemoryWebAuth) on non-wasm targets so hosts name one type and box it
with [`web_web_auth_host_ops`](https://docs.rs/nativeview-web-auth-web/latest/nativeview_web_auth_web/?search=web_web_auth_host_ops).

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
