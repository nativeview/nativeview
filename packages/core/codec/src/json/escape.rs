//! RFC 8259 JSON string escaping.

const HEX: &[u8; 16] = b"0123456789abcdef";

/// Appends `value` to `out` as the body of an RFC 8259 JSON string (without surrounding quotes).
///
/// Escapes `"`, `\`, and every control character below `U+0020` (short forms `\b \f \n \r \t`,
/// `\u00XX` otherwise); everything else, including non-ASCII, is copied verbatim.
///
/// ```rust
/// let mut out = String::new();
/// nativeview_codec::json::push_escaped(&mut out, "a\"b\n\u{1}");
/// assert_eq!(out, "a\\\"b\\n\\u0001");
/// ```
pub fn push_escaped(out: &mut String, value: &str) {
    let bytes = value.as_bytes();
    let mut run_start = 0;
    for (i, &b) in bytes.iter().enumerate() {
        let short = match b {
            b'"' => "\\\"",
            b'\\' => "\\\\",
            0x08 => "\\b",
            0x0C => "\\f",
            b'\n' => "\\n",
            b'\r' => "\\r",
            b'\t' => "\\t",
            0x00..=0x1F => "",
            _ => continue,
        };
        // Escaped bytes are ASCII, so `run_start..i` always lies on char boundaries.
        out.push_str(&value[run_start..i]);
        run_start = i + 1;
        if short.is_empty() {
            out.push_str("\\u00");
            out.push(char::from(HEX[usize::from(b >> 4)]));
            out.push(char::from(HEX[usize::from(b & 0xF)]));
        } else {
            out.push_str(short);
        }
    }
    out.push_str(&value[run_start..]);
}

/// Appends `value` to `out` as a complete quoted RFC 8259 JSON string literal.
///
/// ```rust
/// let mut out = String::new();
/// nativeview_codec::json::push_string(&mut out, "héllo\t🌍");
/// assert_eq!(out, "\"héllo\\t🌍\"");
/// ```
pub fn push_string(out: &mut String, value: &str) {
    out.reserve(value.len() + 2);
    out.push('"');
    push_escaped(out, value);
    out.push('"');
}
