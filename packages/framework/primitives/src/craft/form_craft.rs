//! Domain-neutral form craft primitives (`nativeview_primitives::craft::form_craft`):
//!
//! - [`MaxLengthGuard`]: overflow-tolerant character/grapheme length validation that allows
//!   exceeding `max_length` during active CJK/IME composition and surfaces an actionable
//!   [`StructuredError`] once composition commits or outside composition.
//! - [`SubmitShakeState`]: zero-allocation damped horizontal shake feedback for rejected form
//!   submits, automatically suppressed under OS `ReducedMotion` and mirrored for RTL layouts.
//! - [`is_secret_field_key`]: zero-allocation, case-insensitive field-path classifier stripping
//!   sensitive secrets (`password`, `token`, `otp`, `secret`, `cvv`, etc.) from form drafts.

use std::borrow::Cow;

use crate::craft::error_message::{ErrorLivePoliteness, StructuredError};
use crate::craft::truncate::grapheme_count;

// ---------------------------------------------------------------------------
// 1. Overflow-tolerant IME-aware `max_length` guard
// ---------------------------------------------------------------------------

/// Evaluation outcome of [`MaxLengthGuard::evaluate`] / [`MaxLengthGuard::evaluate_graphemes`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MaxLengthOutcome {
    /// Text length is within the configured limit (or no limit is configured).
    WithinLimit {
        /// Current unit count (chars or grapheme clusters).
        count: usize,
        /// Configured maximum limit.
        max: usize,
    },
    /// Text exceeds `max` *during* an active IME composition: tolerated without truncating or
    /// raising a blocking error until composition commits.
    ComposingOverflow {
        /// Current unit count during composition.
        count: usize,
        /// Configured maximum limit.
        max: usize,
        /// Number of units currently above `max`.
        overflow: usize,
    },
    /// Text exceeds `max` outside active IME composition: UI should mark the control invalid and
    /// announce an actionable error without silently dropping user input.
    Exceeded {
        /// Current committed unit count.
        count: usize,
        /// Configured maximum limit.
        max: usize,
        /// Number of units above `max`.
        overflow: usize,
    },
}

impl MaxLengthOutcome {
    /// Returns `true` only when the text exceeds `max` outside active IME composition.
    #[inline]
    pub const fn is_error(self) -> bool {
        matches!(self, Self::Exceeded { .. })
    }

    /// Returns `true` when the text is over `max` (either composing or committed).
    #[inline]
    pub const fn is_over_limit(self) -> bool {
        matches!(self, Self::ComposingOverflow { .. } | Self::Exceeded { .. })
    }

    /// Returns the number of excess units above `max`, or `0` when within limit.
    #[inline]
    pub const fn overflow(self) -> usize {
        match self {
            Self::WithinLimit { .. } => 0,
            Self::ComposingOverflow { overflow, .. } | Self::Exceeded { overflow, .. } => overflow,
        }
    }

    /// Builds an actionable [`StructuredError`] naming *what happened*, *why*, and *next action*
    /// when `self` is [`Self::Exceeded`], or `None` when within limit or mid-IME composition.
    #[must_use]
    pub fn to_structured_error(self, field_label: &str) -> Option<StructuredError> {
        let Self::Exceeded {
            count,
            max,
            overflow,
        } = self
        else {
            return None;
        };
        let label = field_label.trim();
        let what = if label.is_empty() {
            Cow::Borrowed("Text is too long")
        } else {
            Cow::Owned(format!("{label} is too long"))
        };
        let unit = if overflow == 1 {
            "character"
        } else {
            "characters"
        };
        let why = format!("Entered {count} characters; maximum is {max} ({overflow} over limit)");
        let next = format!("Remove at least {overflow} {unit} to continue.");
        Some(
            StructuredError::new(what)
                .with_why(why)
                .with_next_action(next)
                .with_politeness(ErrorLivePoliteness::Polite),
        )
    }
}

/// Pure, `Copy`, zero-allocation IME composition tracker for overflow-tolerant `max_length`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MaxLengthGuard {
    composing: bool,
}

impl MaxLengthGuard {
    /// Creates an idle [`MaxLengthGuard`] outside composition.
    #[inline]
    pub const fn new() -> Self {
        Self { composing: false }
    }

    /// Returns `true` while an IME composition session is active.
    #[inline]
    pub const fn is_composing(self) -> bool {
        self.composing
    }

    /// Marks the start of an IME composition session (`CompositionStart`).
    #[inline]
    pub fn begin_composition(&mut self) {
        self.composing = true;
    }

    /// Keeps composition active during `CompositionUpdate`.
    #[inline]
    pub fn update_composition(&mut self) {
        self.composing = true;
    }

    /// Ends the active IME composition session (`CompositionEnd`).
    #[inline]
    pub fn end_composition(&mut self) {
        self.composing = false;
    }

    /// Evaluates `text` against `max_chars` counting Unicode scalar values (`char`), with **zero
    /// heap allocations**.
    #[inline]
    pub fn evaluate_chars(self, text: &str, max_chars: usize) -> MaxLengthOutcome {
        let count = text.chars().count();
        self.classify(count, max_chars)
    }

    /// Evaluates `text` against `max_graphemes` counting extended grapheme clusters (safe for
    /// ZWJ emoji and combining marks), with **zero heap allocations**.
    #[inline]
    pub fn evaluate_graphemes(self, text: &str, max_graphemes: usize) -> MaxLengthOutcome {
        let count = grapheme_count(text);
        self.classify(count, max_graphemes)
    }

    #[inline]
    const fn classify(self, count: usize, max: usize) -> MaxLengthOutcome {
        if count <= max {
            MaxLengthOutcome::WithinLimit { count, max }
        } else if self.composing {
            MaxLengthOutcome::ComposingOverflow {
                count,
                max,
                overflow: count - max,
            }
        } else {
            MaxLengthOutcome::Exceeded {
                count,
                max,
                overflow: count - max,
            }
        }
    }
}

// ---------------------------------------------------------------------------
// 2. Submit-Rejection Shake Feedback (`SubmitShakeState`)
// ---------------------------------------------------------------------------

/// Timing and amplitude parameters for [`SubmitShakeState`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SubmitShakeConfig {
    /// Total duration of the horizontal shake impulse in milliseconds (default `320`).
    pub duration_ms: u64,
    /// Peak horizontal displacement in logical pixels (default `6.0`).
    pub amplitude_px: f32,
    /// Number of full sinusoidal oscillation cycles across `duration_ms` (default `3.0`).
    pub cycles: f32,
}

impl Default for SubmitShakeConfig {
    #[inline]
    fn default() -> Self {
        Self::DEFAULT
    }
}

impl SubmitShakeConfig {
    /// Crisp Apple-grade error shake: 320 ms, 6 px peak, 3 damped cycles.
    pub const DEFAULT: Self = Self {
        duration_ms: 320,
        amplitude_px: 6.0,
        cycles: 3.0,
    };
}

/// Pure, `Copy`, zero-allocation state machine for short submit-rejection shake feedback.
///
/// Automatically becomes a strict no-op when `reduced_motion` is `true`, and mirrors horizontal
/// impulse direction for RTL layouts.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SubmitShakeState {
    config: SubmitShakeConfig,
    started_at_ms: Option<u64>,
    trigger_count: u32,
}

impl Default for SubmitShakeState {
    #[inline]
    fn default() -> Self {
        Self::new(SubmitShakeConfig::DEFAULT)
    }
}

impl SubmitShakeState {
    /// Creates an idle [`SubmitShakeState`] with `config`.
    #[inline]
    pub const fn new(config: SubmitShakeConfig) -> Self {
        Self {
            config,
            started_at_ms: None,
            trigger_count: 0,
        }
    }

    /// Returns the number of times a visual shake was triggered (unchanged under reduced motion).
    #[inline]
    pub const fn trigger_count(self) -> u32 {
        self.trigger_count
    }

    /// Triggers a new shake impulse at `now_ms`. When `reduced_motion` is `true`, this is a
    /// strict no-op (cancels any active shake and does not schedule motion).
    #[inline]
    pub fn trigger(&mut self, now_ms: u64, reduced_motion: bool) -> bool {
        if reduced_motion || self.config.duration_ms == 0 || self.config.amplitude_px <= 0.0 {
            self.started_at_ms = None;
            return false;
        }
        self.started_at_ms = Some(now_ms);
        self.trigger_count = self.trigger_count.wrapping_add(1);
        true
    }

    /// Stops any active shake immediately (e.g. on reset or valid submit).
    #[inline]
    pub fn cancel(&mut self) {
        self.started_at_ms = None;
    }

    /// Returns `true` while the shake impulse is still animating at `now_ms`.
    #[inline]
    pub const fn is_active(self, now_ms: u64) -> bool {
        let Some(start) = self.started_at_ms else {
            return false;
        };
        now_ms.saturating_sub(start) < self.config.duration_ms
    }

    /// Computes the horizontal translation offset in logical pixels at `now_ms` with **zero heap
    /// allocations**. Returns exact `0.0` when idle, elapsed, or under `reduced_motion`.
    #[inline]
    pub fn offset_x_at(self, now_ms: u64, is_rtl: bool, reduced_motion: bool) -> f32 {
        if reduced_motion {
            return 0.0;
        }
        let Some(start) = self.started_at_ms else {
            return 0.0;
        };
        let dur = self.config.duration_ms;
        if dur == 0 || !self.config.amplitude_px.is_finite() || !self.config.cycles.is_finite() {
            return 0.0;
        }
        let elapsed = now_ms.saturating_sub(start);
        if elapsed >= dur {
            return 0.0;
        }
        let t = elapsed as f32 / dur as f32;
        let decay = (1.0 - t) * (1.0 - t);
        let phase = t * self.config.cycles * core::f32::consts::TAU;
        let dir = if is_rtl { -1.0 } else { 1.0 };
        dir * self.config.amplitude_px * decay * phase.sin()
    }
}

// ---------------------------------------------------------------------------
// 3. Zero-allocation secret field key classifier
// ---------------------------------------------------------------------------

const SECRET_EXACT_TOKENS: &[&str] = &[
    "password",
    "passwords",
    "passwd",
    "passphrase",
    "passphrases",
    "passcode",
    "passcodes",
    "pwd",
    "token",
    "tokens",
    "bearer",
    "jwt",
    "otp",
    "totp",
    "hotp",
    "secret",
    "secrets",
    "cvv",
    "cvc",
    "cvn",
    "ssn",
    "pin",
    "pins",
    "mfa",
    "csrf",
    "xsrf",
    "apikey",
    "privatekey",
    "secretkey",
    "securitycode",
    "cardcode",
];

/// Adjacent two-word compound secrets (`api_key`, `recoveryCode`, `card-number`, `creditCard`, ...).
const SECRET_COMPOUND_TOKENS: &[(&str, &str)] = &[
    ("api", "key"),
    ("private", "key"),
    ("secret", "key"),
    ("security", "code"),
    ("card", "code"),
    ("recovery", "code"),
    ("backup", "code"),
    ("card", "number"),
    ("credit", "card"),
];

/// ASCII case-insensitive `tok == word` or `tok == word + "s"` (`codes`, `numbers`, `cards`).
#[inline]
fn eq_token_or_plural(tok: &str, word: &str) -> bool {
    tok.eq_ignore_ascii_case(word)
        || (tok.len() == word.len() + 1
            && tok.as_bytes()[word.len()].eq_ignore_ascii_case(&b's')
            && tok.as_bytes()[..word.len()].eq_ignore_ascii_case(word.as_bytes()))
}

#[inline]
fn token_matches_secret(token: &str) -> bool {
    if token.is_empty() || token.len() > 16 {
        return false;
    }
    SECRET_EXACT_TOKENS
        .iter()
        .any(|&kw| token.eq_ignore_ascii_case(kw))
}

/// Returns `true` when `field_path` contains a sensitive credential segment (`password`, `token`,
/// `bearer`, `jwt`, `otp`, `secret`, `cvv`, `cvc`, `ssn`, `pin`, plurals such as `passwords` /
/// `tokens`, and compounds such as `api_key`, `private_key`, `recovery_code`, `backup_code`,
/// `card_number`, `credit_card`) across dot paths, array paths, snake_case, kebab-case, or
/// camelCase identifiers.
///
/// Strictly **zero-allocation** and avoids substring false positives (`"pinned"`, `"opinion"`,
/// `"author"`, `"secretariat"` all return `false`).
pub fn is_secret_field_key(field_path: &str) -> bool {
    let bytes = field_path.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    let mut prev_tok: Option<&str> = None;

    while i < len {
        // Skip delimiters and array indices.
        while i < len && !bytes[i].is_ascii_alphanumeric() {
            i += 1;
        }
        if i >= len {
            break;
        }
        let start = i;
        i += 1;
        // Split camelCase / PascalCase boundaries (`confirmPassword` -> `confirm`, `Password`)
        // while keeping runs of uppercase acronyms together (`userOTPCode` -> `user`, `OTP`, `Code`).
        while i < len && bytes[i].is_ascii_alphanumeric() {
            let prev = bytes[i - 1];
            let cur = bytes[i];
            let next_is_lower = i + 1 < len && bytes[i + 1].is_ascii_lowercase();
            let camel_boundary = (prev.is_ascii_lowercase() && cur.is_ascii_uppercase())
                || (prev.is_ascii_uppercase() && cur.is_ascii_uppercase() && next_is_lower)
                || (prev.is_ascii_digit() && cur.is_ascii_alphabetic())
                || (prev.is_ascii_alphabetic() && cur.is_ascii_digit());
            if camel_boundary {
                break;
            }
            i += 1;
        }

        let tok = &field_path[start..i];
        if token_matches_secret(tok) {
            return true;
        }
        // Check adjacent two-word compound secrets.
        if let Some(prev) = prev_tok
            && SECRET_COMPOUND_TOKENS
                .iter()
                .any(|&(a, b)| prev.eq_ignore_ascii_case(a) && eq_token_or_plural(tok, b))
        {
            return true;
        }
        prev_tok = Some(tok);
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn max_length_guard_tolerates_ime_composition_overflow_then_errors_on_commit() {
        let mut guard = MaxLengthGuard::new();
        assert_eq!(
            guard.evaluate_chars("hello", 5),
            MaxLengthOutcome::WithinLimit { count: 5, max: 5 }
        );
        assert_eq!(
            guard.evaluate_chars("hello!", 5),
            MaxLengthOutcome::Exceeded {
                count: 6,
                max: 5,
                overflow: 1
            }
        );

        // During IME composition (e.g. typing romaji before committing kanji), overflow is tolerated.
        guard.begin_composition();
        assert!(guard.is_composing());
        let mid = guard.evaluate_chars("nihongonyuuryoku", 5);
        assert_eq!(
            mid,
            MaxLengthOutcome::ComposingOverflow {
                count: 16,
                max: 5,
                overflow: 11
            }
        );
        assert!(!mid.is_error());
        assert!(mid.is_over_limit());
        assert_eq!(mid.to_structured_error("Display name"), None);

        // Composition commits to a short kanji string -> within limit!
        guard.end_composition();
        assert!(!guard.is_composing());
        assert_eq!(
            guard.evaluate_chars("日本語入力", 5),
            MaxLengthOutcome::WithinLimit { count: 5, max: 5 }
        );

        // Composition commits to an over-limit string -> surfaces actionable StructuredError.
        let over = guard.evaluate_chars("日本語入力超過", 5);
        assert!(over.is_error());
        let err = over
            .to_structured_error("Display name")
            .expect("actionable error");
        assert!(err.is_complete());
        assert_eq!(err.what.as_ref(), "Display name is too long");
        assert!(err.why.as_deref().unwrap_or("").contains("maximum is 5"));
        assert!(
            err.next_action
                .as_deref()
                .unwrap_or("")
                .contains("Remove at least 2 characters")
        );
    }

    #[test]
    fn submit_shake_respects_reduced_motion_and_rtl() {
        let mut shake = SubmitShakeState::default();
        assert!(!shake.trigger(100, true));
        assert_eq!(shake.trigger_count(), 0);
        assert_eq!(shake.offset_x_at(140, false, true), 0.0);

        assert!(shake.trigger(100, false));
        assert_eq!(shake.trigger_count(), 1);
        assert!(shake.is_active(120));
        let ltr = shake.offset_x_at(125, false, false);
        let rtl = shake.offset_x_at(125, true, false);
        assert!(ltr.abs() > 0.1);
        assert!((ltr + rtl).abs() < 1e-4, "RTL must mirror horizontal shake");
        assert_eq!(shake.offset_x_at(125, false, true), 0.0);
        assert!(!shake.is_active(420));
        assert_eq!(shake.offset_x_at(420, false, false), 0.0);
    }

    #[test]
    fn secret_field_key_strips_credentials_without_false_positives() {
        for secret in [
            "password",
            "auth.password",
            "confirmPassword",
            "user_passwd",
            "access_token",
            "sessionToken",
            "otp",
            "mfa.totpCode",
            "clientSecret",
            "billing.card.cvv",
            "cards[0].cvc",
            "security_code",
            "items[2].api_key",
            "ssh.privateKey",
            "tax.ssn",
            "wallet.pin",
        ] {
            assert!(is_secret_field_key(secret), "expected secret: {secret}");
        }
        for safe in [
            "email",
            "address.city",
            "items[0].sku",
            "pinned",
            "opinion",
            "author",
            "secretariat",
            "shipping_zip",
            "display_name",
        ] {
            assert!(!is_secret_field_key(safe), "unexpected secret: {safe}");
        }
    }

    #[test]
    fn secret_field_key_covers_plurals_bearer_jwt_and_payment_recovery_compounds() {
        for secret in [
            "passwords",
            "old_passwords[1]",
            "refreshTokens",
            "app.secrets",
            "passcodes",
            "recovery.passphrases",
            "device_pins",
            "bearer",
            "auth.bearerHeader",
            "jwt",
            "session-jwt",
            "recovery_code",
            "mfa.recoveryCodes",
            "backupCode",
            "backup-codes[0]",
            "card_number",
            "billing.cardNumber",
            "credit_card",
            "creditCardExpiry",
        ] {
            assert!(is_secret_field_key(secret), "expected secret: {secret}");
        }
        for safe in [
            "spinning",
            "pinsetter",
            "tokenizer_settings",
            "card_holder",
            "recovery_email",
            "backup_frequency",
            "credit_limit",
            "phone_number",
            "jwtish",
        ] {
            assert!(!is_secret_field_key(safe), "unexpected secret: {safe}");
        }
    }
}
