# `nativeview-clipboard-web`

Browser leaf of `nativeview-clipboard`: the generated `export_clipboard_web_host!` binding
(ADR-018 in `docs/architecture.md`) over `js/host.js`.

## Key Public API

- `WebClipboardHost` (`wasm32`) — implements the generated `ClipboardBackend` / `ClipboardAsyncBackend`
  and the in-process `nativeview_clipboard::ClipboardBackend` (`ServiceSlots`).
- `WebClipboard` — `WebClipboardHost` on `wasm32`, the shared `MemoryClipboard` elsewhere (native
  tests of web hosts); `web_clipboard_host_ops` boxes it into `NvModClipboardHostOps`.
- `js/host.js` — `// @ts-check` `HybridClipboardHost`: shadow buffer kept by DOM
  `copy` / `cut` / `paste` capture listeners, `navigator.clipboard` async read / write
  (`NotAllowedError` / `SecurityError` -> `PermissionDenied`, write failures -> `IoError`, shadow
  fallback when the API is missing), NUL rejection (`InvalidArg`).

## Verification

```bash
cargo bench -p nativeview-clipboard-web --no-run
cargo test -p nativeview-codegen --test hybrid_web_host_glue --test web_host_js_typecheck
```
