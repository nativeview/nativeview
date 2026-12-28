//! Presets, inline `TextInputSpans` builder, and metadata helpers shared across the Skia desktop
//! and Web `<input>`/`<textarea>` `TextInput` showcases.

use nativeview_abi::ColorRgba;
use nativeview_text_input::{
    AutofillHint, ConversationContext, InputKind, InputMode, TextInputSpan, TextInputSpans,
};

/// Field presets exercising single-line hints, password masking, multiline editing, and rich spans.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum FieldPreset {
    /// Standard single-line text field with name autofill hint.
    PlainText,
    /// Email field with `InputKind::Email`, `InputMode::Email`, and `AutofillHint::Email`.
    Email,
    /// Password field with `secure: true` AND `multiline: true` (verifying `effective_multiline == false`).
    Password,
    /// Multi-line notes editor (`<textarea>` on Web, multi-line layout on Skia).
    Multiline,
    /// Single-line styled-span input demonstrating color, highlight, bold, italic, underline, monospace, and strikethrough.
    StyledSpans,
    /// Chat reply field wired with `ConversationContext` + `SmartReplyBar`.
    SmartReply,
}

/// Complete configuration snapshot for a [`FieldPreset`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PresetSpec {
    pub initial_value: &'static str,
    pub placeholder: &'static str,
    pub input_kind: InputKind,
    pub input_mode: InputMode,
    pub autofill: Option<AutofillHint>,
    pub secure: bool,
    pub multiline: bool,
    pub read_only: bool,
    pub enable_spans: bool,
    pub enable_conversation: bool,
}

impl FieldPreset {
    /// Every preset in display order.
    pub const ALL: [Self; 6] = [
        Self::PlainText,
        Self::Email,
        Self::Password,
        Self::Multiline,
        Self::StyledSpans,
        Self::SmartReply,
    ];

    /// Short UI button label.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::PlainText => "Plain Text",
            Self::Email => "Email",
            Self::Password => "Password",
            Self::Multiline => "Multiline",
            Self::StyledSpans => "Styled Spans",
            Self::SmartReply => "Smart Reply",
        }
    }

    /// Stable `test_id` for preset selector buttons.
    #[must_use]
    pub const fn test_id(self) -> &'static str {
        match self {
            Self::PlainText => "preset-plain",
            Self::Email => "preset-email",
            Self::Password => "preset-password",
            Self::Multiline => "preset-multiline",
            Self::StyledSpans => "preset-spans",
            Self::SmartReply => "preset-smart-reply",
        }
    }

    /// Returns the deterministic preset configuration.
    #[must_use]
    pub const fn spec(self) -> PresetSpec {
        match self {
            Self::PlainText => PresetSpec {
                initial_value: "Ada Lovelace",
                placeholder: "Enter full name",
                input_kind: InputKind::Text,
                input_mode: InputMode::Text,
                autofill: Some(AutofillHint::Name),
                secure: false,
                multiline: false,
                read_only: false,
                enable_spans: false,
                enable_conversation: false,
            },
            Self::Email => PresetSpec {
                initial_value: "ada@nativeview.dev",
                placeholder: "name@example.com",
                input_kind: InputKind::Email,
                input_mode: InputMode::Email,
                autofill: Some(AutofillHint::Email),
                secure: false,
                multiline: false,
                read_only: false,
                enable_spans: false,
                enable_conversation: false,
            },
            Self::Password => PresetSpec {
                initial_value: "hunter2-secret",
                placeholder: "Enter passphrase",
                input_kind: InputKind::Password,
                input_mode: InputMode::Text,
                autofill: Some(AutofillHint::CurrentPassword),
                secure: true,
                // Deliberately true to demonstrate the cross-backend rule: secure suppresses multiline.
                multiline: true,
                read_only: false,
                enable_spans: false,
                enable_conversation: false,
            },
            Self::Multiline => PresetSpec {
                initial_value: "Line 1: NativeView Engine\nLine 2: Zero-VDOM NodeStore\nLine 3: Skia + Web parity",
                placeholder: "Write multiline notes…",
                input_kind: InputKind::Text,
                input_mode: InputMode::Text,
                autofill: None,
                secure: false,
                multiline: true,
                read_only: false,
                enable_spans: false,
                enable_conversation: false,
            },
            Self::StyledSpans => PresetSpec {
                initial_value: "deploy nv.text_input @urgent old_api",
                placeholder: "Type keywords like deploy, nv.text_input, @urgent, old_api",
                input_kind: InputKind::Text,
                input_mode: InputMode::Text,
                autofill: None,
                secure: false,
                multiline: false,
                read_only: false,
                enable_spans: true,
                enable_conversation: false,
            },
            Self::SmartReply => PresetSpec {
                initial_value: "",
                placeholder: "Reply to Sam or pick a smart reply above…",
                input_kind: InputKind::Text,
                input_mode: InputMode::Text,
                autofill: None,
                secure: false,
                multiline: false,
                read_only: false,
                enable_spans: false,
                enable_conversation: true,
            },
        }
    }
}

/// Builds the sample chat [`ConversationContext`] used by the `SmartReply` showcase preset.
#[must_use]
pub fn build_showcase_conversation() -> ConversationContext {
    ConversationContext::message("showcase-lunch")
        .me("u_me", "Alex")
        .participant("u_sam", "Sam")
        .say("u_sam", "Are we still on for lunch at 12:30?")
        .say("u_me", "Yep! Where should we go?")
        .say("u_sam", "Should we grab ramen or tacos?")
}

/// Computes deterministic non-overlapping [`TextInputSpans`] highlighting showcase tokens inside `text`.
#[must_use]
pub fn build_showcase_spans(text: &str) -> TextInputSpans {
    let mut spans = Vec::new();

    if let Some(start) = text.find("deploy") {
        let end = start + "deploy".len();
        spans.push(
            TextInputSpan::new(start as u32, end as u32)
                .with_color(ColorRgba::rgb(56, 189, 248))
                .with_font_weight(700),
        );
    }
    if let Some(start) = text.find("nv.text_input") {
        let end = start + "nv.text_input".len();
        spans.push(
            TextInputSpan::new(start as u32, end as u32)
                .with_color(ColorRgba::rgb(250, 204, 21))
                .with_background(ColorRgba::rgba(51, 65, 85, 220))
                .monospace(),
        );
    }
    if let Some(start) = text.find("@urgent") {
        let end = start + "@urgent".len();
        spans.push(
            TextInputSpan::new(start as u32, end as u32)
                .with_color(ColorRgba::rgb(244, 63, 94))
                .italic()
                .underline(),
        );
    }
    if let Some(start) = text.find("old_api") {
        let end = start + "old_api".len();
        spans.push(
            TextInputSpan::new(start as u32, end as u32)
                .with_color(ColorRgba::rgb(148, 163, 184))
                .strikethrough(),
        );
    }

    // Fallback: if user replaced the sample string with custom text, highlight the first word so
    // toggling `Spans` remains visibly reactive for arbitrary input.
    if spans.is_empty() && !text.is_empty() {
        let end = text.find(char::is_whitespace).unwrap_or(text.len());
        if end > 0 {
            spans.push(
                TextInputSpan::new(0, end as u32)
                    .with_color(ColorRgba::rgb(56, 189, 248))
                    .with_background(ColorRgba::rgba(30, 58, 138, 180))
                    .with_font_weight(700)
                    .underline(),
            );
        }
    }

    TextInputSpans::from_spans(spans)
}

/// Canonical effective mode string matching `nativeview-text-input`'s password/multiline rules.
#[must_use]
pub const fn effective_mode_label(secure: bool, input_kind: InputKind, multiline: bool) -> &'static str {
    if secure || matches!(input_kind, InputKind::Password) {
        "password (single-line)"
    } else if multiline {
        "multiline"
    } else {
        "single-line"
    }
}

/// Formats a display-safe echo of the current value (masking characters when `secure` is active).
#[must_use]
pub fn format_value_preview(value: &str, secure: bool) -> String {
    if value.is_empty() {
        "(empty)".to_owned()
    } else if secure {
        "•".repeat(value.chars().count())
    } else {
        value.replace('\n', " ↵ ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn showcase_spans_highlight_all_four_tokens_and_fallback_cleanly() {
        let sample = FieldPreset::StyledSpans.spec().initial_value;
        let spans = build_showcase_spans(sample);
        assert_eq!(spans.len(), 4);

        let custom = build_showcase_spans("hello world");
        assert_eq!(custom.len(), 1);
        assert!(build_showcase_spans("").is_empty());
    }

    #[test]
    fn password_preset_suppresses_multiline_and_masks_preview() {
        let spec = FieldPreset::Password.spec();
        assert!(spec.secure);
        assert!(spec.multiline);
        assert_eq!(
            effective_mode_label(spec.secure, spec.input_kind, spec.multiline),
            "password (single-line)"
        );
        assert_eq!(format_value_preview("abc", true), "•••");
        assert_eq!(format_value_preview("a\nb", false), "a ↵ b");
    }
}
