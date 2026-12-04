//! Inert `application/x-nv-state` `StateSlab` hydration snapshot tag encoding and HTML-aware
//! extraction.

use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use base64::Engine as _;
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

fn scan_to_tag_end(bytes: &[u8], mut i: usize) -> usize {
    while i < bytes.len() {
        match bytes[i] {
            b'>' => return i + 1,
            b'"' | b'\'' => {
                let q = bytes[i];
                i += 1;
                while i < bytes.len() && bytes[i] != q {
                    i += 1;
                }
                if i < bytes.len() {
                    i += 1;
                }
            }
            _ => i += 1,
        }
    }
    bytes.len()
}

fn match_raw_text_tag(bytes: &[u8], start: usize) -> Option<(&'static [u8], usize)> {
    const RAW_TAGS: &[&[u8]] = &[b"script", b"style", b"textarea", b"title"];
    let rest = &bytes[start..];
    for &tag in RAW_TAGS {
        if rest.len() > tag.len()
            && rest[..tag.len()].eq_ignore_ascii_case(tag)
            && matches!(
                rest[tag.len()],
                b'>' | b'/' | b' ' | b'\t' | b'\n' | b'\r' | b'\x0c'
            )
        {
            return Some((tag, start + tag.len()));
        }
    }
    None
}

fn skip_raw_text_body(bytes: &[u8], mut i: usize, tag: &[u8]) -> usize {
    while i + 2 + tag.len() <= bytes.len() {
        if bytes[i] == b'<' && bytes[i + 1] == b'/' {
            let after_slash = &bytes[i + 2..];
            if after_slash.len() >= tag.len()
                && after_slash[..tag.len()].eq_ignore_ascii_case(tag)
            {
                let after_tag = i + 2 + tag.len();
                if after_tag == bytes.len()
                    || matches!(
                        bytes[after_tag],
                        b'>' | b'/' | b' ' | b'\t' | b'\n' | b'\r' | b'\x0c'
                    )
                {
                    let mut j = after_tag;
                    while j < bytes.len() && bytes[j] != b'>' {
                        j += 1;
                    }
                    return (j + 1).min(bytes.len());
                }
            }
        }
        i += 1;
    }
    bytes.len()
}

/// Extracts and Base64-decodes the latest complete `StateSlab` hydration snapshot tag embedded in
/// SSR HTML (`Ok(None)` when no snapshot tag is present).
///
/// Skips HTML comments (`<!-- ... -->`), non-snapshot raw-text/RCDATA elements (`<script>`,
/// `<style>`, `<textarea>`, `<title>`), and quoted tag attributes so fake tags in comments or
/// inline scripts cannot spoof a hydration snapshot.
pub fn extract_state_snapshot(html: &str) -> Result<Option<Vec<u8>>, SsrError> {
    let bytes = html.as_bytes();
    let mut i = 0usize;
    let mut latest_b64: Option<&str> = None;

    while i < bytes.len() {
        let Some(rel_lt) = html[i..].find('<') else {
            break;
        };
        i += rel_lt;
        let rest = &html[i..];

        if let Some(after_open) = rest.strip_prefix(STATE_SNAPSHOT_OPEN) {
            let Some(close_pos) = after_open.find(STATE_SNAPSHOT_CLOSE) else {
                return Err(SsrError::Render(
                    "unterminated application/x-nv-state snapshot tag".into(),
                ));
            };
            latest_b64 = Some(&after_open[..close_pos]);
            i += STATE_SNAPSHOT_OPEN.len() + close_pos + STATE_SNAPSHOT_CLOSE.len();
            continue;
        }

        if let Some(after_comment) = rest.strip_prefix("<!--") {
            if after_comment.starts_with('>') {
                i += 5;
            } else if after_comment.starts_with("->") {
                i += 6;
            } else if let Some(end_pos) = after_comment.find("-->") {
                i += 4 + end_pos + 3;
            } else {
                break;
            }
            continue;
        }

        if let Some((tag, after_name)) = match_raw_text_tag(bytes, i + 1) {
            let body_start = scan_to_tag_end(bytes, after_name);
            i = skip_raw_text_body(bytes, body_start, tag);
            continue;
        }

        if i + 1 < bytes.len() && (bytes[i + 1].is_ascii_alphabetic() || bytes[i + 1] == b'/') {
            i = scan_to_tag_end(bytes, i + 1);
            continue;
        }

        i += 1;
    }

    let Some(b64) = latest_b64 else {
        return Ok(None);
    };
    let decoded = BASE64_STANDARD
        .decode(b64.trim())
        .map_err(|err| SsrError::Render(format!("invalid base64 StateSlab snapshot: {err}")))?;
    Ok(Some(decoded))
}
