//! Pure-Rust CommonMark + GFM + `{frontmatter.*}` inline utilities and parser.

#[cfg(feature = "compile")]
mod entities;
#[cfg(feature = "compile")]
pub(crate) mod html;
#[cfg(feature = "compile")]
pub(crate) mod links;
#[cfg(feature = "compile")]
mod math;
#[cfg(feature = "compile")]
mod parse;
mod safe_url;

use crate::ast::Inline;

#[cfg(feature = "compile")]
pub(crate) use self::entities::{normalize_link_label, unescape_and_decode};
#[cfg(feature = "compile")]
pub(crate) use self::links::{LinkDef, LinkDefMap, parse_link_title};
#[cfg(feature = "compile")]
pub(crate) use self::math::parse_inline_math_with_limits;
#[cfg(feature = "compile")]
pub(crate) use self::parse::{
    ScanLimits, parse_code_span_with_limits, parse_inlines_with_defs,
};
#[cfg(feature = "compile")]
pub use self::parse::parse_inlines;
pub use self::safe_url::is_safe_url;

/// Extract concatenated plain text from a slice of inline nodes.
pub fn inline_plain_text(inlines: &[Inline]) -> String {
    let mut out = String::new();
    append_inline_plain_text(inlines, &mut out);
    out
}

pub(crate) fn append_inline_plain_text(inlines: &[Inline], out: &mut String) {
    for node in inlines {
        match node {
            Inline::Text(s) | Inline::Code(s) | Inline::Math(s) => out.push_str(s),
            Inline::Strong(children)
            | Inline::Emphasis(children)
            | Inline::Strikethrough(children)
            | Inline::Underline(children)
            | Inline::Highlight(children)
            | Inline::Kbd(children)
            | Inline::Subscript(children)
            | Inline::Superscript(children)
            | Inline::Link { text: children, .. } => append_inline_plain_text(children, out),
            Inline::Image { alt, .. } => out.push_str(alt),
            Inline::Autolink { url, .. } => out.push_str(url),
            Inline::HardBreak => out.push(' '),
            Inline::InlineComponent(_) => {}
        }
    }
}
