# `nativeview-webview-web`

Thin Web (`nativeview-backend-web`) leaf adapter providing the generated `export_web_view_web_host!` binding (`WebWebView`, ADR-018) over `js/host.js` + `nv_webview_policy.generated.js` and the zero-state SSR-bootstrap `WebViewWebSystem` (`nv.web_view`).

## Role & API

- Exports `WebWebView` (`WebWebViewHost` on `wasm32`, `MemoryWebView` elsewhere), `web_web_view`, `web_web_view_host_ops`, `WebWebViewEvents`, `subscribe_web_web_view`, and `WebViewWebSystem`.

## Invariants

- Leaf backend adapter only; `nativeview-backend-web` has zero dependency on `nativeview-webview`.
- `commit_node` never writes `iframe.src` directly; SSR hydration adopts matching `src` without reload; `window` `"message"` listener attaches lazily and filters by `ev.source === iframe.contentWindow`.
- Rejects `javascript:` / `data:` / control-character URLs via single-sourced `WEBVIEW_POLICY` (`nv_webview_policy.generated.js`).

## Verification

```bash
cargo test --locked -p nativeview-webview-web
```
