//! Strict bounded RFC 7578 browser form parsing over an already-limited body.

use crate::media::{is_valid_media_type, token};

const OWS: [char; 2] = [' ', '\t'];

/// A borrowed multipart field. Filenames are untrusted metadata, never local paths.
#[derive(Debug, PartialEq, Eq)]
pub struct FormPart<'a> {
    /// Form field identifier. Repeated names retain submission order.
    pub name: &'a str,
    /// Optional client filename.
    pub filename: Option<&'a str>,
    /// Optional media type as submitted.
    pub content_type: Option<&'a str>,
    /// Original binary bytes, excluding the CRLF belonging to the next delimiter.
    pub data: &'a [u8],
}

fn parameters<'a>(
    value: &'a str,
    expected: &str,
    mut visit: impl FnMut(&'a str, &'a str) -> bool,
) -> Result<(), &'static str> {
    if value.chars().any(|c| c.is_control() && c != '\t') {
        return Err("invalid control character");
    }
    let (kind, mut rest) = value.split_once(';').ok_or("missing parameters")?;
    if !kind.trim_matches(OWS).eq_ignore_ascii_case(expected) {
        return Err("unexpected media type or disposition");
    }
    // RFC 9110 §5.6.6: OWS is permitted around `;`, never around `=`.
    loop {
        let (key, value) = rest.split_once('=').ok_or("missing parameter value")?;
        let key = key.trim_start_matches(OWS);
        if !token(key) {
            return Err("invalid parameter name");
        }
        let (value, tail) = if let Some(s) = value.strip_prefix('"') {
            let (s, tail) = s.split_once('"').ok_or("unclosed quoted parameter")?;
            if s.contains(['\\', '\t']) {
                return Err("unsupported quoted pair");
            }
            (s, tail.trim_start_matches(OWS))
        } else {
            let end = value.find(';').unwrap_or(value.len());
            let s = value[..end].trim_end_matches(OWS);
            if !token(s) {
                return Err("invalid parameter value");
            }
            (s, &value[end..])
        };
        if !visit(key, value) {
            return Err("duplicate or unsupported parameter");
        }
        if tail.is_empty() {
            return Ok(());
        }
        rest = tail
            .strip_prefix(';')
            .ok_or("invalid parameter separator")?;
    }
}

fn field<'a>(raw: &'a [u8], data: &'a [u8]) -> Result<FormPart<'a>, &'static str> {
    let raw = std::str::from_utf8(raw).map_err(|_| "invalid multipart header encoding")?;
    let (mut content_type, mut disposition) = (None, None);
    for line in raw.split("\r\n") {
        let (key, value) = line.split_once(':').ok_or("invalid part header")?;
        if !token(key) || value.chars().any(|c| c.is_control() && c != '\t') {
            return Err("invalid part header");
        }
        if key.eq_ignore_ascii_case("content-disposition")
            && disposition.replace(value.trim_matches(OWS)).is_some()
        {
            return Err("duplicate disposition");
        }
        if key.eq_ignore_ascii_case("content-type")
            && content_type.replace(value.trim_matches(OWS)).is_some()
        {
            return Err("duplicate content type");
        }
    }
    if let Some(ct) = content_type
        && !is_valid_media_type(ct)
    {
        return Err("invalid part content type");
    }
    let (mut name, mut filename) = (None, None);
    parameters(
        disposition.ok_or("missing disposition")?,
        "form-data",
        |key, value| {
            if key.eq_ignore_ascii_case("name") {
                name.replace(value).is_none()
            } else if key.eq_ignore_ascii_case("filename") {
                filename.replace(value).is_none()
            } else {
                false
            }
        },
    )?;
    Ok(FormPart {
        name: name.filter(|s| !s.is_empty()).ok_or("missing field name")?,
        filename,
        content_type,
        data,
    })
}

/// Parse a browser multipart/form-data submission. Enforces a field count and 8 KiB per
/// part header block. Rejects ambiguous parameters, truncated bodies and malformed delimiters.
pub fn multipart<'a>(
    content_type: &str,
    body: &'a [u8],
    limit: usize,
) -> Result<Vec<FormPart<'a>>, &'static str> {
    let mut boundary = None;
    parameters(content_type, "multipart/form-data", |key, value| {
        !key.eq_ignore_ascii_case("boundary") || boundary.replace(value).is_none()
    })?;
    let boundary = boundary.ok_or("missing boundary")?;
    if !(1..=70).contains(&boundary.len())
        || boundary.ends_with(' ')
        || !boundary
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"'()+_,-./:=? ".contains(&b))
    {
        return Err("invalid boundary");
    }
    let marker = format!("\r\n--{boundary}");
    let marker = marker.as_bytes();
    let mut rest = body
        .strip_prefix(&marker[2..])
        .ok_or("missing opening boundary")?;
    let mut parts = Vec::new();
    while rest != b"--" && rest != b"--\r\n" {
        if parts.len() >= limit {
            return Err("too many multipart fields");
        }
        rest = rest
            .strip_prefix(b"\r\n")
            .ok_or("invalid boundary terminator")?;
        let end = rest[..rest.len().min(8192)]
            .windows(4)
            .position(|w| w == b"\r\n\r\n")
            .ok_or("missing or too long part headers")?;
        let payload = &rest[end + 4..];
        let split = payload
            .windows(marker.len())
            .enumerate()
            .find_map(|(i, w)| {
                if w != marker {
                    return None;
                }
                let tail = &payload[i + marker.len()..];
                (tail.starts_with(b"\r\n") || tail == b"--" || tail == b"--\r\n").then_some(i)
            })
            .ok_or("missing closing boundary")?;
        parts.push(field(&rest[..end], &payload[..split])?);
        rest = &payload[split + marker.len()..];
    }
    Ok(parts)
}
