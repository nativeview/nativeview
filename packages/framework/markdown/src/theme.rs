//! Syntax-token and callout-tone helpers mapping `nativeview-mdx` semantic kinds onto
//! [`nativeview_ui::Theme`] tokens.

use nativeview_abi::ColorRgba;
use nativeview_mdx::{CalloutKind, MdxTokenKind};
use nativeview_ui::{Syntax, Theme, Tone};

/// Foreground color of an MDX syntax token.
pub const fn syntax_color(syntax: &Syntax, kind: MdxTokenKind) -> ColorRgba {
    match kind {
        MdxTokenKind::Plain => syntax.plain,
        MdxTokenKind::Keyword => syntax.keyword,
        MdxTokenKind::TypeName => syntax.type_name,
        MdxTokenKind::StringLit => syntax.string,
        MdxTokenKind::Comment => syntax.comment,
        MdxTokenKind::Number => syntax.number,
        MdxTokenKind::Function => syntax.function,
        MdxTokenKind::Macro => syntax.macro_name,
        MdxTokenKind::Attribute => syntax.attribute,
        MdxTokenKind::Punctuation => syntax.punctuation,
        MdxTokenKind::DiffAdd => syntax.diff_add,
        MdxTokenKind::DiffDel => syntax.diff_del,
    }
}

/// Semantic tone plus badge label and glyph for a `:::callout` / `<Callout>`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CalloutTone {
    /// Semantic surface, border, and foreground color bundle.
    pub colors: Tone,
    /// Uppercase badge text (e.g. `"TIP"`, `"WARNING"`).
    pub label: &'static str,
    /// Leading indicator glyph.
    pub icon: &'static str,
}

/// Resolves the semantic [`CalloutTone`] for `kind` from `theme`.
pub const fn callout_tone(theme: &Theme, kind: CalloutKind) -> CalloutTone {
    let s = &theme.status;
    let (colors, label, icon) = match kind {
        CalloutKind::Tip => (s.success, "TIP", "✦"),
        CalloutKind::Info => (s.info, "INFO", "i"),
        CalloutKind::Warning => (s.warning, "WARNING", "!"),
        CalloutKind::Danger => (s.danger, "DANGER", "×"),
        CalloutKind::Note => (s.accent, "NOTE", "•"),
    };
    CalloutTone {
        colors,
        label,
        icon,
    }
}
