//! Direct-FFI hybrid specification for the `Ai` host capability module (`interface_id = 0x0024`).

#[nativeview_hybrid_macros::nativeview_hybrid_spec(namespace = "ai")]
pub mod ffi {
    /// Runtime availability of an AI backend or on-device model.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum AiAvailability {
        /// The backend is ready to serve requests immediately.
        Available = 0,
        /// Model assets can be downloaded before first use.
        Downloadable = 1,
        /// Model assets are currently downloading.
        Downloading = 2,
        /// The backend is temporarily unavailable (e.g. disabled by OS settings or missing key).
        Unavailable = 3,
        /// The current OS, hardware, or runtime does not support this backend.
        Unsupported = 4,
    }

    /// Controls whether inference must stay on-device or may use remote / Private Cloud Compute models.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum AiLocality {
        /// On-device only; never send prompts off-device.
        LocalOnly = 0,
        /// Prefer on-device; fall back to Private Cloud Compute or remote if unavailable.
        PreferLocal = 1,
        /// Allow remote or Private Cloud Compute; may also use on-device.
        AllowRemote = 2,
        /// Require Private Cloud Compute or a remote model.
        RemoteOnly = 3,
    }

    /// Declared capabilities of an AI backend.
    #[nv_hybrid_struct]
    pub struct AiCapabilities {
        /// Whether inference executes locally on-device without network calls.
        pub on_device: bool,
        /// Whether inference can execute via Private Cloud Compute or a remote model endpoint.
        pub supports_remote: bool,
        /// Whether general text generation (`generate_text`) is supported.
        pub supports_text_generation: bool,
        /// Whether conversational smart reply suggestions (`suggest_replies`) are supported.
        pub supports_smart_reply: bool,
        /// Whether incremental token streaming is supported.
        pub supports_streaming: bool,
        /// Human-readable backend identifier (e.g. `"apple-foundation-models"`, `"android-text-classifier"`).
        pub backend_name: String,
    }

    /// Role of a message in a generation conversation.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum AiMessageRole {
        /// System instruction guiding assistant behavior.
        System = 0,
        /// End-user message.
        User = 1,
        /// Prior assistant response.
        Assistant = 2,
    }

    /// Single message in an [`AiGenerationRequest`].
    #[nv_hybrid_struct]
    pub struct AiMessage {
        /// Role of the message author.
        pub role: AiMessageRole,
        /// Plain-text message content.
        pub content: String,
        /// Optional sender display name or identifier.
        pub sender: Option<String>,
        /// Optional Unix timestamp in milliseconds.
        pub timestamp_ms: Option<i64>,
    }

    /// Request payload for general text generation.
    #[nv_hybrid_struct]
    pub struct AiGenerationRequest {
        /// Optional top-level system prompt prepended to the conversation.
        pub system_prompt: Option<String>,
        /// Ordered conversation messages.
        pub messages: Vec<AiMessage>,
        /// Optional upper bound on generated output tokens.
        pub max_tokens: Option<u32>,
        /// Optional sampling temperature (typically `0.0..=2.0`).
        pub temperature: Option<f32>,
        /// Optional locality constraint overriding the router's default policy.
        pub locality: Option<AiLocality>,
    }

    /// Result returned by text generation.
    #[nv_hybrid_struct]
    pub struct AiGenerationResponse {
        /// Generated text output.
        pub text: String,
        /// Identifier of the model or engine that produced the output.
        pub model: String,
        /// Optional finish reason reported by the backend (e.g. `"stop"`, `"length"`).
        pub finish_reason: Option<String>,
    }

    /// One conversation turn supplied to [`AiSpec::suggest_replies`].
    #[nv_hybrid_struct]
    pub struct SmartReplyEntry {
        /// Stable sender identifier within the conversation.
        pub sender_id: String,
        /// Optional human-readable sender name.
        pub sender_name: Option<String>,
        /// Plain-text message body.
        pub text: String,
        /// Whether this entry was sent by the local user.
        pub is_self: bool,
        /// Unix timestamp in milliseconds when the message was sent.
        pub sent_at_unix_ms: i64,
    }

    /// Request payload for contextual smart reply suggestions.
    #[nv_hybrid_struct]
    pub struct SmartReplyRequest {
        /// Chronological conversation entries (newest last).
        pub entries: Vec<SmartReplyEntry>,
        /// Maximum number of reply suggestions to return.
        pub max_suggestions: u8,
        /// Optional tone guidance (e.g. `"casual"`, `"concise"`, `"formal"`).
        pub tone_hint: Option<String>,
        /// Optional locality constraint overriding the router's default policy.
        pub locality: Option<AiLocality>,
    }

    /// Single contextual reply suggestion returned by [`AiSpec::suggest_replies`].
    #[nv_hybrid_struct]
    pub struct SmartReplySuggestion {
        /// Suggested reply text.
        pub text: String,
        /// Optional backend confidence score in `0.0..=1.0`.
        pub confidence: Option<f32>,
    }

    /// Native OS and browser AI host service (`interface_id = 0x0024`).
    #[nv_hybrid_module(
        name = "Ai",
        binding = "direct",
        impl = "host",
        interface_id = 0x0024
    )]
    pub trait AiSpec {
        /// Queries whether the platform AI host is currently available.
        fn availability(&self) -> Result<AiAvailability, NvModStatus>;
        /// Queries the capabilities exposed by the platform AI host.
        fn capabilities(&self) -> Result<AiCapabilities, NvModStatus>;
        /// Generates text for the given conversation request.
        async fn generate_text(
            &self,
            request: AiGenerationRequest,
        ) -> Result<AiGenerationResponse, NvModStatus>;
        /// Suggests short contextual replies for a conversation history.
        async fn suggest_replies(
            &self,
            request: SmartReplyRequest,
        ) -> Result<Vec<SmartReplySuggestion>, NvModStatus>;
    }
}

pub use ffi::*;
