# `nativeview-ai`

Universal pluggable AI capability module for NativeView (`SLOT_AI`).

`nativeview-ai` provides one object-safe `AiProvider` trait and an ordered `AiRouter` fallback chain that combines:

- **Native OS on-device AI (`NativeOsAiProvider`)** via Direct-FFI host leaves:
  - **Apple**: `FoundationModels` (`SystemLanguageModel.default` and `LanguageModelSession` on macOS 26 / iOS 26+, returning `Unavailable` on older OS versions).
  - **Android**: API 29+ `TextClassificationManager.textClassifier.suggestConversationActions` for on-device smart replies.
  - **Web (`nativeview-ai-web`)**: Chrome built-in Prompt API (`LanguageModel.availability()` / `LanguageModel.create()` / `prompt()`), returning `Unavailable` when absent.
  - **C++ / Desktop (`nv::ai::CallbackAiHost`)**: Pluggable callback host for Windows, Linux, and macOS C++ shells.
  - **Dart (`nativeview_ai_dart`)**: Direct-FFI `DartAiHost` and `AiPlatformAdapter` wrapper.
- **Cloud & local HTTP LLMs (`GenAiProvider`, `genai` feature on non-wasm32 targets)**:
  - OpenAI, Anthropic, Gemini, DeepSeek, Groq, and other providers resolved through standard environment variables (`OPENAI_API_KEY`, `ANTHROPIC_API_KEY`, `GEMINI_API_KEY`).
  - Local Ollama (`GenAiProvider::ollama("llama3.2")`).
  - Custom OpenAI-compatible servers such as LM Studio, vLLM, and OpenRouter (`GenAiProvider::openai_compatible(base_url, api_key, model)`).
- **Offline on-device models (`OfflineModelProvider`, `OfflineModelRuntime`)**:
  - Runtime-agnostic local model descriptor (`OfflineModelSpec`) with an optional `executorch` Cargo feature for `.pte` bundles.
- **Heuristic smart replies (`HeuristicSmartReplyProvider`)**:
  - Instant, zero-dependency offline fallback for common conversational patterns (choices, scheduling, yes/no questions, greetings, thanks, apologies).

## Quick Start

### Default smart-reply chain (Native OS -> Heuristic fallback)

```rust
use nativeview_ai::{AiProvider, AiRouter, SmartReplyEntry, SmartReplyRequest};

async fn suggest(entries: Vec<SmartReplyEntry>) {
    let router = AiRouter::default_smart_reply();
    let req = SmartReplyRequest::new(entries)
        .with_max_suggestions(3)
        .with_tone_hint("casual");

    if let Ok(suggestions) = router.suggest_replies(req).await {
        for s in suggestions {
            println!("{}", s.text);
        }
    }
}
```

### Multi-provider routing with `GenAiProvider` and custom providers

```rust
use nativeview_ai::{
    AiGenerationRequest, AiProvider, AiRouter, FallbackPolicy, GenAiProvider,
};

async fn generate_text() {
    let router = AiRouter::new()
        .with_fallback_policy(FallbackPolicy::OnAnyBackendError)
        .with_native_os()
        .with_provider(GenAiProvider::ollama("llama3.2"))
        .with_provider(GenAiProvider::new("gpt-4o-mini"))
        .with_heuristic_fallback();

    let req = AiGenerationRequest::prompt("Summarize the release notes in two bullets.")
        .with_system_prompt("Be concise.")
        .with_max_tokens(120)
        .with_temperature(0.3);

    let response = router.generate(req).await;
    println!("{response:?}");
}
```

### Custom OpenAI-compatible endpoint or closure provider

```rust
use nativeview_ai::{AiGenerationResponse, FnAiProvider, GenAiProvider};

let lm_studio = GenAiProvider::openai_compatible(
    "http://127.0.0.1:1234/v1",
    "lm-studio",
    "qwen2.5-7b-instruct",
);

let custom = FnAiProvider::new("echo", |req| {
    let text = req.messages.last().map(|m| m.content).unwrap_or_default();
    Ok(AiGenerationResponse {
        text,
        model: "echo".into(),
        finish_reason: Some("stop".into()),
    })
});
```

## Cargo Features

- `spec` (default): Direct-FFI specification types, `AiProvider`, `AiRouter`, `NativeOsAiProvider`, `OfflineModelProvider`, and `HeuristicSmartReplyProvider`.
- `genai` (default on non-wasm32 targets): enables `GenAiProvider` backed by the `genai` crate.
- `executorch` (opt-in on non-wasm32 targets): enables `offline::executorch_runtime::ExecuTorchRuntime` without requiring `libexecutorch` on default builds.
