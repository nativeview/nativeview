//! Inert `application/x-nv-state` `StateSlab` hydration snapshot tag encoding and HTML-aware
//! extraction.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use nativeview_backend_web::push_script_data_escaped;
use nativeview_reactive::SNAPSHOT_HEADER_BYTES;

use crate::SsrError;

/// Inert script MIME type used to embed Base64 `StateSlab` snapshots with strict zero-inline-JS CSP.
pub const STATE_SNAPSHOT_SCRIPT_TYPE: &str = "application/x-nv-state";

const STATE_SNAPSHOT_OPEN: &str =
    "<script type=\"application/x-nv-state\" data-nv-state=\"snapshot\">";
const STATE_SNAPSHOT_CLOSE: &str = "</script><template data-nv-state-ack></template>";

/// Appends an inert `StateSlab` hydration snapshot payload with its parser-completion ack:
/// `<script type="application/x-nv-state" data-nv-state="snapshot">{b64}</script><template data-nv-state-ack></template>\n`.
///
/// Escapes any case-insensitive `</script` and `<!--` sequences via
/// [`push_script_data_escaped`] so untrusted callers can never break out of the `<script>` tag.
pub fn push_state_snapshot_tag(base64_state: &str, out: &mut String) {
    out.push_str(STATE_SNAPSHOT_OPEN);
    push_script_data_escaped(base64_state, out);
    out.push_str(STATE_SNAPSHOT_CLOSE);
    out.push('\n');
}

#[inline]
pub(crate) fn has_state_slots(snapshot: &[u8]) -> bool {
    snapshot.len() > SNAPSHOT_HEADER_BYTES
}

#[inline]
fn is_html_space(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | b'\x0c' | b'\r')
}

#[derive(Clone, Copy)]
enum TagState {
    TagName,
    BeforeAttrName,
    AttrName,
    AfterAttrName,
    BeforeAttrValue,
    DoubleQuotedAttrValue,
    SingleQuotedAttrValue,
    UnquotedAttrValue,
}

// WHATWG HTML5 §13.2.5.8 and §13.2.5.32–40: quotes only begin a quoted attribute value
// immediately after `=` (+ optional ASCII whitespace), never inside unquoted attribute values.
fn scan_to_tag_end(bytes: &[u8], mut i: usize) -> usize {
    let mut state = TagState::TagName;
    while i < bytes.len() {
        let b = bytes[i];
        i += 1;
        state = match state {
            TagState::TagName => match b {
                b'>' => return i,
                b'/' => TagState::BeforeAttrName,
                _ if is_html_space(b) => TagState::BeforeAttrName,
                _ => TagState::TagName,
            },
            TagState::BeforeAttrName => match b {
                b'>' => return i,
                b'/' => TagState::BeforeAttrName,
                _ if is_html_space(b) => TagState::BeforeAttrName,
                _ => TagState::AttrName,
            },
            TagState::AttrName => match b {
                b'>' => return i,
                b'=' => TagState::BeforeAttrValue,
                b'/' => TagState::BeforeAttrName,
                _ if is_html_space(b) => TagState::AfterAttrName,
                _ => TagState::AttrName,
            },
            TagState::AfterAttrName => match b {
                b'>' => return i,
                b'=' => TagState::BeforeAttrValue,
                b'/' => TagState::BeforeAttrName,
                _ if is_html_space(b) => TagState::AfterAttrName,
                _ => TagState::AttrName,
            },
            TagState::BeforeAttrValue => match b {
                b'>' => return i,
                b'"' => TagState::DoubleQuotedAttrValue,
                b'\'' => TagState::SingleQuotedAttrValue,
                _ if is_html_space(b) => TagState::BeforeAttrValue,
                _ => TagState::UnquotedAttrValue,
            },
            TagState::DoubleQuotedAttrValue => match b {
                b'"' => TagState::BeforeAttrName,
                _ => TagState::DoubleQuotedAttrValue,
            },
            TagState::SingleQuotedAttrValue => match b {
                b'\'' => TagState::BeforeAttrName,
                _ => TagState::SingleQuotedAttrValue,
            },
            TagState::UnquotedAttrValue => match b {
                b'>' => return i,
                _ if is_html_space(b) => TagState::BeforeAttrName,
                _ => TagState::UnquotedAttrValue,
            },
        };
    }
    bytes.len()
}

fn starts_tag(rest: &[u8], name: &[u8]) -> bool {
    matches!(
        rest.get(name.len()),
        Some(b'>' | b'/' | b' ' | b'\t' | b'\n' | b'\r' | b'\x0c')
    ) && rest[..name.len()].eq_ignore_ascii_case(name)
}

fn raw_text_tag(rest: &[u8]) -> Option<&'static [u8]> {
    // The hydration client always parses with scripting enabled.
    const RAW_TAGS: &[&[u8]] = &[
        b"script",
        b"style",
        b"textarea",
        b"title",
        b"iframe",
        b"xmp",
        b"noembed",
        b"noframes",
        b"noscript",
    ];
    RAW_TAGS.iter().copied().find(|tag| starts_tag(rest, tag))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ScriptState {
    Data,
    Escaped,
    DoubleEscaped,
}

/// Return the position of the appropriate closing tag. In double-escaped
/// script data, the first closing script only leaves the double-escaped state.
fn raw_text_end(bytes: &[u8], mut i: usize, tag: &[u8]) -> Option<usize> {
    let mut state = ScriptState::Data;
    while i < bytes.len() {
        let rest = &bytes[i..];
        if rest.starts_with(b"</") && starts_tag(&rest[2..], tag) {
            if state != ScriptState::DoubleEscaped {
                return Some(i);
            }
            state = ScriptState::Escaped;
            i += 2 + tag.len();
        } else if tag == b"script" && state == ScriptState::Data && rest.starts_with(b"<!--") {
            state = ScriptState::Escaped;
            i += 2; // The two hyphens can also start the closing sequence.
        } else if state != ScriptState::Data && rest.starts_with(b"-->") {
            state = ScriptState::Data;
            i += 3;
        } else if state == ScriptState::Escaped && rest[0] == b'<' && starts_tag(&rest[1..], tag) {
            state = ScriptState::DoubleEscaped;
            i += 1 + tag.len();
        } else {
            i += 1;
        }
    }
    None
}

/// Extracts and Base64-decodes the latest complete `StateSlab` hydration snapshot tag embedded in
/// SSR HTML (`Ok(None)` when no snapshot tag is present).
///
/// Only paired script and acknowledgment tags in the live document count.
/// Ignore template contents, raw text, quoted attributes, and comments.
pub fn extract_state_snapshot(html: &str) -> Result<Option<Vec<u8>>, SsrError> {
    let bytes = html.as_bytes();
    let mut i = 0usize;
    let mut template_depth = 0usize;
    let mut latest_b64 = None;

    while let Some(rel_lt) = html[i..].find('<') {
        i += rel_lt;
        let rest = &html[i..];
        if let Some(comment) = rest.strip_prefix("<!--") {
            if comment.starts_with('>') {
                i += 5;
            } else if comment.starts_with("->") {
                i += 6;
            } else if let Some(end) = comment.as_bytes().iter().enumerate().find_map(|(j, &b)| {
                (b == b'>'
                    && (comment.as_bytes()[..j].ends_with(b"--")
                        || comment.as_bytes()[..j].ends_with(b"--!")))
                .then_some(j)
            }) {
                i += 4 + end + 1;
            } else {
                break;
            }
            continue;
        }

        let name = &bytes[i + 1..];
        if starts_tag(name, b"plaintext") {
            break;
        }
        if starts_tag(name, b"template") {
            template_depth += 1;
        } else if starts_tag(name, b"/template") {
            template_depth = template_depth.saturating_sub(1);
        } else if let Some(tag) = raw_text_tag(name) {
            let start = scan_to_tag_end(bytes, i + 1 + tag.len());
            let snapshot = template_depth == 0 && rest.starts_with(STATE_SNAPSHOT_OPEN);
            let Some(end) = raw_text_end(bytes, start, tag) else {
                if snapshot {
                    return Err(SsrError::Render(
                        "unterminated application/x-nv-state snapshot tag".into(),
                    ));
                }
                break;
            };
            if snapshot && html[end..].starts_with(STATE_SNAPSHOT_CLOSE) {
                latest_b64 = Some(&html[start..end]);
                i = end + STATE_SNAPSHOT_CLOSE.len();
            } else {
                i = scan_to_tag_end(bytes, end + 2 + tag.len());
            }
            continue;
        }

        if name.first().is_some_and(u8::is_ascii_alphabetic) {
            i = scan_to_tag_end(bytes, i + 1);
        } else if name.first() == Some(&b'/') {
            if name.get(1).is_some_and(u8::is_ascii_alphabetic) {
                i = scan_to_tag_end(bytes, i + 2);
            } else {
                i += rest.find('>').map_or(rest.len(), |end| end + 1);
            }
        } else if matches!(name.first(), Some(b'!' | b'?')) {
            i += rest.find('>').map_or(rest.len(), |end| end + 1);
        } else {
            i += 1;
        }
    }

    let Some(b64) = latest_b64 else {
        return Ok(None);
    };
    let decoded = BASE64_STANDARD
        .decode(b64.trim())
        .map_err(|err| SsrError::Render(format!("invalid base64 StateSlab snapshot: {err}")))?;
    Ok(Some(decoded))
}
