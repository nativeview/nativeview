//! Allowlist rich-HTML sanitizer for [`super::PastePayloadView::html_sanitized`] with a
//! zero-allocation fast path for already-clean HTML.

use std::borrow::Cow;

fn is_dropped_container_tag(tag: &str) -> bool {
    const DROPPED: &[&str] = &[
        "script", "style", "iframe", "frame", "frameset", "object", "embed", "applet", "svg",
        "math", "template", "noscript", "form", "textarea", "select", "button", "input", "title",
    ];
    DROPPED.iter().any(|t| tag.eq_ignore_ascii_case(t))
}

fn is_allowed_tag(tag: &str) -> bool {
    const ALLOWED: &[&str] = &[
        "a", "abbr", "b", "blockquote", "br", "caption", "cite", "code", "col", "colgroup", "dd",
        "del", "dfn", "div", "dl", "dt", "em", "figcaption", "figure", "h1", "h2", "h3", "h4",
        "h5", "h6", "hr", "i", "img", "ins", "kbd", "li", "mark", "ol", "p", "pre", "q", "s",
        "samp", "small", "span", "strong", "sub", "sup", "table", "tbody", "td", "tfoot", "th",
        "thead", "time", "tr", "u", "ul", "var", "wbr",
    ];
    ALLOWED.iter().any(|t| tag.eq_ignore_ascii_case(t))
}

fn is_void_tag(tag: &str) -> bool {
    tag.eq_ignore_ascii_case("br")
        || tag.eq_ignore_ascii_case("hr")
        || tag.eq_ignore_ascii_case("img")
        || tag.eq_ignore_ascii_case("wbr")
        || tag.eq_ignore_ascii_case("col")
}

/// Decodes minimal HTML character references (`&#...;`, `&#x...;`, `&colon;`, `&tab;`, `&newline;`)
/// and strips ASCII control/whitespace bytes so obfuscated `javascript:` URLs cannot slip through.
fn is_safe_url(raw: &str, allow_raster_data_image: bool) -> bool {
    let mut normalized = [0u8; 64];
    let mut len = 0usize;
    let bytes = raw.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() && len < normalized.len() {
        let ch = if bytes[i] == b'&' {
            if let Some((decoded, next_i)) = decode_url_entity(bytes, i) {
                i = next_i;
                decoded
            } else {
                i += 1;
                b'&'
            }
        } else {
            let b = bytes[i];
            i += 1;
            b
        };
        if ch <= 0x20 || ch == 0x7F {
            continue;
        }
        normalized[len] = ch.to_ascii_lowercase();
        len += 1;
    }
    let head = core::str::from_utf8(&normalized[..len]).unwrap_or("");
    if head.is_empty() {
        return false;
    }
    if head.starts_with('/')
        || head.starts_with('#')
        || head.starts_with('?')
        || head.starts_with("./")
        || head.starts_with("../")
    {
        return !head.starts_with("//");
    }
    if let Some(colon) = head.find(':') {
        let scheme = &head[..colon];
        return match scheme {
            "http" | "https" | "mailto" | "tel" => true,
            "data" if allow_raster_data_image => {
                let rest = &head[colon + 1..];
                rest.starts_with("image/png;base64,")
                    || rest.starts_with("image/jpeg;base64,")
                    || rest.starts_with("image/jpg;base64,")
                    || rest.starts_with("image/gif;base64,")
                    || rest.starts_with("image/webp;base64,")
                    || rest.starts_with("image/avif;base64,")
            }
            _ => false,
        };
    }
    true
}

fn decode_url_entity(bytes: &[u8], start: usize) -> Option<(u8, usize)> {
    let rest = bytes.get(start + 1..)?;
    if let Some(num) = rest.strip_prefix(b"#") {
        let (hex, digits_start) = if num.starts_with(b"x") || num.starts_with(b"X") {
            (true, 1usize)
        } else {
            (false, 0usize)
        };
        let mut val = 0u32;
        let mut j = digits_start;
        while j < num.len() && j < digits_start + 8 {
            let b = num[j];
            let d = if hex {
                match b {
                    b'0'..=b'9' => (b - b'0') as u32,
                    b'a'..=b'f' => (b - b'a' + 10) as u32,
                    b'A'..=b'F' => (b - b'A' + 10) as u32,
                    _ => break,
                }
            } else if b.is_ascii_digit() {
                (b - b'0') as u32
            } else {
                break;
            };
            val = val.saturating_mul(if hex { 16 } else { 10 }).saturating_add(d);
            j += 1;
        }
        if j == digits_start {
            return None;
        }
        let end = start + 2 + j + usize::from(num.get(j) == Some(&b';'));
        let byte = if val <= 0x7F { val as u8 } else { b'?' };
        return Some((byte, end));
    }
    let semi = rest.iter().take(12).position(|&b| b == b';')?;
    let name = core::str::from_utf8(&rest[..semi]).ok()?;
    let decoded = if name.eq_ignore_ascii_case("colon") {
        b':'
    } else if name.eq_ignore_ascii_case("tab") {
        b'\t'
    } else if name.eq_ignore_ascii_case("newline") {
        b'\n'
    } else if name.eq_ignore_ascii_case("amp") {
        b'&'
    } else {
        return None;
    };
    Some((decoded, start + 1 + semi + 1))
}

fn is_allowed_attr(tag: &str, attr: &str, val: &str) -> bool {
    if attr.eq_ignore_ascii_case("title")
        || attr.eq_ignore_ascii_case("dir")
        || attr.eq_ignore_ascii_case("lang")
        || attr.eq_ignore_ascii_case("colspan")
        || attr.eq_ignore_ascii_case("rowspan")
        || attr.eq_ignore_ascii_case("start")
        || attr.eq_ignore_ascii_case("reversed")
    {
        return true;
    }
    if tag.eq_ignore_ascii_case("a") && attr.eq_ignore_ascii_case("href") {
        return is_safe_url(val, false);
    }
    if tag.eq_ignore_ascii_case("img") {
        if attr.eq_ignore_ascii_case("src") {
            return is_safe_url(val, true);
        }
        return attr.eq_ignore_ascii_case("alt")
            || attr.eq_ignore_ascii_case("width")
            || attr.eq_ignore_ascii_case("height");
    }
    false
}

fn push_escaped_attr(out: &mut String, val: &str) {
    for ch in val.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '"' => out.push_str("&quot;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            _ => out.push(ch),
        }
    }
}

fn push_ascii_lower(out: &mut String, s: &str) {
    for b in s.bytes() {
        out.push(b.to_ascii_lowercase() as char);
    }
}

fn find_tag_end(bytes: &[u8], start: usize) -> Option<usize> {
    let mut i = start;
    let mut quote = 0u8;
    while i < bytes.len() {
        let b = bytes[i];
        if quote != 0 {
            if b == quote {
                quote = 0;
            }
        } else if b == b'"' || b == b'\'' {
            quote = b;
        } else if b == b'>' {
            return Some(i);
        }
        i += 1;
    }
    None
}

/// Zero-allocation fast check: returns `true` iff `raw` is already canonical sanitized HTML
/// (so [`sanitize_paste_html`] can return `Cow::Borrowed(raw)` without any heap allocation).
fn is_already_clean_html(raw: &str) -> bool {
    let bytes = raw.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        let Some(rel_lt) = raw[i..].find('<') else {
            return true;
        };
        let tag_start = i + rel_lt;
        if bytes
            .get(tag_start + 1)
            .is_some_and(|&b| b == b'!' || b == b'?')
        {
            return false;
        }
        let Some(tag_end) = find_tag_end(bytes, tag_start + 1) else {
            return false;
        };
        let inside = &raw[tag_start + 1..tag_end];
        if inside.is_empty() || inside.ends_with('/') {
            return false;
        }
        if let Some(name) = inside.strip_prefix('/') {
            if name.bytes().any(|b| !b.is_ascii_lowercase() && !b.is_ascii_digit())
                || !is_allowed_tag(name)
                || is_void_tag(name)
            {
                return false;
            }
        } else {
            let name_end = inside.find(' ').unwrap_or(inside.len());
            let name = &inside[..name_end];
            if name.is_empty()
                || name.bytes().any(|b| !b.is_ascii_lowercase() && !b.is_ascii_digit())
                || !is_allowed_tag(name)
            {
                return false;
            }
            let mut rest = &inside[name_end..];
            while !rest.is_empty() {
                let Some(after_sp) = rest.strip_prefix(' ') else {
                    return false;
                };
                if after_sp.is_empty() || after_sp.starts_with(' ') {
                    return false;
                }
                let a_end = after_sp
                    .bytes()
                    .position(|b| b == b' ' || b == b'=')
                    .unwrap_or(after_sp.len());
                let attr_name = &after_sp[..a_end];
                if attr_name.is_empty()
                    || attr_name
                        .bytes()
                        .any(|b| !b.is_ascii_lowercase() && b != b'-')
                {
                    return false;
                }
                let tail = &after_sp[a_end..];
                let (val, next_rest) = if let Some(after_eq) = tail.strip_prefix("=\"") {
                    let Some(q_end) = after_eq.find('"') else {
                        return false;
                    };
                    let v = &after_eq[..q_end];
                    if v.is_empty() || v.bytes().any(|b| matches!(b, b'&' | b'<' | b'>')) {
                        return false;
                    }
                    (v, &after_eq[q_end + 1..])
                } else if tail.is_empty() || tail.starts_with(' ') {
                    ("", tail)
                } else {
                    return false;
                };
                if !is_allowed_attr(name, attr_name, val) {
                    return false;
                }
                rest = next_rest;
            }
        }
        i = tag_end + 1;
    }
    true
}

/// Sanitizes pasted HTML markup using a strict tag and attribute allowlist.
///
/// Drops `<script>`, `<style>`, `<iframe>`, `<object>`, `<embed>`, `<svg>`, `<math>`, `<form>`,
/// and their inner content; removes all `on*` event handlers, inline `style`, and unsafe URLs
/// (`javascript:`, `vbscript:`, `data:text/html`, `data:image/svg+xml`); preserves safe rich
/// formatting markup (`<p>`, `<b>`, `<i>`, `<a href>`, `<img src>`, lists, tables, headings).
///
/// Returns [`Cow::Borrowed`] with zero heap allocations when `raw` is already clean.
pub fn sanitize_paste_html(raw: &str) -> Cow<'_, str> {
    if is_already_clean_html(raw) {
        return Cow::Borrowed(raw);
    }
    let bytes = raw.as_bytes();
    let mut out = String::with_capacity(raw.len());
    let mut i = 0usize;
    let mut drop_depth = 0usize;
    let mut drop_tag: Option<[u8; 16]> = None;
    let mut drop_tag_len = 0usize;

    while i < bytes.len() {
        let Some(rel_lt) = raw[i..].find('<') else {
            if drop_depth == 0 {
                out.push_str(&raw[i..]);
            }
            break;
        };
        if drop_depth == 0 && rel_lt > 0 {
            out.push_str(&raw[i..i + rel_lt]);
        }
        let tag_start = i + rel_lt;
        if raw[tag_start..].starts_with("<!--") {
            i = raw[tag_start + 4..]
                .find("-->")
                .map_or(bytes.len(), |p| tag_start + 4 + p + 3);
            continue;
        }
        if bytes.get(tag_start + 1).is_some_and(|&b| b == b'!' || b == b'?') {
            i = find_tag_end(bytes, tag_start + 2).map_or(bytes.len(), |end| end + 1);
            continue;
        }
        let Some(tag_end) = find_tag_end(bytes, tag_start + 1) else {
            if drop_depth == 0 {
                out.push_str("&lt;");
                out.push_str(&raw[tag_start + 1..]);
            }
            break;
        };
        let inside = raw[tag_start + 1..tag_end].trim();
        i = tag_end + 1;
        if inside.is_empty() {
            continue;
        }
        let (is_close, rest) = match inside.strip_prefix('/') {
            Some(r) => (true, r.trim_start()),
            None => (false, inside),
        };
        let name_end = rest
            .bytes()
            .position(|b| !b.is_ascii_alphanumeric() && b != b'-')
            .unwrap_or(rest.len());
        let name = &rest[..name_end];
        if name.is_empty() {
            continue;
        }
        if drop_depth > 0 {
            if let Some(ref dt) = drop_tag
                && let Ok(dt_str) = core::str::from_utf8(&dt[..drop_tag_len])
                && name.eq_ignore_ascii_case(dt_str)
            {
                if is_close {
                    drop_depth -= 1;
                    if drop_depth == 0 {
                        drop_tag = None;
                        drop_tag_len = 0;
                    }
                } else {
                    drop_depth += 1;
                }
            }
            continue;
        }
        if !is_close && is_dropped_container_tag(name) {
            let self_closing = rest.trim_end().ends_with('/');
            if !self_closing {
                let mut buf = [0u8; 16];
                let n = name.len().min(buf.len());
                buf[..n].copy_from_slice(&name.as_bytes()[..n]);
                drop_tag = Some(buf);
                drop_tag_len = n;
                drop_depth = 1;
            }
            continue;
        }
        if !is_allowed_tag(name) {
            continue;
        }
        if is_close {
            if !is_void_tag(name) {
                out.push_str("</");
                push_ascii_lower(&mut out, name);
                out.push('>');
            }
            continue;
        }
        out.push('<');
        push_ascii_lower(&mut out, name);
        let mut attr_rest = rest[name_end..].trim_end_matches('/').trim();
        while !attr_rest.is_empty() {
            let a_end = attr_rest
                .bytes()
                .position(|b| b.is_ascii_whitespace() || b == b'=' || b == b'/')
                .unwrap_or(attr_rest.len());
            let attr_name = &attr_rest[..a_end];
            attr_rest = attr_rest[a_end..].trim_start();
            let val = if let Some(after_eq) = attr_rest.strip_prefix('=') {
                let v = after_eq.trim_start();
                if let Some(q) = v.bytes().next().filter(|&b| b == b'"' || b == b'\'') {
                    let tail = &v[1..];
                    match tail.find(q as char) {
                        Some(end_q) => {
                            attr_rest = tail[end_q + 1..].trim_start();
                            &tail[..end_q]
                        }
                        None => {
                            attr_rest = "";
                            tail
                        }
                    }
                } else {
                    let v_end = v
                        .bytes()
                        .position(|b| b.is_ascii_whitespace())
                        .unwrap_or(v.len());
                    attr_rest = v[v_end..].trim_start();
                    &v[..v_end]
                }
            } else {
                ""
            };
            if !attr_name.is_empty() && is_allowed_attr(name, attr_name, val) {
                out.push(' ');
                push_ascii_lower(&mut out, attr_name);
                if !val.is_empty() {
                    out.push_str("=\"");
                    push_escaped_attr(&mut out, val);
                    out.push('"');
                }
            }
        }
        out.push('>');
    }
    Cow::Owned(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_html_blocks_xss_and_borrows_clean_markup() {
        let clean = "<p>Hello <strong>world</strong></p>";
        assert!(is_already_clean_html(clean));
        assert!(matches!(sanitize_paste_html(clean), Cow::Borrowed(s) if s == clean));
        let clean_attrs = "<p><a href=\"https://example.com/a\" title=\"ok\">hi</a> <img src=\"https://example.com/x.png\" alt=\"pic\"></p>";
        assert!(is_already_clean_html(clean_attrs));
        assert!(matches!(sanitize_paste_html(clean_attrs), Cow::Borrowed(s) if s == clean_attrs));
        assert_eq!(
            sanitize_paste_html("<img src=\"data:image/svg+xml;base64,PHN2Zz4=\" onerror=\"alert(1)\" alt=\"x\">"),
            "<img alt=\"x\">"
        );
        assert_eq!(
            sanitize_paste_html("<a href=\"java&#x09;script:alert(1)\">click</a>"),
            "<a>click</a>"
        );
        assert_eq!(
            sanitize_paste_html("<a href=\"https://example.com/a?b=1\">ok</a><svg><script>x</script></svg>"),
            "<a href=\"https://example.com/a?b=1\">ok</a>"
        );
        assert_eq!(
            sanitize_paste_html("<img src=\"data:image/png;base64,iVBOR\" alt=\"ok\">"),
            "<img src=\"data:image/png;base64,iVBOR\" alt=\"ok\">"
        );
    }
}
