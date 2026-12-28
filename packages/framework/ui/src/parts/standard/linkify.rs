//! Linear-time, zero-regex URL and email segment splitter for [`crate::LinkifiedText`].

/// Classification of an auto-linked span produced by [`split_linkified_segments`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LinkifiedKind {
    /// Safe HTTP/HTTPS web URL.
    Url,
    /// Safe email address (`mailto:`).
    Email,
}

/// One plain or linkified text segment produced by [`split_linkified_segments`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkifiedSegment<'a> {
    /// Inert plain text run.
    Plain(&'a str),
    /// Sanitized clickable link span.
    Link {
        /// Original visible slice inside the input string.
        text: &'a str,
        /// Sanitized canonical target (`https://...`, `http://...`, or `mailto:...`).
        href: String,
        /// Whether this link is a web URL or an email address.
        kind: LinkifiedKind,
    },
}

/// Strictly O(n), zero-regex scanner splitting `text` into plain runs and safe HTTP(S)/email links.
pub fn split_linkified_segments<'a>(
    text: &'a str,
    linkify_emails: bool,
) -> Vec<LinkifiedSegment<'a>> {
    split_linkified_segments_with_steps(text, linkify_emails).0
}

/// Same as [`split_linkified_segments`], also returning the exact number of inner scan steps
/// performed so tests can assert deterministic O(N) complexity without flaky wall-clock timers.
pub fn split_linkified_segments_with_steps<'a>(
    text: &'a str,
    linkify_emails: bool,
) -> (Vec<LinkifiedSegment<'a>>, usize) {
    if text.is_empty() {
        return (Vec::new(), 0);
    }
    let (bytes, len) = (text.as_bytes(), text.len());
    let (mut out, mut plain_start, mut i, mut steps) = (Vec::new(), 0usize, 0usize, 0usize);
    let mut prev_char: Option<char> = None;
    while i < len {
        steps += 1;
        let at_boundary = prev_char.is_none_or(is_token_lead_boundary);
        if at_boundary && let Some((end, href, kind)) = try_match_url(text, bytes, i, &mut steps) {
            if i > plain_start {
                out.push(LinkifiedSegment::Plain(&text[plain_start..i]));
            }
            out.push(LinkifiedSegment::Link {
                text: &text[i..end],
                href,
                kind,
            });
            prev_char = text[i..end].chars().next_back();
            i = end;
            plain_start = end;
            continue;
        }
        if linkify_emails
            && at_boundary
            && let Some((end, href)) = try_match_email(text, bytes, i, &mut steps)
        {
            if i > plain_start {
                out.push(LinkifiedSegment::Plain(&text[plain_start..i]));
            }
            out.push(LinkifiedSegment::Link {
                text: &text[i..end],
                href,
                kind: LinkifiedKind::Email,
            });
            prev_char = text[i..end].chars().next_back();
            i = end;
            plain_start = end;
            continue;
        }
        let ch = text[i..].chars().next().unwrap_or('\0');
        prev_char = Some(ch);
        i += ch.len_utf8();
    }
    if plain_start < len {
        out.push(LinkifiedSegment::Plain(&text[plain_start..]));
    }
    (out, steps)
}

#[inline]
fn is_bidi_control(ch: char) -> bool {
    matches!(
        ch,
        '\u{202A}'..='\u{202E}'
            | '\u{2066}'..='\u{2069}'
            | '\u{200E}'
            | '\u{200F}'
            | '\u{061C}'
    )
}

#[inline]
fn is_cjk_stop_punct(ch: char) -> bool {
    matches!(
        ch,
        '。' | '、' | '，' | '；' | '：' | '！' | '？' | '）' | '】' | '」' | '』' | '》'
    )
}

#[inline]
fn is_token_lead_boundary(ch: char) -> bool {
    ch.is_whitespace()
        || ch.is_control()
        || is_bidi_control(ch)
        || is_cjk_stop_punct(ch)
        || matches!(
            ch,
            '(' | '[' | '{' | '<' | '"' | '\'' | '`' | ',' | ';' | '（' | '【' | '「' | '『' | '《'
        )
}

#[inline]
fn is_url_body_char(ch: char) -> bool {
    !ch.is_whitespace()
        && !ch.is_control()
        && !is_bidi_control(ch)
        && !is_cjk_stop_punct(ch)
        && !matches!(ch, '<' | '>' | '"' | '`')
}

#[inline]
fn starts_with_ascii_ci(bytes: &[u8], start: usize, needle_lower: &[u8]) -> bool {
    bytes
        .get(start..start + needle_lower.len())
        .is_some_and(|s| {
            s.iter()
                .zip(needle_lower.iter())
                .all(|(&a, &b)| a.to_ascii_lowercase() == b)
        })
}

fn try_match_url(
    text: &str,
    bytes: &[u8],
    start: usize,
    steps: &mut usize,
) -> Option<(usize, String, LinkifiedKind)> {
    let (prefix_len, prepend_https) = if starts_with_ascii_ci(bytes, start, b"https://") {
        (8, false)
    } else if starts_with_ascii_ci(bytes, start, b"http://") {
        (7, false)
    } else if starts_with_ascii_ci(bytes, start, b"www.") {
        (4, true)
    } else {
        return None;
    };

    // Validate authority FIRST before scanning any path/query/remainder so malformed
    // comma-separated runs fail in O(authority_len), keeping the full scanner strictly O(N).
    let auth_start = start + prefix_len;
    let mut auth_end = auth_start;
    while auth_end < bytes.len()
        && (bytes[auth_end].is_ascii_alphanumeric()
            || matches!(bytes[auth_end], b'.' | b'-' | b':'))
    {
        auth_end += 1;
        *steps += 1;
    }

    let has_path = auth_end < bytes.len() && matches!(bytes[auth_end], b'/' | b'?' | b'#');
    // Only strip trailing sentence punctuation (`.` / `:`) from the authority when the authority
    // terminates the URL — NEVER mid-URL before `/`, `?`, or `#` (rejecting e.g. `:443:/docs`).
    let mut validated_auth_end = auth_end;
    if !has_path {
        while validated_auth_end > auth_start
            && matches!(bytes[validated_auth_end - 1], b'.' | b':')
        {
            validated_auth_end -= 1;
            *steps += 1;
        }
    }
    if !is_valid_url_authority(text.get(auth_start..validated_auth_end)?, prepend_https) {
        return None;
    }
    if let Some(next) = text.get(auth_end..)?.chars().next()
        && !matches!(
            next,
            '/' | '?' | '#' | ',' | ';' | '!' | ')' | ']' | '}' | '\'' | '"' | '`' | '<' | '>'
        )
        && !next.is_whitespace()
        && !next.is_control()
        && !is_bidi_control(next)
        && !is_cjk_stop_punct(next)
    {
        return None;
    }

    let (mut end, mut parens, mut brackets, mut braces) = (
        if has_path {
            auth_end
        } else {
            validated_auth_end
        },
        0i32,
        0i32,
        0i32,
    );
    if has_path {
        for ch in text.get(end..)?.chars() {
            if !is_url_body_char(ch) {
                break;
            }
            match ch {
                '(' => parens += 1,
                ')' => parens -= 1,
                '[' => brackets += 1,
                ']' => brackets -= 1,
                '{' => braces += 1,
                '}' => braces -= 1,
                _ => {}
            }
            end += ch.len_utf8();
            *steps += 1;
        }
        end = trim_trailing_url_punct(bytes, start, end, parens, brackets, braces, steps);
    }
    if end <= auth_start {
        return None;
    }
    let candidate = text.get(start..end)?;
    let href = if prepend_https {
        format!("https://{candidate}")
    } else {
        candidate.to_owned()
    };
    Some((end, href, LinkifiedKind::Url))
}

#[inline]
fn is_valid_dns_label(label: &str) -> bool {
    !label.is_empty()
        && !label.starts_with('-')
        && !label.ends_with('-')
        && label
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        && label.bytes().any(|b| b.is_ascii_alphanumeric())
}

fn is_valid_url_authority(authority: &str, require_dot: bool) -> bool {
    let (host, port_opt) = match authority.split_once(':') {
        Some((h, p)) => (h, Some(p)),
        None => (authority, None),
    };
    if let Some(port) = port_opt
        && (port.is_empty()
            || !port.bytes().all(|b| b.is_ascii_digit())
            || port.parse::<u16>().ok().filter(|&p| p > 0).is_none())
    {
        return false;
    }
    if host.is_empty() || host.starts_with('.') || host.ends_with('.') || host.contains("..") {
        return false;
    }
    let has_dot = host.contains('.');
    if (require_dot && !has_dot) || (!has_dot && !host.eq_ignore_ascii_case("localhost")) {
        return false;
    }
    host.split('.').all(is_valid_dns_label)
}

fn trim_trailing_url_punct(
    bytes: &[u8],
    start: usize,
    mut end: usize,
    mut parens: i32,
    mut brackets: i32,
    mut braces: i32,
    steps: &mut usize,
) -> usize {
    while end > start {
        match bytes[end - 1] {
            b'.' | b',' | b';' | b':' | b'!' | b'?' | b'\'' | b'"' | b'`' => {
                end -= 1;
                *steps += 1;
            }
            b')' if parens < 0 => {
                parens += 1;
                end -= 1;
                *steps += 1;
            }
            b']' if brackets < 0 => {
                brackets += 1;
                end -= 1;
                *steps += 1;
            }
            b'}' if braces < 0 => {
                braces += 1;
                end -= 1;
                *steps += 1;
            }
            _ => break,
        }
    }
    end
}

fn try_match_email(
    text: &str,
    bytes: &[u8],
    start: usize,
    steps: &mut usize,
) -> Option<(usize, String)> {
    if !bytes[start].is_ascii_alphanumeric() {
        return None;
    }
    let mut cur = start;
    while cur < bytes.len()
        && (bytes[cur].is_ascii_alphanumeric()
            || matches!(bytes[cur], b'.' | b'_' | b'%' | b'+' | b'-'))
    {
        cur += 1;
        *steps += 1;
    }
    if cur == start || cur >= bytes.len() || bytes[cur] != b'@' {
        return None;
    }
    let local = &text[start..cur];
    if local.starts_with('.') || local.ends_with('.') || local.contains("..") {
        return None;
    }
    let domain_start = cur + 1;
    cur = domain_start;
    while cur < bytes.len()
        && (bytes[cur].is_ascii_alphanumeric() || matches!(bytes[cur], b'.' | b'-'))
    {
        cur += 1;
        *steps += 1;
    }
    while cur > domain_start && bytes[cur - 1] == b'.' {
        cur -= 1;
        *steps += 1;
    }
    let domain = &text[domain_start..cur];
    if domain.is_empty()
        || domain.starts_with('.')
        || domain.contains("..")
        || !domain.split('.').all(is_valid_dns_label)
    {
        return None;
    }
    let tld = &domain[domain.rfind('.')? + 1..];
    if tld.len() < 2 || !tld.bytes().all(|b| b.is_ascii_alphabetic()) {
        return None;
    }
    if cur < bytes.len() && (bytes[cur].is_ascii_alphanumeric() || bytes[cur] == b'@') {
        return None;
    }
    Some((cur, format!("mailto:{}", &text[start..cur])))
}
