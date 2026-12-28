//! Structured error-copy primitive naming *what happened*, *why*, and *next action*, with
//! explicit live-region politeness and placement metadata.

use std::borrow::Cow;

use nativeview_tables::tables::{AriaLive, AriaRole};

/// Announcement urgency for an inline or form-level error message.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ErrorLivePoliteness {
    /// Announces at the next graceful pause (`aria-live="polite"`, `role="status"`): preferred for
    /// field-level validation while typing or blurring.
    #[default]
    Polite,
    /// Interrupts current speech immediately (`aria-live="assertive"`, `role="alert"`): reserved
    /// for blocking submit failures and network/payment errors.
    Assertive,
}

impl ErrorLivePoliteness {
    /// Maps this politeness level to the canonical WAI-ARIA `aria-live` token.
    #[inline]
    pub const fn aria_live(self) -> AriaLive {
        match self {
            Self::Polite => AriaLive::Polite,
            Self::Assertive => AriaLive::Assertive,
        }
    }

    /// Maps this politeness level to the matching WAI-ARIA live-region role.
    #[inline]
    pub const fn aria_role(self) -> AriaRole {
        match self {
            Self::Polite => AriaRole::Status,
            Self::Assertive => AriaRole::Alert,
        }
    }
}

/// Visual placement of a field error relative to its associated control.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ErrorPlacement {
    /// Directly below the field (default for vertical and responsive forms).
    #[default]
    Below,
    /// Beside the field at its inline end (horizontal desktop rows / compact settings).
    InlineEnd,
}

/// Structured, actionable error copy naming *what happened*, *why it happened*, and the
/// *next action* the user can take.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StructuredError {
    /// Plain statement of what happened (e.g. `"Payment could not be completed"`).
    pub what: Cow<'static, str>,
    /// Root cause in user language (e.g. `"Your card expired in 04/2026"`).
    pub why: Option<Cow<'static, str>>,
    /// Concrete recovery step (e.g. `"Enter a new expiration date or use another card."`).
    pub next_action: Option<Cow<'static, str>>,
    /// Screen-reader live-region politeness (`Polite` or `Assertive`).
    pub politeness: ErrorLivePoliteness,
}

impl StructuredError {
    /// Creates a polite [`StructuredError`] starting with `what`.
    #[inline]
    pub fn new(what: impl Into<Cow<'static, str>>) -> Self {
        Self {
            what: what.into(),
            why: None,
            next_action: None,
            politeness: ErrorLivePoliteness::Polite,
        }
    }

    /// Attaches the *why* explanation.
    #[inline]
    pub fn with_why(mut self, why: impl Into<Cow<'static, str>>) -> Self {
        let s = why.into();
        self.why = (!s.trim().is_empty()).then_some(s);
        self
    }

    /// Attaches the *next action* recovery guidance.
    #[inline]
    pub fn with_next_action(mut self, action: impl Into<Cow<'static, str>>) -> Self {
        let s = action.into();
        self.next_action = (!s.trim().is_empty()).then_some(s);
        self
    }

    /// Sets live-region politeness explicitly.
    #[inline]
    pub const fn with_politeness(mut self, politeness: ErrorLivePoliteness) -> Self {
        self.politeness = politeness;
        self
    }

    /// Marks the error as assertive (`aria-live="assertive"`, `role="alert"`).
    #[inline]
    pub const fn assertive(mut self) -> Self {
        self.politeness = ErrorLivePoliteness::Assertive;
        self
    }

    /// Marks the error as polite (`aria-live="polite"`, `role="status"`).
    #[inline]
    pub const fn polite(mut self) -> Self {
        self.politeness = ErrorLivePoliteness::Polite;
        self
    }

    /// Returns `true` when all three parts (*what*, *why*, *next action*) are non-empty.
    #[inline]
    pub fn is_complete(&self) -> bool {
        !self.what.trim().is_empty()
            && self.why.as_deref().is_some_and(|s| !s.trim().is_empty())
            && self
                .next_action
                .as_deref()
                .is_some_and(|s| !s.trim().is_empty())
    }

    /// Writes the single screen-reader announcement sentence into `out` without allocating when
    /// `out` already has capacity.
    #[inline]
    pub fn write_announcement(&self, out: &mut String) {
        write_error_announcement(
            self.what.as_ref(),
            self.why.as_deref(),
            self.next_action.as_deref(),
            out,
        );
    }

    /// Returns the combined screen-reader announcement string.
    #[must_use]
    pub fn announcement(&self) -> String {
        let mut out = String::with_capacity(
            self.what.len()
                + self.why.as_ref().map_or(0, |s| s.len() + 2)
                + self.next_action.as_ref().map_or(0, |s| s.len() + 2),
        );
        self.write_announcement(&mut out);
        out
    }
}

/// Appends a sentence fragment with clean punctuation spacing into `out` (zero allocations when
/// `out` has capacity).
fn push_sentence_part(out: &mut String, raw: &str) {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return;
    }
    if !out.is_empty() {
        if !out.ends_with(['.', '!', '?']) {
            out.push('.');
        }
        out.push(' ');
    }
    out.push_str(trimmed);
}

/// Composes *what*, optional *why*, and optional *next action* into a single cleanly punctuated
/// announcement buffer with zero allocations once `out` has capacity.
pub fn write_error_announcement(
    what: &str,
    why: Option<&str>,
    next_action: Option<&str>,
    out: &mut String,
) {
    out.clear();
    push_sentence_part(out, what);
    if let Some(w) = why {
        push_sentence_part(out, w);
    }
    if let Some(a) = next_action {
        push_sentence_part(out, a);
    }
}
