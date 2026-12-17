//! Text declaration writers shared by the stylesheet, patch and inline paths: `font-style`,
//! `text-transform`, `text-decoration-line`, `user-select`, and the `font-family` guard.

use nativeview_tables::tables::{FontStyle, TextDecoration, UserSelect};

use super::Keyword;

/// Emits CSS `font-style` declaration for `style`.
#[inline]
pub fn write_font_style_css(style: FontStyle, out: &mut String) {
    out.push_str(match style {
        FontStyle::Normal => "font-style:normal;",
        FontStyle::Italic => "font-style:italic;",
        FontStyle::Oblique => "font-style:oblique;",
    });
}

/// Emits CSS `text-transform` declaration for `transform`.
#[inline]
pub fn write_text_transform_css(transform: nativeview_tables::tables::TextTransform, out: &mut String) {
    use nativeview_tables::tables::TextTransform;
    out.push_str(match transform {
        TextTransform::None => "text-transform:none;",
        TextTransform::Uppercase => "text-transform:uppercase;",
        TextTransform::Lowercase => "text-transform:lowercase;",
        TextTransform::Capitalize => "text-transform:capitalize;",
    });
}

/// Emits CSS `text-decoration-line` declaration for `deco` (`none` when empty so `:hover` /
/// responsive patches can clear a base underline or strikethrough).
#[inline]
pub fn write_text_decoration_css(deco: TextDecoration, out: &mut String) {
    if deco.is_empty() {
        out.push_str("text-decoration-line:none;");
        return;
    }
    out.push_str("text-decoration-line:");
    let mut first = true;
    for (flag, kw) in [
        (TextDecoration::UNDERLINE, "underline"),
        (TextDecoration::OVERLINE, "overline"),
        (TextDecoration::LINE_THROUGH, "line-through"),
    ] {
        if deco.contains(flag) {
            if !first {
                out.push(' ');
            }
            out.push_str(kw);
            first = false;
        }
    }
    out.push(';');
}

/// Appends standard and `-webkit-` `user-select` CSS declarations for `mode` into `out`.
pub fn write_user_select_css(mode: UserSelect, out: &mut String) {
    let kw = mode.keyword();
    out.push_str("user-select:");
    out.push_str(kw);
    out.push_str(";-webkit-user-select:");
    out.push_str(kw);
    out.push(';');
}

/// Validates a CSS `font-family` list against CSS injection, comments, unbalanced quotes, and
/// `<style>` breakout characters.
#[inline]
pub(crate) fn is_safe_font_family(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 256 {
        return false;
    }
    if trimmed.bytes().any(|b| {
        b < 0x20
            || b == 0x7F
            || matches!(
                b,
                b';' | b'{' | b'}' | b'<' | b'>' | b'\\' | b'@' | b'(' | b')' | b'/' | b'*'
            )
    }) {
        return false;
    }
    for part in trimmed.split(',') {
        let p = part.trim();
        if p.is_empty() {
            return false;
        }
        let bytes = p.as_bytes();
        if bytes[0] == b'"' || bytes[0] == b'\'' {
            let q = bytes[0];
            if bytes.len() < 3 || bytes[bytes.len() - 1] != q {
                return false;
            }
            let inner = &p[1..p.len() - 1];
            if inner.trim().is_empty() || inner.contains('"') || inner.contains('\'') {
                return false;
            }
        } else {
            if p.contains('"') || p.contains('\'') {
                return false;
            }
            for tok in p.split_ascii_whitespace() {
                if !tok
                    .chars()
                    .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_'))
                {
                    return false;
                }
            }
        }
    }
    true
}
