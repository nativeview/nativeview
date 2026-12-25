<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-webview`

[![crates.io](https://img.shields.io/crates/v/nativeview-webview.svg)](https://crates.io/crates/nativeview-webview)
[![docs.rs](https://docs.rs/nativeview-webview/badge.svg)](https://docs.rs/nativeview-webview)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs/modules/webview) · [API Reference](https://docs.rs/nativeview-webview) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/webview)

Cross-platform embedded WebView module for **Native View Engine**.

Embed OS-native web views inside a `view!` layout with a shared Rust control plane for
navigation, inline HTML, bidirectional JavaScript messaging, single-source URL allowlist
enforcement, and deterministic headless testing.

## Quickstart

```rust
use std::sync::Arc;
use nativeview_abi::SurfaceToken;
use nativeview_webview::{
    box_web_view_host_ops, DirectWebViewClient, MemoryWebView, WebViewConfig,
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let ops = box_web_view_host_ops(Arc::new(MemoryWebView::new()));
    let client = DirectWebViewClient::from_owned_ops(&ops, SurfaceToken::NULL)
        .expect("create WebView client");

    let sid = client
        .create_session(WebViewConfig {
            initial_url: "https://example.com".into(),
            allows_back_forward: true,
            javascript_enabled: true,
            user_agent: None,
            data_partition: None,
            ephemeral: false,
        })
        .expect("create WebView session");

    client.navigate(sid, "https://example.com/docs").expect("navigate");
    assert_eq!(client.current_url(sid).expect("url"), "https://example.com/docs");
    client.close_session(sid).expect("close session");
    Ok(())
}
```

## Platform Support

- **iOS & macOS**: `WKWebView` (`WebKit`) + SwiftUI overlay (tvOS/watchOS report `supported = false`)
- **Android**: `android.webkit.WebView`
- **Windows**: `WebView2` (`ICoreWebView2`, requires `WebView2Loader.dll`)
- **Linux**: GTK4 (`WebKitGTK 6.0`) and Qt 6 (`Qt WebEngineWidgets` + `QWebChannel`)
- **Web (WASM)**: Sandboxed `<iframe>` (`nativeview-webview-web`, `post_message` + `load_html` supported; `evaluate_script` and history queries disabled by sandbox)
- **Dart & Flutter**: `nativeview_webview_dart` and `nativeview_webview_flutter`
- **Headless / Tests**: [`MemoryWebView`](https://docs.rs/nativeview-webview/latest/nativeview_webview/?search=MemoryWebView) deterministic pure-Rust backend

## Documentation & Example

- Full module guides: `packages/modules/webview/docs/` (`index.mdx`, `getting-started.mdx`,
  `navigation-and-lifecycle.mdx`, `javascript-bridge.mdx`, `security-and-policy.mdx`, `testing.mdx`)
- Runnable showcase app: `packages/modules/webview/example/`

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
