//! RFC 8288 `Link` header values.

/// Splits an RFC 8288 `Link` header value on top-level commas, ignoring commas inside `<...>`
/// URI-References and `"..."` quoted parameter values (with `\` escapes).
pub(crate) fn split_rfc8288_link_entries(header: &str) -> Vec<&str> {
    let mut entries = Vec::new();
    let mut start = 0usize;
    let mut in_angle = false;
    let mut in_quotes = false;
    let mut escaped = false;

    for (idx, ch) in header.char_indices() {
        if in_quotes {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_quotes = false;
            }
            continue;
        }
        if in_angle {
            if ch == '>' {
                in_angle = false;
            }
            continue;
        }
        match ch {
            '<' => in_angle = true,
            '"' => in_quotes = true,
            ',' => {
                let part = header[start..idx].trim();
                if !part.is_empty() {
                    entries.push(part);
                }
                start = idx + 1;
            }
            _ => {}
        }
    }
    let tail = header[start..].trim();
    if !tail.is_empty() {
        entries.push(tail);
    }
    entries
}
