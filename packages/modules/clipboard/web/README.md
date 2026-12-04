# `nativeview-clipboard-web`

Thin browser `wasm32` leaf provider for `nativeview-clipboard` implementing `ClipboardBackend` and `ClipboardAsyncBackend`.

## Key Public API

- `WebClipboard` — synchronous `write_text` + shadow buffer, DOM `copy`/`paste` listeners, and asynchronous `ClipboardAsyncBackend::read_text_async` completion for `navigator.clipboard.readText()` backed by a `thread_local!` closure slab (zero `unsafe impl Send`, zero leaked closures).
- `WebClipboard::reap_settled_closures` — drops settled `wasm-bindgen` closures safely outside active JS callbacks.

## Dependency Invariants

- Depends only on `nativeview-abi`, `nativeview-clipboard`, `nativeview-host-services`, and `wasm-bindgen` on `wasm32`.
- Zero `web-sys` feature bloat; compact `#[wasm_bindgen(inline_js = ...)]` bindings only.
- Never depended on by `packages/core/*` or `packages/backends/*`.

## Verification

```bash
cargo test -p nativeview-clipboard-web
```
