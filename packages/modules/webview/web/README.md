<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-webview-web`

[![crates.io](https://img.shields.io/crates/v/nativeview-webview-web.svg)](https://crates.io/crates/nativeview-webview-web)
[![docs.rs](https://docs.rs/nativeview-webview-web/badge.svg)](https://docs.rs/nativeview-webview-web)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-webview-web) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/webview/web)

Browser leaf of `nativeview-webview` (`NV_MOD_WEB_VIEW_SERVICE_ID = 0x001B`, `nv.web_view`):
- Generated `export_web_view_web_host!` binding (ADR-018) over `js/host.js` + single-sourced
  `nv_webview_policy.generated.js`, whose sandboxed `HTMLIFrameElement` controller implements
  `WebViewProvider`.
- Zero-state [`WebViewWebSystem`](https://docs.rs/nativeview-webview-web/latest/nativeview_webview_web/?search=WebViewWebSystem) DOM / SSR presentation adapter of `WebView`.

[`WebWebView`](https://docs.rs/nativeview-webview-web/latest/nativeview_webview_web/?search=WebWebView) is `WebWebViewHost` on `wasm32` and [`nativeview_webview::MemoryWebView`](https://docs.rs/nativeview-webview/latest/nativeview_webview/?search=MemoryWebView)
elsewhere (native tests of web hosts): hosts create it with [`web_web_view`](https://docs.rs/nativeview-webview-web/latest/nativeview_webview_web/?search=web_web_view), box it with
[`web_web_view_host_ops`](https://docs.rs/nativeview-webview-web/latest/nativeview_webview_web/?search=web_web_view_host_ops), and route its events with [`subscribe_web_web_view`](https://docs.rs/nativeview-webview-web/latest/nativeview_webview_web/?search=subscribe_web_web_view).

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
