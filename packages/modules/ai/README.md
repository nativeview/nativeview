<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-ai`

[![crates.io](https://img.shields.io/crates/v/nativeview-ai.svg)](https://crates.io/crates/nativeview-ai)
[![docs.rs](https://docs.rs/nativeview-ai/badge.svg)](https://docs.rs/nativeview-ai)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs/modules/ai) · [API Reference](https://docs.rs/nativeview-ai) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/ai)

Universal pluggable AI capability module (`SLOT_AI`, Direct-FFI `interface_id = 0x0024`).

`nativeview-ai` unifies on-device OS AI engines, cloud/local HTTP LLM providers, offline
on-device model runtimes, and zero-dependency heuristic fallbacks behind one object-safe
[`AiProvider`](https://docs.rs/nativeview-ai/latest/nativeview_ai/?search=AiProvider) trait and ordered [`AiRouter`](https://docs.rs/nativeview-ai/latest/nativeview_ai/?search=AiRouter) fallback chain:

- **Native OS bridge** ([`NativeOsAiProvider`](https://docs.rs/nativeview-ai/latest/nativeview_ai/?search=NativeOsAiProvider)): bridges to the Direct-FFI [`AiSpec`](https://docs.rs/nativeview-ai/latest/nativeview_ai/?search=AiSpec) host
  service implemented per platform (Apple `FoundationModels`, Android `TextClassificationManager`
  smart replies, Browser Chrome Prompt API `LanguageModel`, C++ desktop callbacks, Dart).
- **Cloud & local HTTP LLMs**: the separate `nativeview-ai-genai` crate's `GenAiProvider`
  implements [`AiProvider`](https://docs.rs/nativeview-ai/latest/nativeview_ai/?search=AiProvider) for OpenAI, Anthropic, Gemini, Ollama, and OpenAI-compatible
  endpoints (LM Studio, vLLM, OpenRouter), so this module keeps no HTTP/JSON client stack.
- **Offline on-device models** ([`OfflineModelProvider`](https://docs.rs/nativeview-ai/latest/nativeview_ai/?search=OfflineModelProvider), [`OfflineModelRuntime`](https://docs.rs/nativeview-ai/latest/nativeview_ai/?search=OfflineModelRuntime)): runtime-agnostic
  abstraction for local `.pte`/weights models with an optional `executorch` feature hook.
- **Heuristic smart replies** ([`HeuristicSmartReplyProvider`](https://docs.rs/nativeview-ai/latest/nativeview_ai/?search=HeuristicSmartReplyProvider)): instant, zero-dependency
  offline contextual reply suggestions when no LLM or OS AI engine is available.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
