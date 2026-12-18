//! Object-safe [`AiProvider`] trait, smart-reply prompt/response helpers, and [`FnAiProvider`].

use std::future::Future;
use std::pin::Pin;

use crate::spec::{
    AiAvailability, AiCapabilities, AiGenerationRequest, AiGenerationResponse, SmartReplyRequest,
    SmartReplySuggestion,
};
use crate::AiError;

/// Object-safe boxed future returned by [`AiProvider`] methods.
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Default maximum suggestions when `SmartReplyRequest::max_suggestions == 0`.
const DEFAULT_MAX_SUGGESTIONS: usize = 3;
/// Hard cap on parsed smart reply suggestions per request.
const HARD_MAX_SUGGESTIONS: usize = 8;
/// Maximum character length of a single parsed smart reply suggestion.
const MAX_SUGGESTION_CHARS: usize = 80;

/// Universal object-safe AI provider trait (`Arc<dyn AiProvider>`).
///
/// Every AI engine — native OS bridges, cloud/local HTTP models (`nativeview-ai-genai`), offline
/// ExecuTorch runtimes, custom closures, and [`crate::AiRouter`] itself — implements this trait.
pub trait AiProvider: Send + Sync {
    /// Stable identifier for this provider instance (e.g. `"native-os"`, `"genai:gpt-4o-mini"`).
    fn id(&self) -> &str;

    /// Static capability metadata reported by this provider.
    fn capabilities(&self) -> AiCapabilities;

    /// Returns `true` when this provider relies on the OS keyboard's native suggestion UI
    /// (such as Apple Intelligence on iOS 18.4+ `UIConversationContext`) so UI layers can avoid
    /// rendering a duplicate suggestion strip in `Auto` mode.
    fn prefers_native_os_keyboard(&self) -> bool {
        false
    }

    /// Queries current runtime availability without executing inference.
    fn availability(&self) -> BoxFuture<'_, AiAvailability>;

    /// Runs text generation for the supplied conversation request.
    fn generate(&self, req: AiGenerationRequest) -> BoxFuture<'_, Result<AiGenerationResponse, AiError>>;

    /// Suggests short contextual replies for a conversation history.
    ///
    /// The default implementation formats a concise prompt via [`format_smart_reply_prompt`],
    /// delegates to [`Self::generate`], and parses clean reply lines via
    /// [`parse_smart_reply_lines`]. Providers with dedicated smart-reply APIs (such as Android
    /// `TextClassificationManager` or [`crate::HeuristicSmartReplyProvider`]) override this.
    fn suggest_replies(
        &self,
        req: SmartReplyRequest,
    ) -> BoxFuture<'_, Result<Vec<SmartReplySuggestion>, AiError>> {
        Box::pin(async move {
            let limit = effective_suggestion_limit(req.max_suggestions);
            let Some(gen_req) = format_smart_reply_prompt(&req) else {
                return Ok(Vec::new());
            };
            let resp = self.generate(gen_req).await?;
            Ok(parse_smart_reply_lines(&resp.text, limit))
        })
    }
}

/// Normalizes `max_suggestions` into a bounded positive count (`1..=8`).
#[must_use]
pub(crate) fn effective_suggestion_limit(max_suggestions: u8) -> usize {
    let raw = if max_suggestions == 0 {
        DEFAULT_MAX_SUGGESTIONS
    } else {
        usize::from(max_suggestions)
    };
    raw.min(HARD_MAX_SUGGESTIONS)
}

/// Formats a [`SmartReplyRequest`] into a concise [`AiGenerationRequest`] suitable for any
/// instruction-following language model.
///
/// Returns `None` when the conversation has no non-empty messages.
#[must_use]
pub fn format_smart_reply_prompt(req: &SmartReplyRequest) -> Option<AiGenerationRequest> {
    let non_empty: Vec<_> = req
        .entries
        .iter()
        .filter(|e| !e.text.trim().is_empty())
        .collect();
    if non_empty.is_empty() {
        return None;
    }

    let limit = effective_suggestion_limit(req.max_suggestions);
    let tone = req
        .tone_hint
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("natural and concise");

    let system_prompt = format!(
        "You suggest short chat replies for the local user (\"Me\"). \
         Return exactly {limit} distinct, ready-to-send replies, one per line, \
         with no numbering, bullets, quotes, or commentary. Keep each reply under 10 words \
         and use a {tone} tone."
    );

    // Keep only the most recent 10 turns so prompts stay compact for small on-device models.
    let start = non_empty.len().saturating_sub(10);
    let mut transcript = String::from("Conversation:\n");
    for entry in &non_empty[start..] {
        let label = if entry.is_self {
            "Me"
        } else {
            entry
                .sender_name
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(entry.sender_id.as_str())
        };
        transcript.push_str(label);
        transcript.push_str(": ");
        transcript.push_str(entry.text.trim());
        transcript.push('\n');
    }
    transcript.push_str("\nSuggested replies for Me:");

    let mut gen_req = AiGenerationRequest::prompt(transcript)
        .with_system_prompt(system_prompt)
        .with_max_tokens(128)
        .with_temperature(0.4);
    if let Some(locality) = req.locality {
        gen_req = gen_req.with_locality(locality);
    }
    Some(gen_req)
}

/// Parses raw model output into deduplicated, clean [`SmartReplySuggestion`] items.
///
/// Strips common list prefixes (`1.`, `2)`, `-`, `*`, `•`), surrounding quotes, and empty lines,
/// deduplicates case-insensitively, and caps the result at `limit`.
#[must_use]
pub fn parse_smart_reply_lines(raw: &str, limit: usize) -> Vec<SmartReplySuggestion> {
    if limit == 0 {
        return Vec::new();
    }
    let mut out: Vec<SmartReplySuggestion> = Vec::with_capacity(limit.min(HARD_MAX_SUGGESTIONS));

    for line in raw.lines() {
        if out.len() >= limit {
            break;
        }
        let cleaned = clean_reply_line(line);
        if cleaned.is_empty() || cleaned.chars().count() > MAX_SUGGESTION_CHARS {
            continue;
        }
        if out
            .iter()
            .any(|existing| existing.text.eq_ignore_ascii_case(&cleaned))
        {
            continue;
        }
        out.push(SmartReplySuggestion {
            text: cleaned,
            confidence: None,
        });
    }
    out
}

fn clean_reply_line(line: &str) -> String {
    let mut s = line.trim();
    if s.is_empty() {
        return String::new();
    }

    // Strip leading bullet markers (`-`, `*`, `•`, `>`).
    loop {
        let stripped = s
            .strip_prefix('-')
            .or_else(|| s.strip_prefix('*'))
            .or_else(|| s.strip_prefix('•'))
            .or_else(|| s.strip_prefix('>'));
        match stripped {
            Some(rest) => s = rest.trim_start(),
            None => break,
        }
    }

    // Strip leading numeric list prefixes like `1. `, `2) `, `3: `.
    let digit_len = s.bytes().take_while(u8::is_ascii_digit).count();
    if digit_len > 0 && digit_len <= 2 {
        let after_digits = &s[digit_len..];
        if let Some(rest) = after_digits
            .strip_prefix('.')
            .or_else(|| after_digits.strip_prefix(')'))
            .or_else(|| after_digits.strip_prefix(':'))
            .or_else(|| after_digits.strip_prefix('-'))
        {
            s = rest.trim_start();
        }
    }

    // Strip matching surrounding quotes (`"..."` or `'...'`).
    if s.len() >= 2
        && ((s.starts_with('"') && s.ends_with('"')) || (s.starts_with('\'') && s.ends_with('\'')))
    {
        s = s[1..s.len() - 1].trim();
    }

    // Collapse internal runs of whitespace to single spaces.
    let mut normalized = String::with_capacity(s.len());
    for (idx, word) in s.split_whitespace().enumerate() {
        if idx > 0 {
            normalized.push(' ');
        }
        normalized.push_str(word);
    }
    normalized
}

/// Closure-backed [`AiProvider`] adapter for custom logic, mocks, and rapid prototyping.
pub struct FnAiProvider<F> {
    id: String,
    capabilities: AiCapabilities,
    availability: AiAvailability,
    handler: F,
}

impl<F> FnAiProvider<F>
where
    F: Fn(AiGenerationRequest) -> Result<AiGenerationResponse, AiError> + Send + Sync,
{
    /// Creates a new closure-backed provider with default available text + smart reply capabilities.
    #[must_use]
    pub fn new(id: impl Into<String>, handler: F) -> Self {
        let id = id.into();
        let capabilities = AiCapabilities {
            on_device: false,
            supports_remote: true,
            supports_text_generation: true,
            supports_smart_reply: true,
            supports_streaming: false,
            backend_name: id.clone(),
        };
        Self {
            id,
            capabilities,
            availability: AiAvailability::Available,
            handler,
        }
    }

    /// Overrides the reported [`AiCapabilities`].
    #[must_use]
    pub fn with_capabilities(mut self, capabilities: AiCapabilities) -> Self {
        self.capabilities = capabilities;
        self
    }

    /// Overrides the reported [`AiAvailability`].
    #[must_use]
    pub const fn with_availability(mut self, availability: AiAvailability) -> Self {
        self.availability = availability;
        self
    }
}

impl<F> AiProvider for FnAiProvider<F>
where
    F: Fn(AiGenerationRequest) -> Result<AiGenerationResponse, AiError> + Send + Sync,
{
    fn id(&self) -> &str {
        &self.id
    }

    fn capabilities(&self) -> AiCapabilities {
        self.capabilities.clone()
    }

    fn availability(&self) -> BoxFuture<'_, AiAvailability> {
        let avail = self.availability;
        Box::pin(async move { avail })
    }

    fn generate(
        &self,
        req: AiGenerationRequest,
    ) -> BoxFuture<'_, Result<AiGenerationResponse, AiError>> {
        let result = (self.handler)(req);
        Box::pin(async move { result })
    }
}
