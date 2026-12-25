<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-ai-web`

[![crates.io](https://img.shields.io/crates/v/nativeview-ai-web.svg)](https://crates.io/crates/nativeview-ai-web)
[![docs.rs](https://docs.rs/nativeview-ai-web/badge.svg)](https://docs.rs/nativeview-ai-web)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-ai-web) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/ai/web)

Browser leaf of `nativeview-ai`: generated `export_ai_web_host!` binding over `js/host.js`,
which bridges Chrome's built-in Prompt API (`LanguageModel.availability()`, `create()`,
`prompt()`).

On non-`wasm32` targets [`WebAi`](https://docs.rs/nativeview-ai-web/latest/nativeview_ai_web/?search=WebAi) aliases [`nativeview_ai::MemoryAiBackend`](https://docs.rs/nativeview-ai/latest/nativeview_ai/?search=MemoryAiBackend) so cross-platform
hosts name one type and box it with [`web_ai_host_ops`](https://docs.rs/nativeview-ai-web/latest/nativeview_ai_web/?search=web_ai_host_ops).

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
