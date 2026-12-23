# `nativeview-ai-web`

Browser leaf of `nativeview-ai`.

Provides generated `export_ai_web_host!` bindings over `js/host.js`, bridging Chrome's built-in Prompt API (`LanguageModel.availability()`, `create()`, `prompt()`).

On non-`wasm32` targets, `WebAi` aliases `nativeview_ai::MemoryAiBackend` so cross-platform hosts can name one type and box it with `web_ai_host_ops`.

## Architecture

- Depends on `nativeview-ai` and `nativeview-hybrid-web`.
- Ships `js/host.js` for the browser Prompt API bridge.
