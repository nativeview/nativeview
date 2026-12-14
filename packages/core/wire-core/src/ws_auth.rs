//! Sans-I/O WebSocket HTTP Upgrade authentication constants and header parsers (`Sec-WebSocket-Protocol`
//! opaque tickets and `Cookie` extraction) shared across `nativeview-wire`, `nativeview-sync-web`,
//! `nativeview-sync-server`, and `nativeview-rpc-wire`.

use core::fmt;

use crate::frame::NvWireError;

/// Primary WebSocket subprotocol negotiated for Native View Engine wire v2 connections.
pub const NV_WS_SUBPROTOCOL: &str = "nv.v2";

/// Prefix for opaque single-use upgrade authentication tickets carried in `Sec-WebSocket-Protocol`
/// (e.g. `Sec-WebSocket-Protocol: nv.v2, nv.auth.<ticket>`).
///
/// Servers MUST NEVER echo `nv.auth.<ticket>` back in the `101 Switching Protocols` response;
/// echo only [`NV_WS_SUBPROTOCOL`].
pub const NV_WS_AUTH_SUBPROTOCOL_PREFIX: &str = "nv.auth.";

/// Maximum byte length allowed for an opaque upgrade authentication ticket.
pub const MAX_WS_AUTH_TICKET_BYTES: usize = 512;

/// Parsed result of one or more `Sec-WebSocket-Protocol` request headers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WsSubprotocolInfo<'a> {
    /// `true` when the client offered the [`NV_WS_SUBPROTOCOL`] (`"nv.v2"`) token.
    pub has_nv_v2: bool,
    /// Opaque ticket extracted from an `nv.auth.<ticket>` token, if present.
    pub auth_ticket: Option<&'a str>,
}

/// Returns `true` when `byte` is a valid RFC 7230 / RFC 6455 HTTP token character (`tchar`):
/// `!#$%&'*+-.^_`|~` or ASCII alphanumeric (`0-9`, `A-Z`, `a-z`).
#[inline]
pub const fn is_ws_subprotocol_tchar(byte: u8) -> bool {
    byte.is_ascii_alphanumeric()
        || matches!(
            byte,
            b'!' | b'#'
                | b'$'
                | b'%'
                | b'&'
                | b'\''
                | b'*'
                | b'+'
                | b'-'
                | b'.'
                | b'^'
                | b'_'
                | b'`'
                | b'|'
                | b'~'
        )
}

/// Returns `true` when `token` is non-empty, `<= MAX_WS_AUTH_TICKET_BYTES`, and consists strictly
/// of valid RFC 6455 subprotocol token characters.
#[inline]
pub fn is_valid_ws_subprotocol_token(token: &str) -> bool {
    let bytes = token.as_bytes();
    !bytes.is_empty()
        && bytes.len() <= MAX_WS_AUTH_TICKET_BYTES
        && bytes.iter().all(|&b| is_ws_subprotocol_tchar(b))
}

/// Validates an opaque upgrade ticket and encodes the two-element `Sec-WebSocket-Protocol` list
/// `["nv.v2", "nv.auth.<ticket>"]`.
pub fn encode_ws_auth_subprotocols(ticket: &str) -> Result<[String; 2], NvWireError> {
    if ticket.is_empty() {
        return Err(NvWireError::InvalidPayload(
            "ws auth ticket must not be empty",
        ));
    }
    if ticket.len() > MAX_WS_AUTH_TICKET_BYTES {
        return Err(NvWireError::InvalidPayload(
            "ws auth ticket exceeds 512 bytes",
        ));
    }
    if !ticket.bytes().all(is_ws_subprotocol_tchar) {
        return Err(NvWireError::InvalidPayload(
            "ws auth ticket contains invalid RFC 6455 subprotocol characters",
        ));
    }
    let mut auth_proto = String::with_capacity(NV_WS_AUTH_SUBPROTOCOL_PREFIX.len() + ticket.len());
    auth_proto.push_str(NV_WS_AUTH_SUBPROTOCOL_PREFIX);
    auth_proto.push_str(ticket);
    Ok([NV_WS_SUBPROTOCOL.to_owned(), auth_proto])
}

/// Parses a single comma-separated `Sec-WebSocket-Protocol` header value cleanly without
/// allocating, rejecting duplicate or malformed `nv.auth.*` tokens.
pub fn parse_ws_subprotocols(header_value: &str) -> Result<WsSubprotocolInfo<'_>, NvWireError> {
    parse_ws_subprotocol_values(core::iter::once(header_value))
}

/// Parses all `Sec-WebSocket-Protocol` header values from a request without allocating, rejecting
/// duplicate or malformed `nv.auth.*` tokens across header lines.
pub fn parse_ws_subprotocol_values<'a>(
    values: impl IntoIterator<Item = &'a str>,
) -> Result<WsSubprotocolInfo<'a>, NvWireError> {
    let mut info = WsSubprotocolInfo::default();
    for header_value in values {
        for raw_token in header_value.split(',') {
            let token = trim_ascii_ows_str(raw_token);
            if token.is_empty() {
                continue;
            }
            if token == NV_WS_SUBPROTOCOL {
                info.has_nv_v2 = true;
            } else if let Some(ticket) = token.strip_prefix(NV_WS_AUTH_SUBPROTOCOL_PREFIX) {
                if info.auth_ticket.is_some() {
                    return Err(NvWireError::InvalidPayload(
                        "duplicate nv.auth.* subprotocol token",
                    ));
                }
                if !is_valid_ws_subprotocol_token(ticket) {
                    return Err(NvWireError::InvalidPayload(
                        "invalid nv.auth.* subprotocol ticket",
                    ));
                }
                info.auth_ticket = Some(ticket);
            }
        }
    }
    Ok(info)
}

/// Failure returned by [`extract_cookie_value_checked`] when a configured auth cookie
/// appears more than once (cookie tossing) or has an empty value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CookieAuthError {
    /// The configured cookie name appeared more than once across `Cookie` headers.
    Duplicate,
    /// The configured cookie was present with an empty value.
    Empty,
}

impl fmt::Display for CookieAuthError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Duplicate => f.write_str("duplicate auth cookie"),
            Self::Empty => f.write_str("empty auth cookie"),
        }
    }
}

/// Extracts `cookie_name`'s value from a single `Cookie` header value without allocating.
///
/// Fails closed (`None`) if `cookie_name` is empty, if `cookie_name` appears more than once
/// (defending against cookie tossing), or if the matched cookie value is empty.
pub fn extract_cookie_value<'a>(cookie_header: &'a str, cookie_name: &str) -> Option<&'a str> {
    extract_cookie_value_from_headers(core::iter::once(cookie_header), cookie_name)
}

/// Extracts `cookie_name`'s value across multiple `Cookie` header values without allocating,
/// distinguishing an absent cookie (`Ok(None)`) from a malformed duplicate or empty configured
/// cookie (`Err(CookieAuthError)`).
pub fn extract_cookie_value_checked<'a>(
    cookie_headers: impl IntoIterator<Item = &'a str>,
    cookie_name: &str,
) -> Result<Option<&'a str>, CookieAuthError> {
    if cookie_name.is_empty() {
        return Ok(None);
    }
    let mut found: Option<&'a str> = None;
    for header in cookie_headers {
        for part in header.split(';') {
            let pair = trim_ascii_ows_str(part);
            let Some((raw_key, raw_val)) = pair.split_once('=') else {
                continue;
            };
            let key = trim_ascii_ows_str(raw_key);
            if key == cookie_name {
                if found.is_some() {
                    return Err(CookieAuthError::Duplicate);
                }
                let val = trim_ascii_ows_str(raw_val);
                if val.is_empty() {
                    return Err(CookieAuthError::Empty);
                }
                found = Some(val);
            }
        }
    }
    Ok(found)
}

/// Extracts `cookie_name`'s value across multiple `Cookie` header values without allocating,
/// failing closed (`None`) on duplicates or empty values.
pub fn extract_cookie_value_from_headers<'a>(
    cookie_headers: impl IntoIterator<Item = &'a str>,
    cookie_name: &str,
) -> Option<&'a str> {
    extract_cookie_value_checked(cookie_headers, cookie_name)
        .ok()
        .flatten()
}

#[inline]
fn trim_ascii_ows_str(s: &str) -> &str {
    let bytes = s.as_bytes();
    let mut start = 0;
    let mut end = bytes.len();
    while start < end && bytes[start].is_ascii_whitespace() {
        start += 1;
    }
    while end > start && bytes[end - 1].is_ascii_whitespace() {
        end -= 1;
    }
    &s[start..end]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encode_ws_auth_subprotocols_validates_ticket() {
        let protos = encode_ws_auth_subprotocols("tok_ABC-123.xyz~").expect("valid ticket");
        assert_eq!(protos, ["nv.v2", "nv.auth.tok_ABC-123.xyz~"]);

        assert!(encode_ws_auth_subprotocols("").is_err());
        assert!(encode_ws_auth_subprotocols("bad token").is_err());
        assert!(encode_ws_auth_subprotocols("bad,token").is_err());
        assert!(encode_ws_auth_subprotocols("bad;token").is_err());
        assert!(encode_ws_auth_subprotocols("bad/token").is_err());
        assert!(encode_ws_auth_subprotocols("bad=token").is_err());
        assert!(encode_ws_auth_subprotocols(&"a".repeat(MAX_WS_AUTH_TICKET_BYTES)).is_ok());
        assert!(encode_ws_auth_subprotocols(&"a".repeat(MAX_WS_AUTH_TICKET_BYTES + 1)).is_err());
    }

    #[test]
    fn parse_ws_subprotocols_extracts_nv_v2_and_ticket() {
        let info = parse_ws_subprotocols("nv.v2, nv.auth.secret_123").expect("parse ok");
        assert!(info.has_nv_v2);
        assert_eq!(info.auth_ticket, Some("secret_123"));

        let info_only_v2 = parse_ws_subprotocols("  nv.v2  ").expect("parse ok");
        assert!(info_only_v2.has_nv_v2);
        assert_eq!(info_only_v2.auth_ticket, None);

        let info_other = parse_ws_subprotocols("chat, superchat").expect("parse ok");
        assert!(!info_other.has_nv_v2);
        assert_eq!(info_other.auth_ticket, None);

        // Reject duplicate nv.auth.* tokens (same header or across multiple headers).
        assert!(parse_ws_subprotocols("nv.v2, nv.auth.one, nv.auth.two").is_err());
        assert!(parse_ws_subprotocol_values(["nv.v2, nv.auth.one", "nv.auth.two"]).is_err());

        // Reject empty or invalid ticket characters.
        assert!(parse_ws_subprotocols("nv.v2, nv.auth.").is_err());
        assert!(parse_ws_subprotocols("nv.v2, nv.auth.bad space").is_err());
        assert!(parse_ws_subprotocols("nv.v2, nv.auth.bad=eq").is_err());
    }

    #[test]
    fn extract_cookie_value_handles_standard_and_edge_cases() {
        assert_eq!(
            extract_cookie_value("a=1; nv_session=xyz_123; theme=dark", "nv_session"),
            Some("xyz_123")
        );
        assert_eq!(
            extract_cookie_value("  nv_session = tok-99 ", "nv_session"),
            Some("tok-99")
        );
        assert_eq!(extract_cookie_value("a=1; b=2", "nv_session"), None);
        assert_eq!(extract_cookie_value("nv_session=", "nv_session"), None);
        assert_eq!(extract_cookie_value("nv_session=   ", "nv_session"), None);
        assert_eq!(extract_cookie_value("nv_session=a", ""), None);
        // Reject duplicate cookie names (cookie tossing defense).
        assert_eq!(
            extract_cookie_value("nv_session=first; nv_session=second", "nv_session"),
            None
        );
        assert_eq!(
            extract_cookie_value_from_headers(
                ["nv_session=first", "other=1; nv_session=second"],
                "nv_session"
            ),
            None
        );
        // Prefix/suffix non-matches must not collide.
        assert_eq!(
            extract_cookie_value("my_nv_session=nope; nv_session_2=nope", "nv_session"),
            None
        );

        // Checked extractor distinguishes absent (`Ok(None)`) from empty/duplicate errors.
        assert_eq!(
            extract_cookie_value_checked(["a=1; b=2"], "nv_session"),
            Ok(None)
        );
        assert_eq!(
            extract_cookie_value_checked(["nv_session=tok"], "nv_session"),
            Ok(Some("tok"))
        );
        assert_eq!(
            extract_cookie_value_checked(["nv_session="], "nv_session"),
            Err(CookieAuthError::Empty)
        );
        assert_eq!(
            extract_cookie_value_checked(["nv_session=   "], "nv_session"),
            Err(CookieAuthError::Empty)
        );
        assert_eq!(
            extract_cookie_value_checked(["nv_session=first; nv_session=second"], "nv_session"),
            Err(CookieAuthError::Duplicate)
        );
        assert_eq!(
            extract_cookie_value_checked(["nv_session=first", "nv_session=second"], "nv_session"),
            Err(CookieAuthError::Duplicate)
        );
    }
}
