//! Sanitized inline HTML subset parser for `nativeview-mdx`.
//!
//! Supports a strict allowlist of safe inline HTML tags:
//! - `<u>...</u>` (underline)
//! - `<mark>...</mark>` (highlight)
//! - `<kbd>...</kbd>` (keyboard shortcut keycap)
//! - `<sub>...</sub>` (subscript)
//! - `<sup>...</sup>` (superscript)
//! - `<br>` / `<br/>` (hard break)
//! - `<img src="..." alt="..." title="..." width="..." height="...">` (safe URLs & bounded dimensions only)
//!
//! All disallowed attributes (`on*`, `style`, `srcset`, `javascript:`, etc.) are stripped.
//! Explicitly dangerous tags (`<script>`, `<style>`, `<iframe>`, `<object>`, `<embed>`, `<svg>`,
//! `<math>`, `<form>`, `<input>`, HTML comments, etc.) and tags carrying event-handler or unsafe-URL
//! attributes are rejected/stripped cleanly. Plain non-HTML angle brackets such as Rust generics
//! (`Vec<String>`) or `<placeholder>` prose without unsafe attributes are left untouched as text.

use nativeview_codec::html_entity;

use crate::ast::{Inline, SourcePos};
use crate::inline::is_safe_url;

/// Maximum pixel dimension accepted on `<img width=... height=...>`.
const MAX_IMG_DIMENSION_PX: u32 = 8192;

/// Outcome of inspecting a `<` token in inline content.
pub(crate) enum HtmlInlineOutcome {
    /// Emit a sanitized AST inline node and advance by `consumed` bytes.
    Node { node: Inline, consumed: usize },
    /// Drop a dangerous/unsafe tag (or comment) and advance by `consumed` bytes.
    Drop { consumed: usize },
    /// Unwrap a disallowed wrapper tag (e.g. `<span onclick=...>safe</span>`), recursively
    /// parsing `inner` as inline content while dropping the unsafe wrapper and advancing by
    /// `consumed` bytes.
    Unwrap {
        inner_offset: usize,
        inner_len: usize,
        consumed: usize,
    },
}

/// Parsed opening/self-closing HTML tag header.
struct OpenTag<'a> {
    name_lower: String,
    attrs: Vec<(String, String)>,
    self_closing: bool,
    end: usize,
    /// Raw attribute slice for quick security scanning.
    _raw_attrs: &'a str,
}

/// Attempt to parse a sanitized inline HTML element or strip a dangerous HTML tag starting at
/// byte 0 of `rest` (`rest.starts_with('<')`). Returns `None` when `rest` is not a recognized
/// safe or dangerous HTML construct (leaving `<` as literal text).
pub(crate) fn parse_inline_html(
    rest: &str,
    pos: SourcePos,
    mut parse_inner: impl FnMut(&str, SourcePos) -> Vec<Inline>,
) -> Option<HtmlInlineOutcome> {
    if !rest.starts_with('<') {
        return None;
    }

    // HTML comments: `<!-- ... -->` (strip cleanly so comment-obfuscated payloads never leak).
    if rest.starts_with("<!--") {
        let consumed = rest.find("-->").map_or(rest.len(), |idx| idx + 3);
        return Some(HtmlInlineOutcome::Drop { consumed });
    }

    // Stray closing tags for explicitly dangerous elements (e.g. `</script>`, `</iframe>`).
    if rest.starts_with("</") {
        if let Some((name, end)) = parse_close_tag(rest)
            && is_dangerous_paired_tag(&name)
        {
            return Some(HtmlInlineOutcome::Drop { consumed: end });
        }
        return None;
    }

    let tag = parse_html_open_tag(rest)?;

    // 1. Explicitly dangerous paired tags: strip the tag AND its entire body.
    if is_dangerous_paired_tag(&tag.name_lower) {
        if tag.self_closing {
            return Some(HtmlInlineOutcome::Drop { consumed: tag.end });
        }
        let consumed = find_matching_close(rest, tag.end, &tag.name_lower)
            .map(|(_, close_end)| close_end)
            .unwrap_or_else(|| {
                // Unclosed `<script>` or `<style>` eats the remainder of the inline text so
                // raw script/CSS never leaks.
                if matches!(tag.name_lower.as_str(), "script" | "style") {
                    rest.len()
                } else {
                    tag.end
                }
            });
        return Some(HtmlInlineOutcome::Drop { consumed });
    }

    // 2. Explicitly dangerous void/structural tags: drop the tag.
    if is_dangerous_void_tag(&tag.name_lower) {
        return Some(HtmlInlineOutcome::Drop { consumed: tag.end });
    }

    // 3. Safe allowlist tags.
    match tag.name_lower.as_str() {
        "br" => {
            return Some(HtmlInlineOutcome::Node {
                node: Inline::HardBreak,
                consumed: tag.end,
            });
        }
        "img" => {
            return Some(build_sanitized_img(&tag, pos));
        }
        "u" | "mark" | "kbd" | "sub" | "sup" => {
            if tag.self_closing {
                return Some(HtmlInlineOutcome::Drop { consumed: tag.end });
            }
            let (inner_end, close_end) = find_matching_close(rest, tag.end, &tag.name_lower)?;
            let inner = &rest[tag.end..inner_end];
            let inner_pos = advance_source_pos(rest, tag.end, pos);
            let children = parse_inner(inner, inner_pos);
            let node = match tag.name_lower.as_str() {
                "u" => Inline::Underline(children),
                "mark" => Inline::Highlight(children),
                "kbd" => Inline::Kbd(children),
                "sub" => Inline::Subscript(children),
                "sup" => Inline::Superscript(children),
                _ => unreachable!(),
            };
            return Some(HtmlInlineOutcome::Node {
                node,
                consumed: close_end,
            });
        }
        _ => {}
    }

    // 4. Any other raw HTML tag carrying unsafe attributes (`on*`, `javascript:`, `vbscript:`,
    // `srcdoc`, `formaction`, non-raster `data:`): strip the unsafe tag (unwrapping safe inner
    // text if paired).
    if has_dangerous_attribute(&tag.attrs) {
        if !tag.self_closing
            && let Some((inner_end, close_end)) =
                find_matching_close(rest, tag.end, &tag.name_lower)
        {
            return Some(HtmlInlineOutcome::Unwrap {
                inner_offset: tag.end,
                inner_len: inner_end - tag.end,
                consumed: close_end,
            });
        }
        return Some(HtmlInlineOutcome::Drop { consumed: tag.end });
    }

    None
}

fn build_sanitized_img(tag: &OpenTag<'_>, pos: SourcePos) -> HtmlInlineOutcome {
    let mut src: Option<String> = None;
    let mut alt = String::new();
    let mut title: Option<String> = None;
    let mut width: Option<u32> = None;
    let mut height: Option<u32> = None;

    for (name, val) in &tag.attrs {
        match name.as_str() {
            "src" if src.is_none() => {
                let decoded = decode_html_entities(val).trim().to_string();
                if !decoded.is_empty() {
                    src = Some(decoded);
                }
            }
            "alt" if alt.is_empty() => {
                alt = decode_html_entities(val);
            }
            "title" if title.is_none() => {
                let decoded = decode_html_entities(val);
                if !decoded.is_empty() {
                    title = Some(decoded);
                }
            }
            "width" if width.is_none() => {
                width = parse_html_dimension(val);
            }
            "height" if height.is_none() => {
                height = parse_html_dimension(val);
            }
            _ => {
                // Strictly discard every non-allowlisted attribute (`onerror`, `onload`,
                // `style`, `srcset`, `onclick`, etc.).
            }
        }
    }

    let Some(url) = src else {
        return HtmlInlineOutcome::Drop { consumed: tag.end };
    };
    if !is_safe_url(&url) {
        return HtmlInlineOutcome::Drop { consumed: tag.end };
    }
    HtmlInlineOutcome::Node {
        node: Inline::Image {
            alt,
            url,
            title,
            width,
            height,
            pos,
        },
        consumed: tag.end,
    }
}

/// Parses a bounded positive pixel dimension (`"240"`, `"240px"`), rejecting zero, negative,
/// percentage, CSS expressions, and values above [`MAX_IMG_DIMENSION_PX`].
pub(crate) fn parse_html_dimension(raw: &str) -> Option<u32> {
    let trimmed = raw.trim();
    let num = trimmed
        .strip_suffix("px")
        .or_else(|| trimmed.strip_suffix("PX"))
        .unwrap_or(trimmed)
        .trim();
    if num.is_empty() || !num.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let px = num.parse::<u32>().ok()?;
    (1..=MAX_IMG_DIMENSION_PX).contains(&px).then_some(px)
}

/// Decodes HTML character references (`&amp;`, `&#106;`, `&#x6a;`, etc.) in an attribute value.
pub(crate) fn decode_html_entities(input: &str) -> String {
    if !input.contains('&') {
        return input.to_string();
    }
    let mut out = String::with_capacity(input.len());
    let mut i = 0usize;
    let bytes = input.as_bytes();
    while i < bytes.len() {
        if bytes[i] == b'&'
            && let Some((ch, consumed)) = html_entity::decode(&input[i..])
        {
            out.push(ch);
            i += consumed;
            continue;
        }
        let Some(ch) = input[i..].chars().next() else {
            break;
        };
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

pub(crate) fn is_dangerous_paired_tag(name: &str) -> bool {
    matches!(
        name,
        "script"
            | "style"
            | "iframe"
            | "object"
            | "applet"
            | "svg"
            | "math"
            | "template"
            | "noscript"
            | "textarea"
            | "select"
            | "form"
            | "frame"
            | "frameset"
            | "title"
    )
}

pub(crate) fn is_dangerous_void_tag(name: &str) -> bool {
    matches!(
        name,
        "embed"
            | "base"
            | "link"
            | "meta"
            | "input"
            | "button"
            | "source"
            | "track"
            | "audio"
            | "video"
            | "portal"
            | "marquee"
            | "blink"
            | "body"
            | "head"
            | "html"
    )
}

fn has_dangerous_attribute(attrs: &[(String, String)]) -> bool {
    attrs.iter().any(|(name, value)| {
        if name.starts_with("on") && name.len() > 2 {
            return true;
        }
        if matches!(
            name.as_str(),
            "srcdoc" | "formaction" | "xlink:href" | "dynsrc" | "lowsrc"
        ) {
            return true;
        }
        let decoded = decode_html_entities(value);
        if matches!(name.as_str(), "href" | "src" | "action" | "data" | "poster")
            && !is_safe_url(&decoded)
        {
            return true;
        }
        contains_ascii_ci(&decoded, b"javascript:")
            || contains_ascii_ci(&decoded, b"vbscript:")
            || contains_ascii_ci(&decoded, b"expression(")
    })
}

fn contains_ascii_ci(haystack: &str, needle_lower: &[u8]) -> bool {
    let hay = haystack.as_bytes();
    hay.len() >= needle_lower.len()
        && hay
            .windows(needle_lower.len())
            .any(|w| w.eq_ignore_ascii_case(needle_lower))
}

/// Parses an HTML open or self-closing tag starting at byte 0 (`<tag ...>` or `<tag .../>`).
///
/// Only matches ASCII-letter tag names (lowercase or mixed-case HTML; uppercase MDX components
/// like `<Callout />` are handled earlier by `parse_inline_component` unless they are all-caps
/// HTML tags like `<SCRIPT>` or `<IMG>`).
fn parse_html_open_tag(input: &str) -> Option<OpenTag<'_>> {
    let bytes = input.as_bytes();
    if bytes.len() < 3 || bytes[0] != b'<' || !bytes[1].is_ascii_alphabetic() {
        return None;
    }
    let mut i = 1usize;
    while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'-') {
        i += 1;
    }
    let raw_name = &input[1..i];
    // Tag name must be followed by whitespace, `/`, or `>`.
    let next = *bytes.get(i)?;
    if !matches!(next, b' ' | b'\t' | b'\n' | b'\r' | b'/' | b'>') {
        return None;
    }
    #[expect(
        clippy::disallowed_methods,
        reason = "stores canonical lowercase HTML tag name in OpenTag"
    )]
    let name_lower = raw_name.to_ascii_lowercase();
    let attrs_start = i;
    let mut attrs = Vec::new();

    while i < bytes.len() {
        while i < bytes.len() && matches!(bytes[i], b' ' | b'\t' | b'\n' | b'\r' | b'/') {
            if bytes[i] == b'/' && bytes.get(i + 1) == Some(&b'>') {
                return Some(OpenTag {
                    name_lower,
                    attrs,
                    self_closing: true,
                    end: i + 2,
                    _raw_attrs: &input[attrs_start..i],
                });
            }
            i += 1;
        }
        if i >= bytes.len() {
            return None;
        }
        if bytes[i] == b'>' {
            return Some(OpenTag {
                name_lower,
                attrs,
                self_closing: false,
                end: i + 1,
                _raw_attrs: &input[attrs_start..i],
            });
        }

        // Attribute name.
        let attr_start = i;
        while i < bytes.len()
            && !matches!(
                bytes[i],
                b' ' | b'\t' | b'\n' | b'\r' | b'=' | b'>' | b'/' | b'"' | b'\''
            )
        {
            i += 1;
        }
        if i == attr_start {
            // Unexpected quote or junk inside tag: bail out rather than misparsing.
            return None;
        }
        #[expect(
            clippy::disallowed_methods,
            reason = "stores canonical lowercase HTML attribute name in OpenTag"
        )]
        let attr_name = input[attr_start..i].to_ascii_lowercase();

        while i < bytes.len() && matches!(bytes[i], b' ' | b'\t' | b'\n' | b'\r') {
            i += 1;
        }
        let value = if bytes.get(i) == Some(&b'=') {
            i += 1;
            while i < bytes.len() && matches!(bytes[i], b' ' | b'\t' | b'\n' | b'\r') {
                i += 1;
            }
            match bytes.get(i).copied() {
                Some(q @ (b'"' | b'\'')) => {
                    i += 1;
                    let v_start = i;
                    while i < bytes.len() && bytes[i] != q {
                        i += 1;
                    }
                    if i >= bytes.len() {
                        return None;
                    }
                    let v = input[v_start..i].to_string();
                    i += 1;
                    v
                }
                Some(_) => {
                    let v_start = i;
                    while i < bytes.len()
                        && !matches!(bytes[i], b' ' | b'\t' | b'\n' | b'\r' | b'>')
                    {
                        if bytes[i] == b'/' && bytes.get(i + 1) == Some(&b'>') {
                            break;
                        }
                        i += 1;
                    }
                    input[v_start..i].to_string()
                }
                None => return None,
            }
        } else {
            String::new()
        };
        attrs.push((attr_name, value));
    }

    None
}

/// Parses a closing tag `</name>` starting at byte 0, returning `(lowercase_name, end_offset)`.
pub(crate) fn parse_close_tag(input: &str) -> Option<(String, usize)> {
    let bytes = input.as_bytes();
    if bytes.len() < 4 || bytes[0] != b'<' || bytes[1] != b'/' || !bytes[2].is_ascii_alphabetic() {
        return None;
    }
    let mut i = 2usize;
    while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'-') {
        i += 1;
    }
    #[expect(
        clippy::disallowed_methods,
        reason = "returns owned canonical lowercase HTML closing tag name"
    )]
    let name = input[2..i].to_ascii_lowercase();
    while i < bytes.len() && matches!(bytes[i], b' ' | b'\t' | b'\n' | b'\r') {
        i += 1;
    }
    if bytes.get(i) == Some(&b'>') {
        Some((name, i + 1))
    } else {
        None
    }
}

/// Finds the matching closing `</tag_name>` starting from `body_start`, tracking nested same-name
/// tags and skipping inline code spans so `` <u>`</u>`</u> `` closes at the real tag.
/// Returns `(inner_end, after_close_tag)`.
fn find_matching_close(input: &str, body_start: usize, tag_name: &str) -> Option<(usize, usize)> {
    let bytes = input.as_bytes();
    let mut i = body_start;
    let mut depth = 1usize;
    let raw_content = matches!(tag_name, "script" | "style");

    while i < bytes.len() {
        if !raw_content && bytes[i] == b'`' {
            let ticks = input[i..].bytes().take_while(|&b| b == b'`').count();
            let mut j = i + ticks;
            let mut closed = false;
            while j < bytes.len() {
                if bytes[j] == b'`' {
                    let close_ticks = input[j..].bytes().take_while(|&b| b == b'`').count();
                    if close_ticks == ticks {
                        i = j + close_ticks;
                        closed = true;
                        break;
                    }
                    j += close_ticks;
                } else {
                    j += 1;
                }
            }
            if !closed {
                i += ticks;
            }
            continue;
        }
        if bytes[i] == b'<' {
            if let Some((close_name, close_len)) = parse_close_tag(&input[i..])
                && close_name == tag_name
            {
                depth -= 1;
                if depth == 0 {
                    return Some((i, i + close_len));
                }
                i += close_len;
                continue;
            }
            if !raw_content
                && let Some(open) = parse_html_open_tag(&input[i..])
                && open.name_lower == tag_name
                && !open.self_closing
            {
                depth += 1;
                i += open.end;
                continue;
            }
        }
        i += 1;
    }
    None
}

fn advance_source_pos(slice: &str, consumed: usize, mut pos: SourcePos) -> SourcePos {
    for ch in slice[..consumed].chars() {
        if ch == '\n' {
            pos.line += 1;
            pos.column = 1;
        } else {
            pos.column += 1;
        }
    }
    pos
}
