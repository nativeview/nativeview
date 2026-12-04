# `nativeview-webview`

Pure-spec capability crate defining the Option 2B Synchronous-Handle Direct-FFI WebView contract (`interface_id = 0x001B`, `SLOT_WEBVIEW = 10`, `surface_scoped = true`) and the slim SSR-bootstrap `WebView` (`nv.web_view`) `NvTable`.

## Role & API

- Direct-FFI spec in `spec/webview.nv.rs`: `WebViewBackend` / `WebViewAsyncBackend`, `WebViewCapabilities`, `WebViewNavigationState`, `WebViewConfig`, and 4 non-retained events (`load_start`, `load_end`, `error`, `message`).
- Slim `WebView` (`#[derive(NvTable)]`) with `session_id`, `scrollable`, and `initial_url` (0 commands, 0 table events).
- Single-source URL and message-size policy (`src/policy.rs`) plus `MemoryWebView` test backend (`src/memory.rs`).
- Platform adapters live in sibling subdirectories (`web/`, `apple/`).

## Invariants

- Pure specification crate with zero backend, platform, or `dioxus-core` dependencies.
- Enforces safe URL schemes (`https://`, `http://`, `about:blank`) and bounded UTF-8 lengths (`MAX_URL_BYTES = 8192`, `MAX_MESSAGE_BYTES = 262144`).

## Verification

```bash
cargo test --locked -p nativeview-webview
```
