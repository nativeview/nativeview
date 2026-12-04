# `nativeview-webview-web`

Thin Web (`nativeview-backend-web`) leaf adapter implementing Direct-FFI `WebWebView` (`WebViewBackend` + `WebViewAsyncBackend`) and the SSR-bootstrap `WebViewWebSystem` over a shared per-surface `Arc<WebWebViewRegistry>`.

## Role & API

- Exports `WebWebView`, `WebWebViewRegistry`, and `WebViewWebSystem` (construct a shared-registry table system via `WebWebView::table_system()`).

## Invariants

- Leaf backend adapter only; `nativeview-backend-web` has zero dependency on `nativeview-webview`.
- `commit_node` never writes `iframe.src` directly; SSR hydration adopts matching `src` without reload; `window` `"message"` listener attaches lazily and filters by `ev.source === iframe.contentWindow`.
- Rejects `javascript:` / `data:` / control-character URLs via `nativeview_webview::policy::validate_webview_url`.

## Verification

```bash
cargo test --locked -p nativeview-webview-web
```
