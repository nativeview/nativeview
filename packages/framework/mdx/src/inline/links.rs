//! Inline links, reference-style links/images, angle autolinks, and GFM autolink literals.

use std::collections::HashMap;

use super::entities::{normalize_link_label, unescape_and_decode};
use super::parse_code_span;

/// Resolved target of a CommonMark link reference definition (`[ref]: url "title"`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LinkDef {
    pub url: String,
    pub title: Option<String>,
}

/// Document-scoped map from normalized link label to [`LinkDef`].
pub(crate) type LinkDefMap = HashMap<String, LinkDef>;

/// Scan a balanced `[...]` bracket span at byte 0 of `rest`, respecting backslash escapes and
/// inline code spans. Returns `(inner_text, close_bracket_index)`.
pub(crate) fn parse_bracket_span(rest: &str) -> Option<(&str, usize)> {
    if !rest.starts_with('[') {
        return None;
    }
    let bytes = rest.as_bytes();
    let mut depth = 0usize;
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 1 < bytes.len() {
            i += 2;
            continue;
        }
        if bytes[i] == b'`'
            && let Some((_, span)) = parse_code_span(&rest[i..])
        {
            i += span;
            continue;
        }
        match bytes[i] {
            b'[' => depth += 1,
            b']' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Some((&rest[1..i], i));
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

/// Parse an inline link (`[text](url "title")`) or reference-style link (`[text][ref]`,
/// `[text][]`, `[text]`) starting at `[` in `rest`.
///
/// Returns `(label_slice, resolved_url, optional_title, consumed_bytes)`.
pub(crate) fn parse_link_or_image<'a>(
    rest: &'a str,
    defs: Option<&LinkDefMap>,
) -> Option<(&'a str, String, Option<String>, usize)> {
    let (label, close_bracket) = parse_bracket_span(rest)?;
    let after = &rest[close_bracket + 1..];

    // 1. Inline link: `[label](destination "title")`.
    if after.starts_with('(')
        && let Some((url, title, dest_consumed)) = parse_inline_dest(after)
    {
        return Some((label, url, title, close_bracket + 1 + dest_consumed));
    }

    // 2. Reference links (`[label][ref]`, `[label][]`, `[label]`).
    let defs = defs?;
    if after.starts_with('[') {
        // Full `[label][ref]` or collapsed `[label][]`.
        let (ref_raw, ref_close) = parse_bracket_span(after)?;
        let key_src = if ref_raw.trim().is_empty() {
            label
        } else {
            ref_raw
        };
        if key_src.len() > 999 || key_src.trim().is_empty() {
            return None;
        }
        let key = normalize_link_label(key_src);
        let def = defs.get(&key)?;
        return Some((
            label,
            def.url.clone(),
            def.title.clone(),
            close_bracket + 1 + ref_close + 1,
        ));
    }

    // Shortcut reference link: `[label]` (must not be followed by `[` with a label).
    if label.len() > 999 || label.trim().is_empty() {
        return None;
    }
    let key = normalize_link_label(label);
    let def = defs.get(&key)?;
    Some((label, def.url.clone(), def.title.clone(), close_bracket + 1))
}

fn parse_inline_dest(after_bracket: &str) -> Option<(String, Option<String>, usize)> {
    let bytes = after_bracket.as_bytes();
    if bytes.first() != Some(&b'(') {
        return None;
    }
    let mut i = 1usize;
    skip_ascii_ws(bytes, &mut i);
    if i >= bytes.len() {
        return None;
    }
    if bytes[i] == b')' {
        return Some((String::new(), None, i + 1));
    }

    // Destination: either `<...>` or bare balanced-paren URL.
    let url = if bytes[i] == b'<' {
        i += 1;
        let start = i;
        let mut found_gt = false;
        while i < bytes.len() {
            if bytes[i] == b'\\' && i + 1 < bytes.len() {
                i += 2;
                continue;
            }
            if bytes[i] == b'\n' || bytes[i] == b'<' {
                return None;
            }
            if bytes[i] == b'>' {
                found_gt = true;
                break;
            }
            i += 1;
        }
        if !found_gt {
            return None;
        }
        let raw = &after_bracket[start..i];
        i += 1; // '>'
        unescape_and_decode(raw)
    } else {
        let start = i;
        let mut paren_depth = 0usize;
        while i < bytes.len() {
            let b = bytes[i];
            if b == b'\\' && i + 1 < bytes.len() && bytes[i + 1].is_ascii_punctuation() {
                i += 2;
                continue;
            }
            if b.is_ascii_whitespace() || b.is_ascii_control() {
                break;
            }
            if b == b'(' {
                paren_depth += 1;
                if paren_depth > 32 {
                    return None;
                }
            } else if b == b')' {
                if paren_depth == 0 {
                    break;
                }
                paren_depth -= 1;
            }
            i += 1;
        }
        if paren_depth != 0 {
            return None;
        }
        unescape_and_decode(&after_bracket[start..i])
    };

    let ws_start = i;
    skip_ascii_ws(bytes, &mut i);
    if i >= bytes.len() {
        return None;
    }
    if bytes[i] == b')' {
        return Some((url, None, i + 1));
    }

    // Optional title must be separated from destination by whitespace.
    if i == ws_start {
        return None;
    }
    let (title, after_title) = parse_link_title(after_bracket, i)?;
    let mut end = after_title;
    skip_ascii_ws(bytes, &mut end);
    if bytes.get(end) != Some(&b')') {
        return None;
    }
    Some((url, Some(title), end + 1))
}

/// Parse a CommonMark link title (`"..."`, `'...'`, or `(...)`) starting at `start` in `src`.
pub(crate) fn parse_link_title(src: &str, start: usize) -> Option<(String, usize)> {
    let bytes = src.as_bytes();
    let open = *bytes.get(start)?;
    let close = match open {
        b'"' => b'"',
        b'\'' => b'\'',
        b'(' => b')',
        _ => return None,
    };
    let mut i = start + 1;
    let body_start = i;
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 1 < bytes.len() {
            i += 2;
            continue;
        }
        if open == b'(' && bytes[i] == b'(' {
            return None;
        }
        if bytes[i] == close {
            let raw = &src[body_start..i];
            return Some((unescape_and_decode(raw), i + 1));
        }
        i += 1;
    }
    None
}

fn skip_ascii_ws(bytes: &[u8], i: &mut usize) {
    while *i < bytes.len() && bytes[*i].is_ascii_whitespace() {
        *i += 1;
    }
}

/// Parse CommonMark angle-bracket URI (`<scheme:...>`) or email (`<user@host.tld>`) autolink.
pub(crate) fn parse_angle_autolink(rest: &str) -> Option<(String, usize)> {
    let close = rest.find('>')?;
    let inner = &rest[1..close];
    if inner.is_empty() || inner.contains(char::is_whitespace) || inner.contains('<') {
        return None;
    }
    // URI autolink: `[a-zA-Z][a-zA-Z0-9+.-]{1,31}:...`
    if let Some(colon) = inner.find(':') {
        let scheme = &inner[..colon];
        if (2..=32).contains(&scheme.len())
            && scheme.as_bytes()[0].is_ascii_alphabetic()
            && scheme
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'.' | b'-'))
        {
            return Some((inner.to_string(), close + 1));
        }
    }
    // Email autolink: `<local@domain.tld>`.
    if is_valid_email(inner) {
        return Some((format!("mailto:{inner}"), close + 1));
    }
    None
}

/// Parse GFM bare URL autolink literal (`http://...`, `https://...`, or `www....`) with
/// balanced-parenthesis and trailing-punctuation stripping per GFM §6.5.
pub(crate) fn parse_bare_url_autolink(rest: &str) -> Option<(String, usize)> {
    let is_www = rest.starts_with("www.");
    let prefix_len = if rest.starts_with("https://") {
        8
    } else if rest.starts_with("http://") {
        7
    } else if is_www {
        4
    } else {
        return None;
    };

    let mut end = 0usize;
    for (idx, ch) in rest.char_indices() {
        if ch.is_whitespace() || matches!(ch, '<' | '>' | '"' | '\'') {
            break;
        }
        end = idx + ch.len_utf8();
    }

    end = strip_gfm_trailing_punct(rest, end);
    if end <= prefix_len {
        return None;
    }

    let matched = &rest[..end];
    let host_part = matched[prefix_len..]
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("");
    if host_part.is_empty() || (is_www && !is_valid_gfm_domain(host_part)) {
        return None;
    }

    let url = if is_www {
        format!("http://{matched}")
    } else {
        matched.to_string()
    };
    Some((url, end))
}

/// Parse GFM bare email autolink literal (`user@example.com`) at byte 0 of `rest`.
pub(crate) fn parse_bare_email_autolink(rest: &str) -> Option<(String, usize)> {
    let bytes = rest.as_bytes();
    let mut i = 0usize;
    while i < bytes.len()
        && (bytes[i].is_ascii_alphanumeric() || matches!(bytes[i], b'.' | b'-' | b'_' | b'+'))
    {
        i += 1;
    }
    if i == 0 || bytes.get(i) != Some(&b'@') {
        return None;
    }
    let at = i;
    i += 1;
    while i < bytes.len()
        && (bytes[i].is_ascii_alphanumeric() || matches!(bytes[i], b'.' | b'-' | b'_'))
    {
        i += 1;
    }
    // Strip trailing dots per GFM §6.5.
    while i > at + 1 && bytes[i - 1] == b'.' {
        i -= 1;
    }
    let candidate = &rest[..i];
    if candidate.ends_with(['-', '_']) || !is_valid_email(candidate) {
        return None;
    }
    Some((format!("mailto:{candidate}"), i))
}

fn strip_gfm_trailing_punct(rest: &str, mut end: usize) -> usize {
    loop {
        if end == 0 {
            return 0;
        }
        let slice = &rest[..end];
        let Some(last) = slice.chars().next_back() else {
            return 0;
        };
        if matches!(last, '?' | '!' | '.' | ',' | ':' | '*' | '_' | '~') {
            end -= last.len_utf8();
            continue;
        }
        if last == ')' {
            let opens = slice.bytes().filter(|&b| b == b'(').count();
            let closes = slice.bytes().filter(|&b| b == b')').count();
            if closes > opens {
                end -= 1;
                continue;
            }
        }
        if last == ';' {
            // Strip trailing HTML entity reference (`&amp;`, etc.) per GFM §6.5.
            if let Some(amp) = slice.rfind('&') {
                let entity_body = &slice[amp + 1..end - 1];
                if !entity_body.is_empty()
                    && entity_body.bytes().all(|b| b.is_ascii_alphanumeric())
                {
                    end = amp;
                    continue;
                }
            }
            // Also strip bare trailing sentence semicolon.
            end -= 1;
            continue;
        }
        break;
    }
    end
}

fn is_valid_gfm_domain(host: &str) -> bool {
    let trimmed = host.trim_end_matches('.');
    let mut segments = trimmed.split('.');
    let mut count = 0usize;
    let mut prev = "";
    let mut last = "";
    for seg in &mut segments {
        if seg.is_empty()
            || !seg
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        {
            return false;
        }
        prev = last;
        last = seg;
        count += 1;
    }
    count >= 2 && !prev.contains('_') && !last.contains('_')
}

fn is_valid_email(s: &str) -> bool {
    let Some((local, domain)) = s.split_once('@') else {
        return false;
    };
    if local.is_empty()
        || domain.is_empty()
        || !local.bytes().all(|b| {
            b.is_ascii_alphanumeric()
                || matches!(
                    b,
                    b'.' | b'-' | b'_' | b'+' | b'!' | b'#' | b'$' | b'%' | b'&' | b'\'' | b'*'
                )
        })
    {
        return false;
    }
    let parts: Vec<&str> = domain.split('.').collect();
    if parts.len() < 2 {
        return false;
    }
    parts.iter().all(|p| {
        !p.is_empty()
            && !p.starts_with('-')
            && !p.ends_with('-')
            && p.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
    })
}
