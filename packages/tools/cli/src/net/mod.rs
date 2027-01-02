//! Shared secret redaction, environment lookup, and streaming HTTP transport (`curl` + mock).

mod curl;
pub mod http;
pub mod secret;

pub use http::{
    build_curl_invocation, parse_curl_header_dump, send_with_retry, CurlHttpTransport, RequestBody,
    HttpError, HttpMethod, HttpRequest, HttpResponse, HttpTransport, MockHttpTransport,
    RecordedRequest, RetryPolicy,
};
pub use secret::{redact_signed_url, sanitize_secrets, EnvLookup, MapEnv, OsEnv, SecretValue};

/// Percent-encodes a single URI query value or path segment per RFC 3986 unreserved characters.
#[must_use]
pub fn url_encode_component(raw: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(raw.len());
    for b in raw.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push('%');
            out.push(HEX[usize::from(b >> 4)] as char);
            out.push(HEX[usize::from(b & 0x0f)] as char);
        }
    }
    out
}

/// Percent-encodes each `/`-delimited path segment while preserving `/` separators.
#[must_use]
pub fn url_encode_path_segments(path: &str) -> String {
    path.split('/')
        .filter(|seg| !seg.is_empty())
        .map(url_encode_component)
        .collect::<Vec<_>>()
        .join("/")
}
