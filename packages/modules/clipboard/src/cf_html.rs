//! Portable Windows `CF_HTML` (`HTML Format`) header framing encoder and decoder.
//!
//! Microsoft's clipboard `HTML Format` wraps UTF-8 HTML with a fixed ASCII header whose byte
//! offsets (`StartHTML`, `EndHTML`, `StartFragment`, `EndFragment`) are 10-digit zero-padded
//! decimal UTF-8 byte offsets from the beginning of `Version:0.9`.

use nativeview_host_services::ServiceError;

use crate::contract::validate_clipboard_text;

const START_MARKER: &str = "<!--StartFragment-->";
const END_MARKER: &str = "<!--EndFragment-->";
const HTML_PREFIX: &str = "<html>\r\n<body>\r\n<!--StartFragment-->";
const HTML_SUFFIX: &str = "<!--EndFragment-->\r\n</body>\r\n</html>";

/// Exact byte length of the 5-line CF_HTML header block:
/// `Version:0.9\r\n` (13) + `StartHTML:0000000000\r\n` (22) + `EndHTML:0000000000\r\n` (20)
/// + `StartFragment:0000000000\r\n` (26) + `EndFragment:0000000000\r\n` (24) = 105 bytes.
pub const CF_HTML_HEADER_LEN: usize = 105;

/// Encodes UTF-8 HTML into a Windows `CF_HTML` (`HTML Format`) payload with accurate 10-digit
/// UTF-8 byte offsets.
///
/// - Rejects embedded NUL bytes with [`ServiceError::InvalidArg`].
/// - If `html` already contains both `<!--StartFragment-->` and `<!--EndFragment-->` markers in
///   order, preserves the document verbatim and computes offsets around the existing markers.
/// - Otherwise wraps `html` in `<html>\r\n<body>\r\n<!--StartFragment-->...<!--EndFragment-->\r\n</body>\r\n</html>`.
pub fn encode_cf_html(html: &str) -> Result<String, ServiceError> {
    let html = validate_clipboard_text(html)?;
    let start_html = CF_HTML_HEADER_LEN;

    let (body_prefix, body_suffix, start_fragment, end_fragment, end_html) =
        if let Some((frag_start, frag_end)) = find_marker_bounds(html) {
            (
                "",
                "",
                start_html + frag_start,
                start_html + frag_end,
                start_html + html.len(),
            )
        } else {
            let sf = start_html + HTML_PREFIX.len();
            let ef = sf + html.len();
            let eh = ef + HTML_SUFFIX.len();
            (HTML_PREFIX, HTML_SUFFIX, sf, ef, eh)
        };

    let mut out = String::with_capacity(end_html);
    use core::fmt::Write as _;
    let _ = write!(
        out,
        "Version:0.9\r\nStartHTML:{start_html:010}\r\nEndHTML:{end_html:010}\r\nStartFragment:{start_fragment:010}\r\nEndFragment:{end_fragment:010}\r\n"
    );
    debug_assert_eq!(out.len(), CF_HTML_HEADER_LEN);
    out.push_str(body_prefix);
    out.push_str(html);
    out.push_str(body_suffix);
    debug_assert_eq!(out.len(), end_html);
    Ok(out)
}

/// Decodes a Windows `CF_HTML` byte buffer into the UTF-8 HTML fragment string.
///
/// Trims any trailing NUL bytes (Win32 clipboard handles often carry a NUL terminator), then
/// extracts `StartFragment..EndFragment` from the header; falls back to `<!--StartFragment-->` /
/// `<!--EndFragment-->` markers, `StartHTML..EndHTML`, or raw UTF-8 if no CF_HTML header is
/// present. Returns [`ServiceError::Codec`] on invalid UTF-8 or corrupted offsets.
pub fn decode_cf_html(raw: &[u8]) -> Result<String, ServiceError> {
    // Strip trailing NUL padding commonly appended by Win32 clipboard producers.
    let end = raw.iter().position(|&b| b == 0).unwrap_or(raw.len());
    let bytes = &raw[..end];
    if bytes.is_empty() {
        return Ok(String::new());
    }

    let text = core::str::from_utf8(bytes)
        .map_err(|_| ServiceError::Codec("CF_HTML clipboard payload is not valid UTF-8".to_owned()))?;

    let mut start_html: Option<usize> = None;
    let mut end_html: Option<usize> = None;
    let mut start_fragment: Option<usize> = None;
    let mut end_fragment: Option<usize> = None;
    let mut has_version = false;

    for line in text.lines() {
        let trimmed = line.trim_end_matches('\r');
        if trimmed.is_empty() || trimmed.starts_with('<') {
            break;
        }
        if let Some((key, val)) = trimmed.split_once(':') {
            let k = key.trim();
            let v = val.trim();
            if k.eq_ignore_ascii_case("Version") {
                has_version = true;
            } else if k.eq_ignore_ascii_case("StartHTML") {
                start_html = parse_offset(v);
            } else if k.eq_ignore_ascii_case("EndHTML") {
                end_html = parse_offset(v);
            } else if k.eq_ignore_ascii_case("StartFragment") {
                start_fragment = parse_offset(v);
            } else if k.eq_ignore_ascii_case("EndFragment") {
                end_fragment = parse_offset(v);
            }
        }
    }

    if let (Some(sf), Some(ef)) = (start_fragment, end_fragment) {
        if sf <= ef && ef <= bytes.len() {
            if let Ok(slice) = core::str::from_utf8(&bytes[sf..ef]) {
                return Ok(slice.to_owned());
            }
            return Err(ServiceError::Codec(
                "CF_HTML StartFragment..EndFragment is not aligned on UTF-8 boundaries".to_owned(),
            ));
        }
        return Err(ServiceError::Codec(
            "CF_HTML StartFragment..EndFragment offsets out of bounds".to_owned(),
        ));
    }

    if let Some((ms, me)) = find_marker_bounds(text) {
        return Ok(text[ms..me].to_owned());
    }

    if let (Some(sh), Some(eh)) = (start_html, end_html) {
        if sh <= eh && eh <= bytes.len() {
            let slice = core::str::from_utf8(&bytes[sh..eh]).map_err(|_| {
                ServiceError::Codec("CF_HTML StartHTML..EndHTML is not valid UTF-8".to_owned())
            })?;
            return Ok(slice.to_owned());
        }
        return Err(ServiceError::Codec(
            "CF_HTML StartHTML..EndHTML offsets out of bounds".to_owned(),
        ));
    }

    if has_version {
        return Err(ServiceError::Codec(
            "CF_HTML header missing valid fragment or HTML byte offsets".to_owned(),
        ));
    }

    Ok(text.to_owned())
}

fn find_marker_bounds(s: &str) -> Option<(usize, usize)> {
    let start_idx = s.find(START_MARKER)?;
    let content_start = start_idx + START_MARKER.len();
    let rel_end = s[content_start..].find(END_MARKER)?;
    Some((content_start, content_start + rel_end))
}

fn parse_offset(val: &str) -> Option<usize> {
    if val.is_empty() || val.starts_with('-') {
        return None;
    }
    val.parse::<usize>().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_ascii_empty_multibyte_and_large() {
        for sample in [
            "",
            "<b>Hello</b>",
            "<p>caf\u{e9} 🚀 日本語 &amp; § 433</p>",
            &format!("<div>{}</div>", "ÄÖÜ🚀".repeat(5_000)),
        ] {
            let framed = encode_cf_html(sample).unwrap();
            assert!(framed.starts_with("Version:0.9\r\nStartHTML:0000000105\r\n"));
            assert_eq!(decode_cf_html(framed.as_bytes()).unwrap(), sample);

            // Also verify trailing NUL termination (as produced by Win32 GlobalAlloc).
            let mut nul_terminated = framed.into_bytes();
            nul_terminated.push(0);
            assert_eq!(decode_cf_html(&nul_terminated).unwrap(), sample);
        }
    }

    #[test]
    fn preserves_existing_fragment_markers_and_computes_utf8_byte_offsets() {
        let doc = "<html><body><header>日本語</header><!--StartFragment--><em>🚀 hi</em><!--EndFragment--></body></html>";
        let framed = encode_cf_html(doc).unwrap();
        assert_eq!(decode_cf_html(framed.as_bytes()).unwrap(), "<em>🚀 hi</em>");
        // Header + verbatim document, no double wrapping.
        assert_eq!(framed.len(), CF_HTML_HEADER_LEN + doc.len());
    }

    #[test]
    fn rejects_nul_out_of_bounds_mid_char_and_invalid_utf8() {
        assert!(matches!(
            encode_cf_html("<b>bad\0nul</b>"),
            Err(ServiceError::InvalidArg(_))
        ));

        // Out-of-bounds fragment offsets.
        let oob = "Version:0.9\r\nStartHTML:0000000105\r\nEndHTML:0000000200\r\nStartFragment:0000000141\r\nEndFragment:0000009999\r\n<html></html>";
        assert!(matches!(decode_cf_html(oob.as_bytes()), Err(ServiceError::Codec(_))));

        // Offset slicing right through a 4-byte UTF-8 emoji.
        let raw = encode_cf_html("🚀").unwrap();
        let bad_mid = raw.replace("EndFragment:0000000145", "EndFragment:0000000143");
        assert!(matches!(
            decode_cf_html(bad_mid.as_bytes()),
            Err(ServiceError::Codec(_))
        ));

        // Invalid UTF-8 bytes.
        assert!(matches!(
            decode_cf_html(&[0xFF, 0xFE, 0xFD]),
            Err(ServiceError::Codec(_))
        ));
    }

    #[test]
    fn decodes_marker_fallback_and_plain_html_without_header() {
        let no_hdr = "<html><body><!--StartFragment--><i>hi</i><!--EndFragment--></body></html>";
        assert_eq!(decode_cf_html(no_hdr.as_bytes()).unwrap(), "<i>hi</i>");
        assert_eq!(decode_cf_html(b"<span>raw</span>").unwrap(), "<span>raw</span>");
        assert_eq!(decode_cf_html(b"").unwrap(), "");
    }
}
