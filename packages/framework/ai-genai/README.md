<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-ai-genai`

[![crates.io](https://img.shields.io/crates/v/nativeview-ai-genai.svg)](https://crates.io/crates/nativeview-ai-genai)
[![docs.rs](https://docs.rs/nativeview-ai-genai/badge.svg)](https://docs.rs/nativeview-ai-genai)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-ai-genai) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/framework/ai-genai)

Cloud and local HTTP LLM [`AiProvider`](https://docs.rs/nativeview-ai/latest/nativeview_ai/?search=AiProvider) for [`nativeview_ai`](https://docs.rs/nativeview-ai/latest/nativeview_ai/), backed by the
[`genai`](https://crates.io/crates/genai) crate (non-`wasm32` targets).

[`GenAiProvider`](https://docs.rs/nativeview-ai-genai/latest/nativeview_ai_genai/?search=GenAiProvider) plugs OpenAI, Anthropic, Gemini, DeepSeek, Groq, xAI, a local Ollama server,
or any OpenAI-compatible endpoint (LM Studio, vLLM, OpenRouter) into an
[`nativeview_ai::AiRouter`](https://docs.rs/nativeview-ai/latest/nativeview_ai/?search=AiRouter) fallback chain next to the on-device providers of `nativeview-ai`.
It lives in its own crate because the HTTP/JSON client stack it pulls in (`reqwest`, `serde_json`)
has no place in the capability module itself; apps that only use on-device engines never build it.

**Rust-only crate:** `nativeview-ai-genai` is a Rust `AiProvider` plugin for non-`wasm32` Rust
targets and ships no standalone Swift, Kotlin, Dart, C++, or TypeScript client bindings.
Multi-language apps invoke AI generation through the
[`nativeview-ai`](https://nativeview.org/docs/modules/ai) SDK (`AiClient`).

## Providers and locality

- **Cloud models ([`GenAiProvider::new`](https://docs.rs/nativeview-ai-genai/latest/nativeview_ai_genai/?search=GenAiProvider%3A%3Anew))** resolve the provider from the model name and read
  its standard API key variable (`OPENAI_API_KEY`, `ANTHROPIC_API_KEY`, `GEMINI_API_KEY`, ...).
  They report `on_device = false` and `supports_remote = true`.
- **Local Ollama ([`GenAiProvider::ollama`](https://docs.rs/nativeview-ai-genai/latest/nativeview_ai_genai/?search=GenAiProvider%3A%3Aollama))** targets [`DEFAULT_OLLAMA_ENDPOINT`](https://docs.rs/nativeview-ai-genai/latest/nativeview_ai_genai/?search=DEFAULT_OLLAMA_ENDPOINT) and reports
  `on_device = true` and `supports_remote = false`.
- **OpenAI-compatible servers ([`GenAiProvider::openai_compatible`](https://docs.rs/nativeview-ai-genai/latest/nativeview_ai_genai/?search=GenAiProvider%3A%3Aopenai_compatible))**: loopback URLs report
  `on_device = true`; remote gateways report `supports_remote = true`, so
  [`nativeview_ai::AiLocality`](https://docs.rs/nativeview-ai/latest/nativeview_ai/?search=AiLocality) policies route them correctly.

```rust
use nativeview_ai::{AiGenerationRequest, AiProvider, AiRouter, FallbackPolicy};
use nativeview_ai_genai::GenAiProvider;

let ollama = GenAiProvider::ollama("llama3.2");
assert!(ollama.capabilities().on_device);
assert!(!ollama.capabilities().supports_remote);

let lm_studio = GenAiProvider::openai_compatible(
    "http://127.0.0.1:1234/v1",
    "lm-studio",
    "qwen2.5-7b-instruct",
);
assert!(lm_studio.capabilities().on_device);

let router = AiRouter::new()
    .with_fallback_policy(FallbackPolicy::OnAnyBackendError)
    .with_native_os()
    .with_provider(ollama)
    .with_provider(GenAiProvider::new("gpt-4o-mini"))
    .with_heuristic_fallback();

let request = AiGenerationRequest::prompt("Summarize the release notes in two bullets.")
    .with_system_prompt("Be concise.")
    .with_max_tokens(120);
```

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
