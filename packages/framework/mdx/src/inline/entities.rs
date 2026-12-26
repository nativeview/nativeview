//! Backslash and character reference unescaper, and CommonMark link-label normalizer.

use nativeview_codec::html_entity;

/// Decode backslash ASCII-punctuation escapes and HTML character references in link destinations
/// and titles (per CommonMark §6.1 / §6.2).
pub(crate) fn unescape_and_decode(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let bytes = input.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 1 < bytes.len() && bytes[i + 1].is_ascii_punctuation() {
            out.push(bytes[i + 1] as char);
            i += 2;
            continue;
        }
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

/// Normalize a CommonMark link reference label (§4.7): trim, collapse internal Unicode whitespace
/// to a single ASCII space, and perform Unicode full case folding (including `ß` / `ẞ` -> `ss`).
pub(crate) fn normalize_link_label(raw: &str) -> String {
    let trimmed = raw.trim();
    let mut out = String::with_capacity(trimmed.len());
    let mut prev_ws = false;
    for ch in trimmed.chars() {
        if ch.is_whitespace() {
            if !prev_ws {
                out.push(' ');
                prev_ws = true;
            }
        } else {
            prev_ws = false;
            match ch {
                'ß' | 'ẞ' => out.push_str("ss"),
                _ => {
                    for lc in ch.to_lowercase() {
                        out.push(lc);
                    }
                }
            }
        }
    }
    out
}
