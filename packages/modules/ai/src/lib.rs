//! Universal pluggable AI capability module (`SLOT_AI`, Direct-FFI `interface_id = 0x0024`).
//!
//! `nativeview-ai` unifies on-device OS AI engines, cloud/local HTTP LLM providers, offline
//! on-device model runtimes, and zero-dependency heuristic fallbacks behind one object-safe
//! [`AiProvider`] trait and ordered [`AiRouter`] fallback chain:
//!
//! - **Native OS bridge** ([`NativeOsAiProvider`]): bridges to the Direct-FFI [`AiSpec`] host
//!   service implemented per platform (Apple `FoundationModels`, Android `TextClassificationManager`
//!   smart replies, Browser Chrome Prompt API `LanguageModel`, C++ desktop callbacks, Dart).
//! - **Cloud & local HTTP LLMs** ([`GenAiProvider`], `genai` feature on non-wasm32 targets):
//!   wraps `genai::Client` for OpenAI, Anthropic, Gemini, Ollama, and custom OpenAI-compatible
//!   endpoints (LM Studio, vLLM, OpenRouter).
//! - **Offline on-device models** ([`OfflineModelProvider`], [`OfflineModelRuntime`]): runtime-agnostic
//!   abstraction for local `.pte`/weights models with an optional `executorch` feature hook.
//! - **Heuristic smart replies** ([`HeuristicSmartReplyProvider`]): instant, zero-dependency
//!   offline contextual reply suggestions when no LLM or OS AI engine is available.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![warn(missing_docs)]

/// Direct-FFI hybrid specification for the `Ai` host service.
pub mod spec;
/// Object-safe [`AiProvider`] trait, prompt/parsing helpers, and closure adapter.
pub mod provider;
/// Ordered fallback chain routing across multiple [`AiProvider`] backends.
pub mod router;
/// Direct-FFI bridge ([`NativeOsAiProvider`]) and deterministic in-memory test backend.
pub mod native;
/// Instant zero-dependency offline contextual smart reply provider.
pub mod heuristic;
/// Offline on-device model specification, runtime trait, and optional ExecuTorch wiring.
pub mod offline;
/// Cloud and local HTTP LLM provider powered by `genai` (non-wasm32 targets).
#[cfg(all(feature = "genai", not(target_arch = "wasm32")))]
pub mod genai_provider;

use std::fmt;

use nativeview_abi::NvModStatus;
use nativeview_host_services::{ServiceSlot, ServiceSlotId, SLOT_AI};

#[cfg(all(feature = "genai", not(target_arch = "wasm32")))]
pub use genai_provider::{GenAiConfig, GenAiProvider};
pub use heuristic::HeuristicSmartReplyProvider;
pub use native::{MemoryAiBackend, NativeOsAiProvider};
pub use offline::{OfflineModelProvider, OfflineModelRuntime, OfflineModelSpec};
pub use provider::{
    format_smart_reply_prompt, parse_smart_reply_lines, AiProvider, BoxFuture, FnAiProvider,
};
pub use router::{AiRouter, FallbackPolicy};
pub use spec::{
    box_ai_host_ops, AiAsyncBackend, AiAvailability, AiBackend, AiCapabilities,
    AiGenerationRequest, AiGenerationResponse, AiLocality, AiMessage, AiMessageRole,
    AiProvider as SpecAiProvider, AiService, DirectAiClient, NvModAiHostOps, SmartReplyEntry,
    SmartReplyRequest, SmartReplySuggestion, NV_MOD_AI_SCHEMA_HASH, NV_MOD_AI_SERVICE_ID,
};

/// Wire method ID for [`AiBackend::availability`].
pub const METHOD_AVAILABILITY: u32 = spec::NV_MOD_AI_METHOD_AVAILABILITY;
/// Wire method ID for [`AiBackend::capabilities`].
pub const METHOD_CAPABILITIES: u32 = spec::NV_MOD_AI_METHOD_CAPABILITIES;
/// Wire method ID for [`AiAsyncBackend::generate_text`].
pub const METHOD_GENERATE_TEXT: u32 = spec::NV_MOD_AI_METHOD_GENERATE_TEXT;
/// Wire method ID for [`AiAsyncBackend::suggest_replies`].
pub const METHOD_SUGGEST_REPLIES: u32 = spec::NV_MOD_AI_METHOD_SUGGEST_REPLIES;

impl ServiceSlot for AiService {
    const SLOT: ServiceSlotId = SLOT_AI;
}

/// Unified error type returned by [`AiProvider`] implementations and [`AiRouter`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AiError {
    /// The provider is temporarily unavailable (disabled, missing API key, asset not ready).
    Unavailable(String),
    /// The requested operation or backend is unsupported on this runtime or platform.
    Unsupported(String),
    /// One or more request parameters are invalid (empty prompt, out-of-range temperature, etc.).
    InvalidRequest(String),
    /// The request was cancelled before completion.
    Cancelled,
    /// Network, IPC, or provider execution error.
    Backend(String),
    /// Direct-FFI host status code returned by the native bridge.
    HostStatus(NvModStatus),
}

impl AiError {
    /// Returns `true` when this error indicates the provider cannot serve the request because it
    /// is unavailable or unsupported (triggering fallback in [`AiRouter`]).
    #[must_use]
    pub const fn is_fallback_eligible(&self) -> bool {
        matches!(
            self,
            Self::Unavailable(_)
                | Self::Unsupported(_)
                | Self::HostStatus(NvModStatus::Unsupported | NvModStatus::NotFound)
        )
    }

    /// Maps this error into a canonical [`NvModStatus`].
    #[must_use]
    pub const fn status(&self) -> NvModStatus {
        match self {
            Self::Unavailable(_) => NvModStatus::NotFound,
            Self::Unsupported(_) => NvModStatus::Unsupported,
            Self::InvalidRequest(_) => NvModStatus::InvalidArg,
            Self::Cancelled => NvModStatus::Cancelled,
            Self::Backend(_) => NvModStatus::InternalError,
            Self::HostStatus(st) => *st,
        }
    }
}

impl From<NvModStatus> for AiError {
    fn from(status: NvModStatus) -> Self {
        match status {
            NvModStatus::Unsupported => Self::Unsupported("native AI host unsupported".into()),
            NvModStatus::NotFound => Self::Unavailable("native AI host unavailable".into()),
            NvModStatus::InvalidArg => Self::InvalidRequest("invalid AI request".into()),
            NvModStatus::Cancelled => Self::Cancelled,
            other => Self::HostStatus(other),
        }
    }
}

impl fmt::Display for AiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unavailable(msg) => write!(f, "AI provider unavailable: {msg}"),
            Self::Unsupported(msg) => write!(f, "AI capability unsupported: {msg}"),
            Self::InvalidRequest(msg) => write!(f, "invalid AI request: {msg}"),
            Self::Cancelled => f.write_str("AI request cancelled"),
            Self::Backend(msg) => write!(f, "AI backend error: {msg}"),
            Self::HostStatus(st) => write!(f, "AI host status error ({st:?})"),
        }
    }
}

impl std::error::Error for AiError {}

impl AiMessage {
    /// Creates a system message.
    #[must_use]
    pub fn system(content: impl Into<String>) -> Self {
        Self {
            role: AiMessageRole::System,
            content: content.into(),
            sender: None,
            timestamp_ms: None,
        }
    }

    /// Creates a user message.
    #[must_use]
    pub fn user(content: impl Into<String>) -> Self {
        Self {
            role: AiMessageRole::User,
            content: content.into(),
            sender: None,
            timestamp_ms: None,
        }
    }

    /// Creates an assistant message.
    #[must_use]
    pub fn assistant(content: impl Into<String>) -> Self {
        Self {
            role: AiMessageRole::Assistant,
            content: content.into(),
            sender: None,
            timestamp_ms: None,
        }
    }

    /// Attaches a sender display name or identifier.
    #[must_use]
    pub fn with_sender(mut self, sender: impl Into<String>) -> Self {
        self.sender = Some(sender.into());
        self
    }

    /// Attaches a Unix timestamp in milliseconds.
    #[must_use]
    pub const fn with_timestamp_ms(mut self, timestamp_ms: i64) -> Self {
        self.timestamp_ms = Some(timestamp_ms);
        self
    }
}

impl AiGenerationRequest {
    /// Creates a single-turn user prompt request.
    #[must_use]
    pub fn prompt(user_prompt: impl Into<String>) -> Self {
        Self {
            system_prompt: None,
            messages: vec![AiMessage::user(user_prompt)],
            max_tokens: None,
            temperature: None,
            locality: None,
        }
    }

    /// Creates a request from an explicit message history.
    #[must_use]
    pub const fn from_messages(messages: Vec<AiMessage>) -> Self {
        Self {
            system_prompt: None,
            messages,
            max_tokens: None,
            temperature: None,
            locality: None,
        }
    }

    /// Sets the system prompt.
    #[must_use]
    pub fn with_system_prompt(mut self, system_prompt: impl Into<String>) -> Self {
        self.system_prompt = Some(system_prompt.into());
        self
    }

    /// Sets the maximum output token budget.
    #[must_use]
    pub const fn with_max_tokens(mut self, max_tokens: u32) -> Self {
        self.max_tokens = Some(max_tokens);
        self
    }

    /// Sets the sampling temperature.
    #[must_use]
    pub const fn with_temperature(mut self, temperature: f32) -> Self {
        self.temperature = Some(temperature);
        self
    }

    /// Sets the locality constraint for this request.
    #[must_use]
    pub const fn with_locality(mut self, locality: AiLocality) -> Self {
        self.locality = Some(locality);
        self
    }
}

impl SmartReplyEntry {
    /// Creates an incoming (non-self) message entry.
    #[must_use]
    pub fn incoming(
        sender_id: impl Into<String>,
        text: impl Into<String>,
        sent_at_unix_ms: i64,
    ) -> Self {
        Self {
            sender_id: sender_id.into(),
            sender_name: None,
            text: text.into(),
            is_self: false,
            sent_at_unix_ms,
        }
    }

    /// Creates an outgoing (local user) message entry.
    #[must_use]
    pub fn outgoing(
        sender_id: impl Into<String>,
        text: impl Into<String>,
        sent_at_unix_ms: i64,
    ) -> Self {
        Self {
            sender_id: sender_id.into(),
            sender_name: None,
            text: text.into(),
            is_self: true,
            sent_at_unix_ms,
        }
    }

    /// Attaches a human-readable sender name.
    #[must_use]
    pub fn with_sender_name(mut self, name: impl Into<String>) -> Self {
        self.sender_name = Some(name.into());
        self
    }
}

impl SmartReplyRequest {
    /// Creates a smart reply request with default `max_suggestions = 3`.
    #[must_use]
    pub const fn new(entries: Vec<SmartReplyEntry>) -> Self {
        Self {
            entries,
            max_suggestions: 3,
            tone_hint: None,
            locality: None,
        }
    }

    /// Sets the maximum number of suggestions to return.
    #[must_use]
    pub const fn with_max_suggestions(mut self, max_suggestions: u8) -> Self {
        self.max_suggestions = max_suggestions;
        self
    }

    /// Sets an optional tone hint (e.g. `"casual"`, `"concise"`, `"formal"`).
    #[must_use]
    pub fn with_tone_hint(mut self, tone_hint: impl Into<String>) -> Self {
        self.tone_hint = Some(tone_hint.into());
        self
    }

    /// Sets the locality constraint for this request.
    #[must_use]
    pub const fn with_locality(mut self, locality: AiLocality) -> Self {
        self.locality = Some(locality);
        self
    }
}

#[cfg(doctest)]
mod mdx_doctests {
    #[doc = include_str!("../docs/index.mdx")]
    mod index {}
    #[doc = include_str!("../docs/getting-started.mdx")]
    mod getting_started {}
    #[doc = include_str!("../docs/providers-and-locality.mdx")]
    mod providers_and_locality {}
}
