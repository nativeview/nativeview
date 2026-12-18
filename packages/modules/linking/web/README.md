<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-linking-web`

[![crates.io](https://img.shields.io/crates/v/nativeview-linking-web.svg)](https://crates.io/crates/nativeview-linking-web)
[![docs.rs](https://docs.rs/nativeview-linking-web/badge.svg)](https://docs.rs/nativeview-linking-web)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-linking-web) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/linking/web)

Browser leaf of `nativeview-linking` (`NV_MOD_LINKING_SERVICE_ID`): the generated
`export_linking_web_host!` binding (ADR-018) over `js/host.js`, whose `window.open` and launch
URL implement `HybridLinkingHost`, plus the `nv.link` DOM / SSR [`LinkWebSystem`](https://docs.rs/nativeview-linking-web/latest/nativeview_linking_web/?search=LinkWebSystem).

The URL policy stays single-sourced in `nativeview_linking::contract`: the `ServiceSlots` view
[`nativeview_linking::LinkingBackend`](https://docs.rs/nativeview-linking/latest/nativeview_linking/?search=LinkingBackend) of `WebLinkingHost` trims and validates every URL
([`validate_linking_url`](https://docs.rs/nativeview-linking-web/latest/nativeview_linking_web/?search=validate_linking_url)) and only lets external hyperlinks ([`validate_external_link_url`](https://docs.rs/nativeview-linking-web/latest/nativeview_linking_web/?search=validate_external_link_url):
`http(s)://`, `mailto:`, `tel:`) reach `window.open`; the JS host does the browser side only.

[`WebLinking`](https://docs.rs/nativeview-linking-web/latest/nativeview_linking_web/?search=WebLinking) is `WebLinkingHost` on `wasm32` and the shared in-memory
[`nativeview_linking::MemoryLinking`](https://docs.rs/nativeview-linking/latest/nativeview_linking/?search=MemoryLinking) elsewhere (native tests of web hosts), so hosts name one
type and box it with [`web_linking_host_ops`](https://docs.rs/nativeview-linking-web/latest/nativeview_linking_web/?search=web_linking_host_ops).

[`LinkWebSystem`](https://docs.rs/nativeview-linking-web/latest/nativeview_linking_web/?search=LinkWebSystem) renders `nv.link` nodes as `<a>` elements with a sanitized `href`, `target`, and
`rel` (`noopener noreferrer` is added for `target="_blank"`).

The JS host (`js/host.js`) opens URLs with `window.open(url, '_blank', 'noopener,noreferrer')`
and reports `Unsupported` when `window.open` is missing or throws; `canOpenUrl` is true when
`window.open` exists, and `takePendingUrl` returns the page's launch URL once per host instance.

## Registration

```rust
let mut web = nativeview_backend_web::WebBackend::new();
nativeview_linking_web::install_linking_web(&mut web);
```

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
