//! Cloud and local HTTP LLM [`AiProvider`](nativeview_ai::AiProvider) for [`nativeview_ai`], backed by the
//! [`genai`](https://crates.io/crates/genai) crate (non-`wasm32` targets).
//!
//! [`GenAiProvider`] plugs OpenAI, Anthropic, Gemini, DeepSeek, Groq, xAI, a local Ollama server,
//! or any OpenAI-compatible endpoint (LM Studio, vLLM, OpenRouter) into an
//! [`nativeview_ai::AiRouter`] fallback chain next to the on-device providers of `nativeview-ai`.
//! It lives in its own crate because the HTTP/JSON client stack it pulls in (`reqwest`, `serde_json`)
//! has no place in the capability module itself; apps that only use on-device engines never build it.
//!
//! **Rust-only crate:** `nativeview-ai-genai` is a Rust `AiProvider` plugin for non-`wasm32` Rust
//! targets and ships no standalone Swift, Kotlin, Dart, C++, or TypeScript client bindings.
//! Multi-language apps invoke AI generation through the
//! [`nativeview-ai`](https://nativeview.org/docs/modules/ai) SDK (`AiClient`).
//!
//! ## Providers and locality
//!
//! - **Cloud models ([`GenAiProvider::new`])** resolve the provider from the model name and read
//!   its standard API key variable (`OPENAI_API_KEY`, `ANTHROPIC_API_KEY`, `GEMINI_API_KEY`, ...).
//!   They report `on_device = false` and `supports_remote = true`.
//! - **Local Ollama ([`GenAiProvider::ollama`])** targets [`DEFAULT_OLLAMA_ENDPOINT`] and reports
//!   `on_device = true` and `supports_remote = false`.
//! - **OpenAI-compatible servers ([`GenAiProvider::openai_compatible`])**: loopback URLs report
//!   `on_device = true`; remote gateways report `supports_remote = true`, so
//!   [`nativeview_ai::AiLocality`] policies route them correctly.
//!
//! ```rust
//! use nativeview_ai::{AiGenerationRequest, AiProvider, AiRouter, FallbackPolicy};
//! use nativeview_ai_genai::GenAiProvider;
//!
//! let ollama = GenAiProvider::ollama("llama3.2");
//! assert!(ollama.capabilities().on_device);
//! assert!(!ollama.capabilities().supports_remote);
//!
//! let lm_studio = GenAiProvider::openai_compatible(
//!     "http://127.0.0.1:1234/v1",
//!     "lm-studio",
//!     "qwen2.5-7b-instruct",
//! );
//! assert!(lm_studio.capabilities().on_device);
//!
//! let router = AiRouter::new()
//!     .with_fallback_policy(FallbackPolicy::OnAnyBackendError)
//!     .with_native_os()
//!     .with_provider(ollama)
//!     .with_provider(GenAiProvider::new("gpt-4o-mini"))
//!     .with_heuristic_fallback();
//!
//! let request = AiGenerationRequest::prompt("Summarize the release notes in two bullets.")
//!     .with_system_prompt("Be concise.")
//!     .with_max_tokens(120);
//! # let _ = (router, request);
//! ```

#![cfg_attr(docsrs, feature(doc_cfg))]
#![warn(missing_docs)]
#![cfg(not(target_arch = "wasm32"))]

use genai::adapter::AdapterKind;
use genai::chat::{ChatMessage, ChatOptions, ChatRequest};
use genai::resolver::{AuthData, Endpoint, ServiceTargetResolver};
use genai::{Client, ModelIden, ServiceTarget};
use nativeview_ai::{
    AiAvailability, AiCapabilities, AiError, AiGenerationRequest, AiGenerationResponse,
    AiMessageRole, AiProvider, BoxFuture,
};

/// Default localhost endpoint for Ollama's OpenAI-compatible/native API.
pub const DEFAULT_OLLAMA_ENDPOINT: &str = "http://localhost:11434/v1/";

/// Configuration snapshot describing how a [`GenAiProvider`] connects to its model endpoint.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GenAiConfig {
    /// Model identifier passed to `genai` (e.g. `"gpt-4o-mini"`, `"claude-3-5-haiku-latest"`, `"llama3.2"`).
    pub model: String,
    /// Optional custom endpoint URL (set for Ollama or OpenAI-compatible servers).
    pub base_url: Option<String>,
    /// Whether this provider targets a local loopback endpoint (`on_device = true`).
    pub is_local: bool,
    /// Whether an explicit API key was supplied (vs reading provider env vars).
    pub has_explicit_api_key: bool,
}

/// Pluggable LLM provider wrapping [`genai::Client`].
///
/// Supports OpenAI, Anthropic, Gemini, Groq, DeepSeek, Ollama, and any OpenAI-compatible server
/// (LM Studio, vLLM, OpenRouter).
pub struct GenAiProvider {
    id: String,
    client: Result<Client, String>,
    config: GenAiConfig,
}

impl GenAiProvider {
    /// Creates a provider using `genai`'s default provider resolution and standard environment
    /// variables (`OPENAI_API_KEY`, `ANTHROPIC_API_KEY`, `GEMINI_API_KEY`, etc.).
    #[must_use]
    pub fn new(model: impl Into<String>) -> Self {
        let model = model.into();
        let id = format!("genai:{model}");
        let client = Client::new().map_err(|err| err.to_string());
        Self {
            id,
            client,
            config: GenAiConfig {
                model,
                base_url: None,
                is_local: false,
                has_explicit_api_key: false,
            },
        }
    }

    /// Creates a provider targeting a local Ollama server (`http://localhost:11434/v1/`).
    #[must_use]
    pub fn ollama(model: impl Into<String>) -> Self {
        Self::ollama_at(DEFAULT_OLLAMA_ENDPOINT, model)
    }

    /// Creates a provider targeting an Ollama server at a custom `base_url`.
    #[must_use]
    pub fn ollama_at(base_url: impl Into<String>, model: impl Into<String>) -> Self {
        let model = model.into();
        let base_url = ensure_trailing_slash(base_url.into());
        let id = format!("genai:ollama:{model}");
        let endpoint_url = base_url.clone();
        let model_name = model.clone();

        let resolver = ServiceTargetResolver::from_resolver_fn(
            move |mut target: ServiceTarget| -> genai::resolver::Result<ServiceTarget> {
                target.endpoint = Endpoint::from_owned(endpoint_url.clone());
                target.auth = AuthData::from_single("ollama");
                target.model = ModelIden::new(AdapterKind::Ollama, model_name.clone());
                Ok(target)
            },
        );
        let client = Client::builder()
            .with_service_target_resolver(resolver)
            .build()
            .map_err(|err| err.to_string());

        Self {
            id,
            client,
            config: GenAiConfig {
                model,
                base_url: Some(base_url.clone()),
                is_local: is_loopback_url(&base_url),
                has_explicit_api_key: false,
            },
        }
    }

    /// Creates a provider targeting any OpenAI-compatible HTTP server (LM Studio, vLLM,
    /// OpenRouter, Together, etc.).
    #[must_use]
    pub fn openai_compatible(
        base_url: impl Into<String>,
        api_key: impl Into<String>,
        model: impl Into<String>,
    ) -> Self {
        let model = model.into();
        let base_url = ensure_trailing_slash(base_url.into());
        let api_key = api_key.into();
        let is_local = is_loopback_url(&base_url);
        let has_explicit_api_key = !api_key.is_empty();
        let id = format!("genai:openai-compat:{model}");

        let endpoint_url = base_url.clone();
        let key_clone = api_key;
        let model_name = model.clone();

        let resolver = ServiceTargetResolver::from_resolver_fn(
            move |mut target: ServiceTarget| -> genai::resolver::Result<ServiceTarget> {
                target.endpoint = Endpoint::from_owned(endpoint_url.clone());
                target.auth = if key_clone.is_empty() {
                    AuthData::None
                } else {
                    AuthData::from_single(key_clone.clone())
                };
                target.model = ModelIden::new(AdapterKind::OpenAI, model_name.clone());
                Ok(target)
            },
        );
        let client = Client::builder()
            .with_service_target_resolver(resolver)
            .build()
            .map_err(|err| err.to_string());

        Self {
            id,
            client,
            config: GenAiConfig {
                model,
                base_url: Some(base_url),
                is_local,
                has_explicit_api_key,
            },
        }
    }

    /// Returns the provider's configuration snapshot.
    #[must_use]
    pub const fn config(&self) -> &GenAiConfig {
        &self.config
    }
}

impl AiProvider for GenAiProvider {
    fn id(&self) -> &str {
        &self.id
    }

    fn capabilities(&self) -> AiCapabilities {
        AiCapabilities {
            on_device: self.config.is_local,
            supports_remote: !self.config.is_local,
            supports_text_generation: true,
            supports_smart_reply: true,
            supports_streaming: false,
            backend_name: self.id.clone(),
        }
    }

    fn availability(&self) -> BoxFuture<'_, AiAvailability> {
        let available = self.client.is_ok()
            && (self.config.is_local
                || self.config.has_explicit_api_key
                || infer_env_key_present(&self.config.model));
        Box::pin(async move {
            if available {
                AiAvailability::Available
            } else {
                AiAvailability::Unavailable
            }
        })
    }

    fn generate(
        &self,
        req: AiGenerationRequest,
    ) -> BoxFuture<'_, Result<AiGenerationResponse, AiError>> {
        Box::pin(async move {
            let client = self
                .client
                .as_ref()
                .map_err(|err| AiError::Backend(err.clone()))?;

            let (chat_req, options) = to_chat_request(req);

            let resp = client
                .exec_chat(&self.config.model, chat_req, Some(&options))
                .await
                .map_err(|err| AiError::Backend(err.to_string()))?;

            let text = resp.first_text().unwrap_or_default().to_owned();
            let finish_reason = resp.stop_reason.as_ref().map(|r| r.raw().to_owned());
            let model = resp.provider_model_iden.model_name.to_string();

            Ok(AiGenerationResponse {
                text,
                model,
                finish_reason,
            })
        })
    }
}

/// Maps an [`AiGenerationRequest`] onto the `genai` chat request and sampling options
/// [`GenAiProvider`] sends.
#[must_use]
pub fn to_chat_request(req: AiGenerationRequest) -> (ChatRequest, ChatOptions) {
    let messages = req
        .messages
        .into_iter()
        .map(|msg| match msg.role {
            AiMessageRole::System => ChatMessage::system(msg.content),
            AiMessageRole::User => ChatMessage::user(msg.content),
            AiMessageRole::Assistant => ChatMessage::assistant(msg.content),
        })
        .collect::<Vec<_>>();
    let mut chat_req = ChatRequest::new(messages);
    if let Some(system_prompt) = req.system_prompt {
        chat_req = chat_req.with_system(system_prompt);
    }
    let mut options = ChatOptions::default();
    if let Some(max_tokens) = req.max_tokens {
        options = options.with_max_tokens(max_tokens);
    }
    if let Some(temperature) = req.temperature {
        options = options.with_temperature(f64::from(temperature));
    }
    (chat_req, options)
}

fn ensure_trailing_slash(mut url: String) -> String {
    if !url.ends_with('/') {
        url.push('/');
    }
    url
}

use nativeview_abi::num::starts_with_ignore_ascii_case as starts_with_ascii_ci;

/// Returns whether `url` targets this machine (`localhost`, `127.0.0.1`, or `[::1]`), which is
/// how [`GenAiProvider`] classifies an endpoint as on-device.
#[must_use]
pub fn is_loopback_url(url: &str) -> bool {
    let Some((_, after_scheme)) = url.split_once("://") else {
        return false;
    };
    let authority = after_scheme
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("");
    let host_port = authority
        .rsplit_once('@')
        .map_or(authority, |(_, hp)| hp);
    if let Some(rest) = host_port.strip_prefix("[::1]") {
        return rest.is_empty() || rest.starts_with(':');
    }
    let host = host_port.split(':').next().unwrap_or("");
    host.eq_ignore_ascii_case("localhost") || host == "127.0.0.1"
}

/// Checks whether the standard API key environment variable for `model` is set and non-empty.
fn infer_env_key_present(model: &str) -> bool {
    let candidates: &[&str] =
        if starts_with_ascii_ci(model, "claude") || starts_with_ascii_ci(model, "anthropic::") {
            &["ANTHROPIC_API_KEY"]
        } else if starts_with_ascii_ci(model, "gemini") {
            &["GEMINI_API_KEY"]
        } else if starts_with_ascii_ci(model, "deepseek") {
            &["DEEPSEEK_API_KEY"]
        } else if starts_with_ascii_ci(model, "grok") || starts_with_ascii_ci(model, "xai::") {
            &["XAI_API_KEY"]
        } else if starts_with_ascii_ci(model, "groq::") {
            &["GROQ_API_KEY"]
        } else if starts_with_ascii_ci(model, "ollama::") {
            return true;
        } else {
            &["OPENAI_API_KEY"]
        };

    candidates
        .iter()
        .any(|var| std::env::var(var).is_ok_and(|v| !v.trim().is_empty()))
}
