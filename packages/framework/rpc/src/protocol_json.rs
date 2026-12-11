//! Connect-compatible RFC 8259 JSON protocol error encoder and single-pass scanner without
//! `serde_json`.

use nativeview_codec::json::{push_escaped, JsonScanner, JsonValueKind};

use crate::status::RpcStatus;

/// Encodes a Connect-compatible JSON protocol error (`{"code":"...","message":"..."}`) with
/// zero `serde_json` dependency and proper RFC 8259 string escaping.
///
/// # Examples
///
/// ```rust
/// use nativeview_rpc::{decode_protocol_error_json, encode_protocol_error_json, RpcStatus};
///
/// let body = encode_protocol_error_json(RpcStatus::NotFound, "missing procedure");
/// let (status, msg) = decode_protocol_error_json(404, &body);
/// assert_eq!(status, RpcStatus::NotFound);
/// assert_eq!(msg, "missing procedure");
/// ```
pub fn encode_protocol_error_json(status: RpcStatus, message: &str) -> Vec<u8> {
    let code = status.code_str();
    let mut out = String::with_capacity(code.len() + message.len() + 32);
    out.push_str("{\"code\":\"");
    out.push_str(code);
    out.push_str("\",\"message\":\"");
    push_escaped(&mut out, message);
    out.push_str("\"}");
    out.into_bytes()
}

/// Parses a Connect-compatible JSON protocol error body (`{"code":"...","message":"..."}`),
/// preserving specific HTTP statuses (such as `415` vs `400` and `429` vs `413`) when their
/// Connect code matches, and falling back to `http_status` on empty or non-JSON bodies.
pub fn decode_protocol_error_json(http_status: u16, body: &[u8]) -> (RpcStatus, String) {
    let exact_http = RpcStatus::try_from_http_status(http_status).filter(|&s| s != RpcStatus::Ok);
    let fallback_status = exact_http.unwrap_or_else(|| {
        let mapped = RpcStatus::from_http_status(http_status);
        if mapped == RpcStatus::Ok {
            RpcStatus::Internal
        } else {
            mapped
        }
    });
    let Ok(text) = core::str::from_utf8(body) else {
        return (fallback_status, fallback_status.code_str().to_owned());
    };
    let (code_field, message_field) = parse_top_level_error_fields(text);
    let status = match (exact_http, code_field.as_deref()) {
        // Preserve more specific HTTP status (e.g. 429 vs 413, 415 vs 400) when Connect code agrees.
        (Some(http_st), Some(code)) if http_st.code_str() == code => http_st,
        (_, Some(code)) => RpcStatus::from_code_str(code).unwrap_or(fallback_status),
        _ => fallback_status,
    };
    let message = message_field.unwrap_or_else(|| status.code_str().to_owned());
    (status, message)
}

/// Single-pass top-level JSON object scan extracting the first string `"code"` and `"message"`
/// fields; fields read before a malformed tail are kept.
fn parse_top_level_error_fields(json: &str) -> (Option<String>, Option<String>) {
    let (mut code, mut message) = (None, None);
    let Ok(mut s) = JsonScanner::new(json) else {
        return (code, message);
    };
    if s.begin_object().is_err() {
        return (code, message);
    }
    while let Ok(Some(key)) = s.next_key() {
        let slot = match &*key {
            "code" => Some(&mut code),
            "message" => Some(&mut message),
            _ => None,
        }
        .filter(|slot| slot.is_none());
        let read = match slot {
            Some(slot) if s.peek_kind() == Ok(JsonValueKind::String) => {
                s.parse_str().map(|v| *slot = Some(v.into_owned()))
            }
            _ => s.skip_value(),
        };
        if read.is_err() {
            break;
        }
    }
    (code, message)
}
