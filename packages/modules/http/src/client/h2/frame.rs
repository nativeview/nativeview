//! RFC 9113 HTTP/2 binary frame codec, field validation, and protocol constants.

use crate::error::HttpError;
use crate::spec::HttpHeader;
use crate::url::{validate_header_name, validate_header_value};

/// Client connection preface sent before any HTTP/2 frames (RFC 9113 §3.4).
pub(crate) const CLIENT_PREFACE: &[u8] = b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n";

pub(crate) const FRAME_HEADER_LEN: usize = 9;

// Frame types (RFC 9113 §6).
pub(crate) const TYPE_DATA: u8 = 0x0;
pub(crate) const TYPE_HEADERS: u8 = 0x1;
pub(crate) const TYPE_PRIORITY: u8 = 0x2;
pub(crate) const TYPE_RST_STREAM: u8 = 0x3;
pub(crate) const TYPE_SETTINGS: u8 = 0x4;
pub(crate) const TYPE_PUSH_PROMISE: u8 = 0x5;
pub(crate) const TYPE_PING: u8 = 0x6;
pub(crate) const TYPE_GOAWAY: u8 = 0x7;
pub(crate) const TYPE_WINDOW_UPDATE: u8 = 0x8;
pub(crate) const TYPE_CONTINUATION: u8 = 0x9;

// Frame flags.
pub(crate) const FLAG_END_STREAM: u8 = 0x1;
pub(crate) const FLAG_ACK: u8 = 0x1;
pub(crate) const FLAG_END_HEADERS: u8 = 0x4;
pub(crate) const FLAG_PADDED: u8 = 0x8;
pub(crate) const FLAG_PRIORITY: u8 = 0x20;

// Settings parameters (RFC 9113 §6.5.2).
pub(crate) const SETTINGS_HEADER_TABLE_SIZE: u16 = 0x1;
pub(crate) const SETTINGS_ENABLE_PUSH: u16 = 0x2;
pub(crate) const SETTINGS_MAX_CONCURRENT_STREAMS: u16 = 0x3;
pub(crate) const SETTINGS_INITIAL_WINDOW_SIZE: u16 = 0x4;
pub(crate) const SETTINGS_MAX_FRAME_SIZE: u16 = 0x5;

// Error codes (RFC 9113 §7).
pub(crate) const ERR_NO_ERROR: u32 = 0x0;
pub(crate) const ERR_PROTOCOL_ERROR: u32 = 0x1;
pub(crate) const ERR_FLOW_CONTROL_ERROR: u32 = 0x3;
pub(crate) const ERR_FRAME_SIZE_ERROR: u32 = 0x6;
pub(crate) const ERR_REFUSED_STREAM: u32 = 0x7;
pub(crate) const ERR_CANCEL: u32 = 0x8;
pub(crate) const ERR_COMPRESSION_ERROR: u32 = 0x9;
pub(crate) const ERR_ENHANCE_YOUR_CALM: u32 = 0xb;

pub(crate) const DEFAULT_INITIAL_WINDOW: u32 = 65_535;
pub(crate) const DEFAULT_MAX_FRAME_SIZE: u32 = 16_384;
pub(crate) const MAX_WINDOW_SIZE: i64 = 0x7FFF_FFFF;
pub(crate) const CLIENT_MAX_FRAME_SIZE: u32 = 65_536;
pub(crate) const CLIENT_STREAM_WINDOW: u32 = 1024 * 1024;
pub(crate) const CLIENT_CONN_WINDOW: u32 = 4 * 1024 * 1024;
pub(crate) const MAX_HEADER_BLOCK_BYTES: usize = 256 * 1024;

/// Decoded 9-byte RFC 9113 frame header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FrameHeader {
    pub len: u32,
    pub frame_type: u8,
    pub flags: u8,
    pub stream_id: u32,
}

impl FrameHeader {
    pub(crate) fn decode(bytes: &[u8; FRAME_HEADER_LEN]) -> Self {
        let len = (u32::from(bytes[0]) << 16) | (u32::from(bytes[1]) << 8) | u32::from(bytes[2]);
        let frame_type = bytes[3];
        let flags = bytes[4];
        let stream_id = u32::from_be_bytes([bytes[5], bytes[6], bytes[7], bytes[8]]) & 0x7FFF_FFFF;
        Self {
            len,
            frame_type,
            flags,
            stream_id,
        }
    }

    pub(crate) fn encode(self, out: &mut Vec<u8>) {
        out.push(((self.len >> 16) & 0xFF) as u8);
        out.push(((self.len >> 8) & 0xFF) as u8);
        out.push((self.len & 0xFF) as u8);
        out.push(self.frame_type);
        out.push(self.flags);
        out.extend_from_slice(&(self.stream_id & 0x7FFF_FFFF).to_be_bytes());
    }
}

pub(crate) fn write_settings(out: &mut Vec<u8>, settings: &[(u16, u32)]) {
    FrameHeader {
        len: (settings.len() * 6) as u32,
        frame_type: TYPE_SETTINGS,
        flags: 0,
        stream_id: 0,
    }
    .encode(out);
    for &(id, val) in settings {
        out.extend_from_slice(&id.to_be_bytes());
        out.extend_from_slice(&val.to_be_bytes());
    }
}

pub(crate) fn write_settings_ack(out: &mut Vec<u8>) {
    FrameHeader {
        len: 0,
        frame_type: TYPE_SETTINGS,
        flags: FLAG_ACK,
        stream_id: 0,
    }
    .encode(out);
}

pub(crate) fn write_window_update(out: &mut Vec<u8>, stream_id: u32, increment: u32) {
    if increment == 0 {
        return;
    }
    FrameHeader {
        len: 4,
        frame_type: TYPE_WINDOW_UPDATE,
        flags: 0,
        stream_id,
    }
    .encode(out);
    out.extend_from_slice(&(increment & 0x7FFF_FFFF).to_be_bytes());
}

pub(crate) fn write_ping(out: &mut Vec<u8>, ack: bool, payload: [u8; 8]) {
    FrameHeader {
        len: 8,
        frame_type: TYPE_PING,
        flags: if ack { FLAG_ACK } else { 0 },
        stream_id: 0,
    }
    .encode(out);
    out.extend_from_slice(&payload);
}

pub(crate) fn write_rst_stream(out: &mut Vec<u8>, stream_id: u32, error_code: u32) {
    FrameHeader {
        len: 4,
        frame_type: TYPE_RST_STREAM,
        flags: 0,
        stream_id,
    }
    .encode(out);
    out.extend_from_slice(&error_code.to_be_bytes());
}

pub(crate) fn write_goaway(out: &mut Vec<u8>, last_stream_id: u32, error_code: u32) {
    FrameHeader {
        len: 8,
        frame_type: TYPE_GOAWAY,
        flags: 0,
        stream_id: 0,
    }
    .encode(out);
    out.extend_from_slice(&(last_stream_id & 0x7FFF_FFFF).to_be_bytes());
    out.extend_from_slice(&error_code.to_be_bytes());
}

/// Encodes `block` into one `HEADERS` frame followed by zero or more `CONTINUATION` frames,
/// respecting `max_frame_size`.
pub(crate) fn write_headers_frames(
    out: &mut Vec<u8>,
    stream_id: u32,
    block: &[u8],
    end_stream: bool,
    max_frame_size: usize,
) {
    let limit = max_frame_size.max(DEFAULT_MAX_FRAME_SIZE as usize);
    let mut offset = 0usize;
    let mut first = true;
    loop {
        let take = block.len().saturating_sub(offset).min(limit);
        let is_last = offset + take >= block.len();
        let mut flags = if is_last { FLAG_END_HEADERS } else { 0 };
        let frame_type = if first {
            if end_stream {
                flags |= FLAG_END_STREAM;
            }
            first = false;
            TYPE_HEADERS
        } else {
            TYPE_CONTINUATION
        };
        FrameHeader {
            len: take as u32,
            frame_type,
            flags,
            stream_id,
        }
        .encode(out);
        out.extend_from_slice(&block[offset..offset + take]);
        offset += take;
        if is_last {
            break;
        }
    }
}

pub(crate) fn write_data_frame(
    out: &mut Vec<u8>,
    stream_id: u32,
    payload: &[u8],
    end_stream: bool,
) {
    FrameHeader {
        len: payload.len() as u32,
        frame_type: TYPE_DATA,
        flags: if end_stream { FLAG_END_STREAM } else { 0 },
        stream_id,
    }
    .encode(out);
    out.extend_from_slice(payload);
}

/// Strips optional `PADDED` prefix/suffix bytes from a `DATA` or `HEADERS` payload.
pub(crate) fn strip_padding(flags: u8, payload: &[u8]) -> Result<&[u8], HttpError> {
    if flags & FLAG_PADDED == 0 {
        return Ok(payload);
    }
    let Some(&pad_len) = payload.first() else {
        return Err(HttpError::MalformedResponse(
            "HTTP/2 padded frame missing pad length".into(),
        ));
    };
    let pad = usize::from(pad_len);
    if 1 + pad > payload.len() {
        return Err(HttpError::MalformedResponse(
            "HTTP/2 frame padding exceeds payload length".into(),
        ));
    }
    Ok(&payload[1..payload.len() - pad])
}

/// Strips optional `PRIORITY` (5-byte) prefix from a `HEADERS` payload after padding is stripped.
pub(crate) fn strip_priority(flags: u8, payload: &[u8]) -> Result<&[u8], HttpError> {
    if flags & FLAG_PRIORITY == 0 {
        return Ok(payload);
    }
    payload
        .get(5..)
        .ok_or_else(|| HttpError::MalformedResponse("HTTP/2 HEADERS priority truncated".into()))
}

/// Validates a regular HTTP/2 response header or trailer field per RFC 9113 §8.2.1 & §8.2.2:
/// lowercase RFC 7230 token name, no connection-specific fields, no CR/LF/NUL/CTL, and no leading
/// or trailing SP/HTAB in the value.
pub(crate) fn validate_h2_field(name: &str, value: &str) -> Result<(), HttpError> {
    if name.bytes().any(|b| b.is_ascii_uppercase()) || validate_header_name(name).is_err() {
        return Err(HttpError::MalformedResponse(format!(
            "invalid HTTP/2 header name '{name}'"
        )));
    }
    if matches!(
        name,
        "connection" | "keep-alive" | "proxy-connection" | "transfer-encoding" | "upgrade" | "te"
    ) {
        return Err(HttpError::MalformedResponse(format!(
            "forbidden HTTP/2 connection-specific header '{name}'"
        )));
    }
    if validate_header_value(value).is_err() {
        return Err(HttpError::MalformedResponse(format!(
            "invalid HTTP/2 header value for '{name}'"
        )));
    }
    let bytes = value.as_bytes();
    if bytes
        .first()
        .is_some_and(|&b| b == b' ' || b == b'\t')
        || bytes
            .last()
            .is_some_and(|&b| b == b' ' || b == b'\t')
    {
        return Err(HttpError::MalformedResponse(format!(
            "HTTP/2 header value for '{name}' has leading or trailing whitespace"
        )));
    }
    Ok(())
}

/// Validates and converts decoded RFC 9113 response trailers.
pub(crate) fn parse_h2_trailers(
    decoded: Vec<(String, String)>,
) -> Result<Vec<HttpHeader>, HttpError> {
    let mut trailers = Vec::with_capacity(decoded.len());
    for (name, value) in decoded {
        if name.starts_with(':') {
            return Err(HttpError::MalformedResponse(format!(
                "pseudo-header '{name}' forbidden in HTTP/2 trailers"
            )));
        }
        validate_h2_field(&name, &value)?;
        trailers.push(HttpHeader { name, value });
    }
    Ok(trailers)
}

/// Validates and converts decoded RFC 9113 response headers into [`crate::framing::ParsedResponseHead`].
pub(crate) fn parse_h2_response_head(
    decoded: Vec<(String, String)>,
    auto_decompress: bool,
) -> Result<crate::framing::ParsedResponseHead, HttpError> {
    use crate::framing::ParsedResponseHead;
    use crate::spec::HttpProtocol;

    let mut status: Option<u16> = None;
    let mut saw_regular = false;
    let mut headers = Vec::with_capacity(decoded.len());
    let mut content_length: Option<u64> = None;
    let mut location: Option<String> = None;
    let mut content_encodings = Vec::new();

    for (name, value) in decoded {
        if name.starts_with(':') {
            if saw_regular || name != ":status" || status.is_some() {
                return Err(HttpError::MalformedResponse(format!(
                    "invalid HTTP/2 response pseudo-header '{name}'"
                )));
            }
            if value.len() != 3 || !value.bytes().all(|b| b.is_ascii_digit()) {
                return Err(HttpError::MalformedResponse(format!(
                    "malformed HTTP/2 :status '{value}'"
                )));
            }
            let code = value
                .parse::<u16>()
                .ok()
                .filter(|&c| (100..600).contains(&c) && c != 101)
                .ok_or_else(|| {
                    HttpError::MalformedResponse(format!("invalid HTTP/2 :status '{value}'"))
                })?;
            status = Some(code);
            continue;
        }
        saw_regular = true;
        validate_h2_field(&name, &value)?;
        if name == "content-length" {
            if value.is_empty() || !value.bytes().all(|b| b.is_ascii_digit()) {
                return Err(HttpError::MalformedResponse(format!(
                    "invalid HTTP/2 Content-Length '{value}'"
                )));
            }
            let parsed_len = value.parse::<u64>().map_err(|_| {
                HttpError::MalformedResponse(format!("invalid HTTP/2 Content-Length '{value}'"))
            })?;
            if let Some(prev) = content_length
                && prev != parsed_len
            {
                return Err(HttpError::MalformedResponse(
                    "conflicting duplicate HTTP/2 Content-Length headers".into(),
                ));
            }
            content_length = Some(parsed_len);
        } else if name == "location" {
            location = Some(value.clone());
        } else if name == "content-encoding" {
            content_encodings.push(value.clone());
        }
        headers.push(HttpHeader { name, value });
    }

    let status = status
        .ok_or_else(|| HttpError::MalformedResponse("HTTP/2 response missing :status".into()))?;

    Ok(ParsedResponseHead {
        status,
        protocol: HttpProtocol::Http2,
        headers,
        location,
        content_length,
        chunked: false,
        // H2 connections stay multiplexed in H2Pool rather than being recycled into the H1 pool.
        keep_alive: false,
        content_encodings,
        auto_decompress,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_header_and_continuation_split_roundtrip() {
        let mut buf = Vec::new();
        let big = vec![0xAAu8; 40_000];
        write_headers_frames(&mut buf, 7, &big, true, DEFAULT_MAX_FRAME_SIZE as usize);

        let mut pos = 0usize;
        let mut reassembled = Vec::new();
        let mut types = Vec::new();
        while pos < buf.len() {
            let hdr_bytes: [u8; 9] = buf[pos..pos + 9].try_into().unwrap();
            let hdr = FrameHeader::decode(&hdr_bytes);
            pos += 9;
            let payload = &buf[pos..pos + hdr.len as usize];
            pos += hdr.len as usize;
            assert_eq!(hdr.stream_id, 7);
            types.push((hdr.frame_type, hdr.flags));
            reassembled.extend_from_slice(payload);
        }
        assert_eq!(reassembled, big);
        assert_eq!(
            types,
            vec![
                (TYPE_HEADERS, FLAG_END_STREAM),
                (TYPE_CONTINUATION, 0),
                (TYPE_CONTINUATION, FLAG_END_HEADERS),
            ]
        );
    }

    #[test]
    fn padding_validation_rejects_oversized_pad() {
        assert_eq!(
            strip_padding(FLAG_PADDED, &[2, b'a', b'b', 0, 0]).unwrap(),
            b"ab"
        );
        assert!(strip_padding(FLAG_PADDED, &[5, b'a']).is_err());
        assert!(strip_padding(FLAG_PADDED, &[]).is_err());
    }

    #[test]
    fn rfc9113_field_validation_rejects_smuggling_ctl_whitespace_and_status_101() {
        assert!(parse_h2_response_head(vec![(":status".into(), "101".into())], false).is_err());
        for (k, v) in [
            ("X-Upper", "ok"),
            ("bad name", "ok"),
            ("x-crlf", "a\r\nb"),
            ("x-nul", "a\0b"),
            ("x-lead", " val"),
            ("x-trail", "val\t"),
            ("connection", "keep-alive"),
            ("te", "trailers"),
        ] {
            assert!(
                parse_h2_response_head(
                    vec![(":status".into(), "200".into()), (k.into(), v.into())],
                    false
                )
                .is_err(),
                "expected response header rejection for ({k:?}, {v:?})"
            );
            assert!(
                parse_h2_trailers(vec![(k.into(), v.into())]).is_err(),
                "expected trailer rejection for ({k:?}, {v:?})"
            );
        }
    }
}
