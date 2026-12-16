//! Zero-dependency, instant offline contextual smart reply provider.
//!
//! Analyzes the latest incoming (non-self) message in a conversation to produce sensible,
//! concise reply suggestions even when no API keys, network access, or on-device LLM are present.

use crate::provider::{effective_suggestion_limit, AiProvider, BoxFuture};
use crate::spec::{
    AiAvailability, AiCapabilities, AiGenerationRequest, AiGenerationResponse, SmartReplyRequest,
    SmartReplySuggestion,
};
use crate::AiError;

/// Always-available offline smart reply provider using deterministic linguistic heuristics.
#[derive(Debug, Default, Clone, Copy)]
pub struct HeuristicSmartReplyProvider;

impl HeuristicSmartReplyProvider {
    /// Creates a new [`HeuristicSmartReplyProvider`].
    #[must_use]
    pub const fn new() -> Self {
        Self
    }

    /// Synchronously computes smart reply suggestions for `req`.
    #[must_use]
    pub fn suggest_sync(&self, req: &SmartReplyRequest) -> Vec<SmartReplySuggestion> {
        let limit = effective_suggestion_limit(req.max_suggestions);
        let Some(last) = req.entries.iter().rev().find(|e| !e.text.trim().is_empty()) else {
            return Vec::new();
        };

        // Do not suggest replies when the local user already sent the most recent message.
        if last.is_self {
            return Vec::new();
        }

        let raw = last.text.trim();

        // 1. Explicit "A or B" choice questions.
        if let Some(choices) = extract_or_choices(raw) {
            return finish_suggestions(choices, limit, 0.82);
        }

        // 2. Gratitude / thanks.
        if contains_any_ascii_ci(raw, &["thank", "thanks", "thx", "appreciate", "ty!"])
            || raw.eq_ignore_ascii_case("ty")
        {
            return finish_suggestions(
                vec![
                    "You're welcome!".into(),
                    "Anytime!".into(),
                    "Happy to help!".into(),
                ],
                limit,
                0.85,
            );
        }

        // 3. Apologies.
        if contains_any_ascii_ci(raw, &["sorry", "apologize", "my bad", "excuse me"]) {
            return finish_suggestions(
                vec![
                    "No worries!".into(),
                    "All good!".into(),
                    "Don't worry about it.".into(),
                ],
                limit,
                0.80,
            );
        }

        // 4. Scheduling, meals, meetings, and time coordination.
        if contains_any_ascii_ci(
            raw,
            &[
                "lunch", "dinner", "coffee", "breakfast", "meet", "meeting", "call", "sync",
                "tomorrow", "tonight", "today at", "what time", "when are", "free at", "schedule",
                "calendar",
            ],
        ) {
            return finish_suggestions(
                vec![
                    "Sounds good, works for me!".into(),
                    "Let's do it — what time?".into(),
                    "Can we push it a bit later?".into(),
                ],
                limit,
                0.78,
            );
        }

        // 5. Greetings / check-ins.
        if is_greeting(raw) {
            return finish_suggestions(
                vec![
                    "Hey! Doing well, you?".into(),
                    "Hi there!".into(),
                    "Hey, what's up?".into(),
                ],
                limit,
                0.82,
            );
        }

        // 6. Yes / no questions.
        if is_yes_no_question(raw) {
            return finish_suggestions(
                vec![
                    "Yes, sounds good!".into(),
                    "Not right now, sorry.".into(),
                    "Let me check and get back to you.".into(),
                ],
                limit,
                0.74,
            );
        }

        // 7. General questions.
        if raw.ends_with('?') {
            return finish_suggestions(
                vec![
                    "Let me check and get back to you.".into(),
                    "Good question — one sec.".into(),
                    "I think so!".into(),
                ],
                limit,
                0.65,
            );
        }

        // 8. Statements / updates.
        finish_suggestions(
            vec![
                "Sounds good!".into(),
                "Got it, thanks!".into(),
                "On it!".into(),
            ],
            limit,
            0.60,
        )
    }
}

impl AiProvider for HeuristicSmartReplyProvider {
    fn id(&self) -> &str {
        "heuristic-smart-reply"
    }

    fn capabilities(&self) -> AiCapabilities {
        AiCapabilities {
            on_device: true,
            supports_remote: false,
            supports_text_generation: false,
            supports_smart_reply: true,
            supports_streaming: false,
            backend_name: "heuristic-smart-reply".into(),
        }
    }

    fn availability(&self) -> BoxFuture<'_, AiAvailability> {
        Box::pin(async { AiAvailability::Available })
    }

    fn generate(
        &self,
        _req: AiGenerationRequest,
    ) -> BoxFuture<'_, Result<AiGenerationResponse, AiError>> {
        Box::pin(async {
            Err(AiError::Unsupported(
                "HeuristicSmartReplyProvider only supports smart replies".into(),
            ))
        })
    }

    fn suggest_replies(
        &self,
        req: SmartReplyRequest,
    ) -> BoxFuture<'_, Result<Vec<SmartReplySuggestion>, AiError>> {
        let out = self.suggest_sync(&req);
        Box::pin(async move { Ok(out) })
    }
}

fn finish_suggestions(
    texts: Vec<String>,
    limit: usize,
    base_confidence: f32,
) -> Vec<SmartReplySuggestion> {
    texts
        .into_iter()
        .take(limit)
        .enumerate()
        .map(|(i, text)| SmartReplySuggestion {
            text,
            confidence: Some((base_confidence - (i as f32) * 0.05).max(0.1)),
        })
        .collect()
}

fn find_ascii_ci(haystack: &str, needle: &str) -> Option<usize> {
    let h = haystack.as_bytes();
    let n = needle.as_bytes();
    if n.is_empty() {
        return Some(0);
    }
    if n.len() > h.len() {
        return None;
    }
    h.windows(n.len()).position(|w| w.eq_ignore_ascii_case(n))
}

fn rfind_ascii_ci(haystack: &str, needle: &str) -> Option<usize> {
    let h = haystack.as_bytes();
    let n = needle.as_bytes();
    if n.is_empty() {
        return Some(h.len());
    }
    if n.len() > h.len() {
        return None;
    }
    h.windows(n.len()).rposition(|w| w.eq_ignore_ascii_case(n))
}

fn starts_with_ascii_ci(haystack: &str, prefix: &str) -> bool {
    haystack
        .as_bytes()
        .get(..prefix.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(prefix.as_bytes()))
}

fn contains_any_ascii_ci(haystack: &str, needles: &[&str]) -> bool {
    needles.iter().any(|n| find_ascii_ci(haystack, n).is_some())
}

fn is_greeting(raw: &str) -> bool {
    let trimmed = raw.trim_end_matches(|c: char| c.is_ascii_punctuation() || c.is_whitespace());
    const GREETINGS: &[&str] = &[
        "hi",
        "hey",
        "hello",
        "yo",
        "sup",
        "good morning",
        "good afternoon",
        "good evening",
    ];
    const CHECKIN_PREFIXES: &[&str] = &[
        "how are you",
        "how's it going",
        "hows it going",
        "what's up",
        "whats up",
    ];
    GREETINGS.iter().any(|g| trimmed.eq_ignore_ascii_case(g))
        || CHECKIN_PREFIXES
            .iter()
            .any(|p| starts_with_ascii_ci(raw, p))
}

fn is_yes_no_question(raw: &str) -> bool {
    if !raw.ends_with('?') {
        return false;
    }
    const PREFIXES: &[&str] = &[
        "are you ",
        "can you ",
        "could you ",
        "did you ",
        "do you ",
        "does ",
        "have you ",
        "is ",
        "should ",
        "want to ",
        "wanna ",
        "will you ",
        "would you ",
    ];
    PREFIXES.iter().any(|p| starts_with_ascii_ci(raw, p))
}

/// Extracts short `"A or B"` options from a question like `"Coffee or tea?"` or `"Want pizza or tacos?"`.
fn extract_or_choices(raw: &str) -> Option<Vec<String>> {
    let trimmed = raw.trim().trim_end_matches('?').trim();
    let or_pos = find_ascii_ci(trimmed, " or ")?;

    let left_raw = trimmed[..or_pos].trim();
    let right_raw = trimmed[or_pos + 4..].trim();
    if left_raw.is_empty() || right_raw.is_empty() {
        return None;
    }

    // Take the tail phrase of the left side (up to 3 words after any leading question verb).
    let left_option = trim_choice_lead(left_raw);
    let right_option = trim_choice_tail(right_raw);

    if left_option.is_empty()
        || right_option.is_empty()
        || left_option.len() > 28
        || right_option.len() > 28
    {
        return None;
    }

    Some(vec![
        capitalize_first(left_option),
        capitalize_first(right_option),
        "Either works for me!".into(),
    ])
}

fn trim_choice_lead(s: &str) -> &str {
    for marker in [
        "prefer ",
        "want ",
        "like ",
        "do ",
        "get ",
        "try ",
        "pick ",
        "for ",
        "at ",
        "between ",
    ] {
        if let Some(idx) = rfind_ascii_ci(s, marker) {
            let after = s[idx + marker.len()..].trim();
            if !after.is_empty() {
                return after;
            }
        }
    }
    s
}

fn trim_choice_tail(s: &str) -> &str {
    let end = s
        .find([',', '.', '!'])
        .unwrap_or(s.len());
    s[..end].trim()
}

fn capitalize_first(s: &str) -> String {
    let mut chars = s.chars();
    let Some(first) = chars.next() else {
        return String::new();
    };
    let mut out = String::with_capacity(s.len());
    for c in first.to_uppercase() {
        out.push(c);
    }
    out.push_str(chars.as_str());
    out
}
