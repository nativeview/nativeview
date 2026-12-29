//! Bounded `<iframe>` content-height `postMessage` formatting and strict JSON parsing.

use core::fmt;

use crate::policy::{MAX_CONTENT_HEIGHT_MSG_BYTES, MAX_CONTENT_HEIGHT_PX};

/// Structured `postMessage` envelope `"type"` identifier used by embedded documents to report
/// their measured document height in CSS pixels.
pub const WEBVIEW_CONTENT_HEIGHT_MSG_TYPE: &str = "nv:webview:height";

/// Validated measured iframe content height in CSS pixels (`1..=MAX_CONTENT_HEIGHT_PX`).
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct IframeContentHeightPx(pub u32);

impl IframeContentHeightPx {
    /// Returns the raw CSS pixel height.
    #[must_use]
    #[inline]
    pub const fn raw(self) -> u32 {
        self.0
    }

    /// Returns the raw CSS pixel height.
    #[must_use]
    #[inline]
    pub const fn get(self) -> u32 {
        self.0
    }
}

impl fmt::Display for IframeContentHeightPx {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// Validates a raw floating-point CSS pixel height into a bounded [`IframeContentHeightPx`].
///
/// Rejects `NaN`, infinities, `<= 0.0`, and values whose ceiling exceeds
/// [`MAX_CONTENT_HEIGHT_PX`]. Uses `ceil()` so fractional document heights never clip.
#[must_use]
#[inline]
pub fn sanitize_content_height_px(raw: f64) -> Option<IframeContentHeightPx> {
    if !raw.is_finite() || raw <= 0.0 {
        return None;
    }
    let ceiled = raw.ceil();
    if !ceiled.is_finite() || ceiled < 1.0 || ceiled > (MAX_CONTENT_HEIGHT_PX as f64) {
        return None;
    }
    Some(IframeContentHeightPx(ceiled as u32))
}

/// Formats a canonical content-height `postMessage` JSON payload for `height`.
#[must_use]
pub fn format_content_height_message(height: IframeContentHeightPx) -> String {
    format!(
        "{{\"type\":\"{}\",\"height\":{}}}",
        WEBVIEW_CONTENT_HEIGHT_MSG_TYPE, height.0
    )
}

#[inline]
fn skip_json_ws(bytes: &[u8], i: usize) -> usize {
    bytes.get(i..).map_or(i, |rest| {
        i + rest
            .iter()
            .take_while(|b| matches!(b, b' ' | b'\t' | b'\r' | b'\n'))
            .count()
    })
}

fn parse_simple_json_string<'a>(s: &'a str, bytes: &[u8], i: usize) -> Option<(&'a str, usize)> {
    if bytes.get(i).copied() != Some(b'"') {
        return None;
    }
    let start = i + 1;
    let mut j = start;
    while j < bytes.len() {
        let b = bytes[j];
        if b == b'"' {
            return Some((s.get(start..j)?, j + 1));
        }
        // Reject escapes and control bytes inside our fixed ASCII key/type tokens.
        if b == b'\\' || b < 0x20 || b == 0x7F {
            return None;
        }
        j += 1;
    }
    None
}

fn parse_positive_json_number(s: &str, bytes: &[u8], i: usize) -> Option<(f64, usize)> {
    let start = i;
    let mut j = i;
    if j >= bytes.len() || !bytes[j].is_ascii_digit() {
        return None;
    }
    if bytes[j] == b'0' {
        j += 1;
        if bytes.get(j).is_some_and(u8::is_ascii_digit) {
            return None;
        }
    } else {
        while j < bytes.len() && bytes[j].is_ascii_digit() {
            j += 1;
        }
    }
    if bytes.get(j).copied() == Some(b'.') {
        j += 1;
        if j >= bytes.len() || !bytes[j].is_ascii_digit() {
            return None;
        }
        while j < bytes.len() && bytes[j].is_ascii_digit() {
            j += 1;
        }
    }
    let num_str = s.get(start..j)?;
    let value: f64 = num_str.parse().ok()?;
    Some((value, j))
}

/// Strictly parses a structured `postMessage` content-height JSON envelope of the exact form
/// `{"type":"nv:webview:height","height":<number>}` (keys accepted in either order).
///
/// Rejects oversized payloads (`> 256` bytes), extra/duplicate keys, non-numeric heights,
/// `<= 0`, `NaN`/`Infinity`, values exceeding [`MAX_CONTENT_HEIGHT_PX`], and trailing garbage.
#[must_use]
pub fn parse_content_height_message(body: &str) -> Option<IframeContentHeightPx> {
    if body.is_empty() || body.len() > MAX_CONTENT_HEIGHT_MSG_BYTES {
        return None;
    }
    let bytes = body.as_bytes();
    let mut i = skip_json_ws(bytes, 0);
    if bytes.get(i).copied() != Some(b'{') {
        return None;
    }
    i = skip_json_ws(bytes, i + 1);

    let mut saw_type = false;
    let mut height: Option<IframeContentHeightPx> = None;

    for field_idx in 0..2 {
        if field_idx > 0 {
            if bytes.get(i).copied() != Some(b',') {
                return None;
            }
            i = skip_json_ws(bytes, i + 1);
        }
        let (key, next) = parse_simple_json_string(body, bytes, i)?;
        i = skip_json_ws(bytes, next);
        if bytes.get(i).copied() != Some(b':') {
            return None;
        }
        i = skip_json_ws(bytes, i + 1);
        match key {
            "type" if !saw_type => {
                let (val, next_i) = parse_simple_json_string(body, bytes, i)?;
                if val != WEBVIEW_CONTENT_HEIGHT_MSG_TYPE {
                    return None;
                }
                saw_type = true;
                i = next_i;
            }
            "height" if height.is_none() => {
                let (val, next_i) = parse_positive_json_number(body, bytes, i)?;
                height = Some(sanitize_content_height_px(val)?);
                i = next_i;
            }
            _ => return None,
        }
        i = skip_json_ws(bytes, i);
    }

    if bytes.get(i).copied() != Some(b'}') {
        return None;
    }
    i = skip_json_ws(bytes, i + 1);
    if i != bytes.len() || !saw_type {
        return None;
    }
    height
}
