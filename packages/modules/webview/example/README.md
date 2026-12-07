# `nativeview-example-webview-showcase`

Standalone pure-spec Desktop Skia and Web/WASM interactive showcase for [`nativeview-webview`](../README.md).

## What It Exercises

- **Direct-FFI control plane (`DirectWebViewClient`, `0x001B`)**:
  - `capabilities`, `create_session`, `navigate` (safe `https://` + `about:blank` plus blocked `javascript:alert(1)` and `file:///etc/passwd` surfacing exact `InvalidArg`),
  - `load_html` (`srcdoc` on Web), `go_back`, `go_forward`, `set_allows_back_forward`, `navigation_state`, `current_url`, `post_message`, async `evaluate_script` (preserving exact `NvModStatus`), and `close_session`.
- **Declarative `nv.web_view` (`WebView`) table**:
  - Live `table_effect` mutations of `session_id`, `scrollable`, and SSR-bootstrap `initial_url`, rendered as a sandboxed `<iframe>` on Web via `install_webview_web` (`WebViewWebSystem`).
- **Push events (`use_direct_event`)**:
  - Live `load_start`, `load_end`, `error`, and `message` decoding through `WebViewDirectEvent::read_direct`.

## Running Locally

```bash
# Desktop Skia interactive window (pure-spec MemoryWebView over Direct-FFI)
CARGO_TARGET_DIR=$PWD/target cargo run --manifest-path packages/modules/webview/example/Cargo.toml

# Headless CPU-Skia smoke check / PNG screenshot
CARGO_TARGET_DIR=$PWD/target cargo run --manifest-path packages/modules/webview/example/Cargo.toml -- --headless-smoke
CARGO_TARGET_DIR=$PWD/target cargo run --manifest-path packages/modules/webview/example/Cargo.toml -- --screenshot /tmp/webview-showcase.png

# Native unit, headless SSR, and CPU-Skia tests
CARGO_TARGET_DIR=$PWD/target cargo test --manifest-path packages/modules/webview/example/Cargo.toml

# Browser Web/WASM build & live headless-Chrome E2E tests
CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="node $(pwd)/scripts/wasm-browser-test-runner.mjs" \
  CARGO_TARGET_DIR=$PWD/target cargo test --manifest-path packages/modules/webview/example/Cargo.toml \
  --target wasm32-unknown-unknown --features web --test wasm_browser
wasm-pack build packages/modules/webview/example --target web --out-dir web/pkg -- --features web
```
