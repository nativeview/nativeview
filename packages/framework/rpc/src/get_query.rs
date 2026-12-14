//! Zero-dependency RFC 4648 base64url query encoding/decoding (`?q=<base64url(cbor)>`),
//! canonical RPC `GET` URL formatting, HTTP cache policy (`QueryCachePolicy`), and `xxh64`
//! strong `ETag` helpers shared across clients and servers.

use core::fmt;
use std::borrow::Cow;

use nativeview_hash::xxh64;

use crate::transport::format_rpc_path_into;

/// Raw CBOR byte threshold for sending read-only `Query` RPCs over `GET ?q=<base64url(cbor)>`
/// before falling back automatically to `POST`.
///
/// 2048 raw CBOR bytes encodes to 2731 base64url characters, staying comfortably below common
/// CDN, proxy, and browser URL length limits (`~4–8 KiB`).
pub const DEFAULT_MAX_GET_QUERY_BYTES: usize = 2048;

/// Query parameter name carrying base64url-encoded CBOR arguments on `GET` RPC requests.
pub const GET_QUERY_PARAM_NAME: &str = "q";

/// Seed used for `xxh64` strong `ETag` computation over response CBOR bytes.
const ETAG_SEED: u64 = 0x4e56_4554_4147_3031; // "NVETAG01"

const B64URL_ALPHABET: &[u8; 64] =
    b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

const B64URL_DECODE: [u8; 256] = {
    let mut table = [0xFFu8; 256];
    let mut i = 0usize;
    while i < 64 {
        table[B64URL_ALPHABET[i] as usize] = i as u8;
        i += 1;
    }
    table
};

/// Errors returned by [`decode_get_query_param`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GetQueryError {
    /// Query string did not contain a `q` parameter.
    MissingParam,
    /// Query string contained more than one `q` parameter.
    DuplicateParam,
    /// `q` value contained invalid base64url characters, padding (`=`), invalid length, or
    /// non-canonical trailing bits.
    InvalidBase64,
    /// Decoded CBOR payload length exceeds the configured byte limit.
    TooLarge {
        /// Maximum permitted decoded byte length.
        max_bytes: usize,
    },
}

impl fmt::Display for GetQueryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingParam => write!(f, "missing `q` query parameter"),
            Self::DuplicateParam => write!(f, "duplicate `q` query parameter"),
            Self::InvalidBase64 => write!(f, "invalid unpadded base64url in `q` query parameter"),
            Self::TooLarge { max_bytes } => {
                write!(f, "decoded `q` query payload exceeds limit ({max_bytes} bytes)")
            }
        }
    }
}

impl std::error::Error for GetQueryError {}

/// Returns the exact unpadded base64url encoded length for `raw_len` bytes.
#[inline]
pub const fn encoded_base64url_len(raw_len: usize) -> usize {
    let full_groups = raw_len / 3;
    let rem = match raw_len % 3 {
        0 => 0,
        1 => 2,
        _ => 3,
    };
    full_groups * 4 + rem
}

/// Appends RFC 4648 URL-safe base64 (without `=` padding) for `cbor` into `out`.
pub fn encode_get_query_param_into(cbor: &[u8], out: &mut String) {
    out.reserve(encoded_base64url_len(cbor.len()));
    let mut chunks = cbor.chunks_exact(3);
    for chunk in &mut chunks {
        let n = ((chunk[0] as u32) << 16) | ((chunk[1] as u32) << 8) | (chunk[2] as u32);
        out.push(B64URL_ALPHABET[((n >> 18) & 0x3F) as usize] as char);
        out.push(B64URL_ALPHABET[((n >> 12) & 0x3F) as usize] as char);
        out.push(B64URL_ALPHABET[((n >> 6) & 0x3F) as usize] as char);
        out.push(B64URL_ALPHABET[(n & 0x3F) as usize] as char);
    }
    match chunks.remainder() {
        [] => {}
        [b0] => {
            let n = (*b0 as u32) << 16;
            out.push(B64URL_ALPHABET[((n >> 18) & 0x3F) as usize] as char);
            out.push(B64URL_ALPHABET[((n >> 12) & 0x3F) as usize] as char);
        }
        [b0, b1] => {
            let n = ((*b0 as u32) << 16) | ((*b1 as u32) << 8);
            out.push(B64URL_ALPHABET[((n >> 18) & 0x3F) as usize] as char);
            out.push(B64URL_ALPHABET[((n >> 12) & 0x3F) as usize] as char);
            out.push(B64URL_ALPHABET[((n >> 6) & 0x3F) as usize] as char);
        }
        _ => unreachable!(),
    }
}

/// Encodes `cbor` bytes as RFC 4648 URL-safe base64 without `=` padding.
pub fn encode_get_query_param(cbor: &[u8]) -> String {
    let mut out = String::with_capacity(encoded_base64url_len(cbor.len()));
    encode_get_query_param_into(cbor, &mut out);
    out
}

/// Extracts and decodes the `q=<base64url>` query parameter from a URL query string.
///
/// Rejects missing `q`, duplicate `q`, padding (`=`), non-canonical trailing bits, invalid
/// base64url bytes, and payloads whose decoded length exceeds `max_decoded_bytes` BEFORE
/// allocating the output buffer.
pub fn decode_get_query_param(
    query_str: &str,
    max_decoded_bytes: usize,
) -> Result<Vec<u8>, GetQueryError> {
    let query = query_str.strip_prefix('?').unwrap_or(query_str);
    let mut found: Option<&str> = None;

    for segment in query.split('&') {
        if segment.is_empty() {
            continue;
        }
        let val = if segment == GET_QUERY_PARAM_NAME {
            ""
        } else if let Some(rest) = segment.strip_prefix("q=") {
            rest
        } else {
            continue;
        };
        if found.is_some() {
            return Err(GetQueryError::DuplicateParam);
        }
        found = Some(val);
    }

    let raw = found.ok_or(GetQueryError::MissingParam)?;
    if raw.is_empty() {
        return Ok(Vec::new());
    }

    let bytes = raw.as_bytes();
    let rem = bytes.len() % 4;
    if rem == 1 {
        return Err(GetQueryError::InvalidBase64);
    }

    let decoded_len = (bytes.len() / 4) * 3
        + match rem {
            0 => 0,
            2 => 1,
            3 => 2,
            _ => unreachable!(),
        };
    if decoded_len > max_decoded_bytes {
        return Err(GetQueryError::TooLarge {
            max_bytes: max_decoded_bytes,
        });
    }

    let mut out = Vec::with_capacity(decoded_len);
    let mut chunks = bytes.chunks_exact(4);
    for chunk in &mut chunks {
        let v0 = B64URL_DECODE[chunk[0] as usize];
        let v1 = B64URL_DECODE[chunk[1] as usize];
        let v2 = B64URL_DECODE[chunk[2] as usize];
        let v3 = B64URL_DECODE[chunk[3] as usize];
        if (v0 | v1 | v2 | v3) & 0x80 != 0 {
            return Err(GetQueryError::InvalidBase64);
        }
        let n = ((v0 as u32) << 18) | ((v1 as u32) << 12) | ((v2 as u32) << 6) | (v3 as u32);
        out.push(((n >> 16) & 0xFF) as u8);
        out.push(((n >> 8) & 0xFF) as u8);
        out.push((n & 0xFF) as u8);
    }

    match chunks.remainder() {
        [] => {}
        [c0, c1] => {
            let v0 = B64URL_DECODE[*c0 as usize];
            let v1 = B64URL_DECODE[*c1 as usize];
            if ((v0 | v1) & 0x80 != 0) || (v1 & 0x0F != 0) {
                return Err(GetQueryError::InvalidBase64);
            }
            out.push((v0 << 2) | (v1 >> 4));
        }
        [c0, c1, c2] => {
            let v0 = B64URL_DECODE[*c0 as usize];
            let v1 = B64URL_DECODE[*c1 as usize];
            let v2 = B64URL_DECODE[*c2 as usize];
            if ((v0 | v1 | v2) & 0x80 != 0) || (v2 & 0x03 != 0) {
                return Err(GetQueryError::InvalidBase64);
            }
            out.push((v0 << 2) | (v1 >> 4));
            out.push((v1 << 4) | (v2 >> 2));
        }
        _ => unreachable!(),
    }

    Ok(out)
}

/// Appends the canonical RPC `GET` URL (`<base><prefix>/<proc_name>?q=<b64url>`) into `out`.
pub fn format_rpc_get_url_into(
    base_url: &str,
    prefix: &str,
    proc_name: &str,
    cbor: &[u8],
    out: &mut String,
) {
    let clean_base = base_url.trim().trim_end_matches('/');
    out.reserve(
        clean_base.len() + prefix.len() + proc_name.len() + 5 + encoded_base64url_len(cbor.len()),
    );
    out.push_str(clean_base);
    format_rpc_path_into(prefix, proc_name, out);
    out.push_str("?q=");
    encode_get_query_param_into(cbor, out);
}

/// Formats the canonical RPC `GET` URL (`<base><prefix>/<proc_name>?q=<b64url>`).
pub fn format_rpc_get_url(base_url: &str, prefix: &str, proc_name: &str, cbor: &[u8]) -> String {
    let mut out = String::new();
    format_rpc_get_url_into(base_url, prefix, proc_name, cbor, &mut out);
    out
}

/// HTTP caching policy for read-only [`crate::Query`] procedures.
///
/// [`crate::Action`] procedures always emit `Cache-Control: no-store` regardless of policy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum QueryCachePolicy {
    /// Default for `Query` procedures: browser/private cache revalidates via `ETag`/`304`.
    ///
    /// Emits `Cache-Control: private, no-cache`, `Vary: Cookie, Authorization, Accept`, and a
    /// strong `xxh64` `ETag`.
    #[default]
    PrivateRevalidate,
    /// Private browser cache with bounded freshness and optional `stale-while-revalidate`.
    ///
    /// Emits `Cache-Control: private, max-age=<max_age_secs>[, stale-while-revalidate=<swr>]`,
    /// `Vary: Cookie, Authorization, Accept`, and a strong `xxh64` `ETag`.
    PrivateMaxAge {
        /// Freshness lifetime in seconds (`max-age`).
        max_age_secs: u32,
        /// Optional `stale-while-revalidate` window in seconds (`0` omits the directive).
        stale_while_revalidate_secs: u32,
    },
    /// Shared/CDN edge cacheable public query (must NOT depend on caller credentials).
    ///
    /// Emits `Cache-Control: public, max-age=<max_age_secs>[, s-maxage=<s_maxage>][, stale-while-revalidate=<swr>]`,
    /// `Vary: Accept`, and a strong `xxh64` `ETag`.
    Public {
        /// Browser freshness lifetime in seconds (`max-age`).
        max_age_secs: u32,
        /// Optional CDN/shared-cache freshness lifetime in seconds (`s-maxage`).
        s_maxage_secs: Option<u32>,
        /// Optional `stale-while-revalidate` window in seconds (`0` omits the directive).
        stale_while_revalidate_secs: u32,
    },
    /// Opt-out for sensitive queries (and always used for `Action` procedures).
    ///
    /// Emits `Cache-Control: no-store` with no `ETag` or `304 Not Modified`.
    NoStore,
}

impl QueryCachePolicy {
    /// Formats the `Cache-Control` HTTP response header value for this policy.
    pub fn cache_control_header(self) -> Cow<'static, str> {
        match self {
            Self::PrivateRevalidate => Cow::Borrowed("private, no-cache"),
            Self::NoStore => Cow::Borrowed("no-store"),
            Self::PrivateMaxAge {
                max_age_secs,
                stale_while_revalidate_secs,
            } => {
                if stale_while_revalidate_secs > 0 {
                    Cow::Owned(format!(
                        "private, max-age={max_age_secs}, stale-while-revalidate={stale_while_revalidate_secs}"
                    ))
                } else {
                    Cow::Owned(format!("private, max-age={max_age_secs}"))
                }
            }
            Self::Public {
                max_age_secs,
                s_maxage_secs,
                stale_while_revalidate_secs,
            } => {
                use core::fmt::Write as _;
                let mut out = format!("public, max-age={max_age_secs}");
                if let Some(s_maxage) = s_maxage_secs {
                    let _ = write!(out, ", s-maxage={s_maxage}");
                }
                if stale_while_revalidate_secs > 0 {
                    let _ = write!(out, ", stale-while-revalidate={stale_while_revalidate_secs}");
                }
                Cow::Owned(out)
            }
        }
    }

    /// Returns the static `Vary` header value for this policy, if any.
    #[inline]
    pub const fn vary_header(self) -> Option<&'static str> {
        match self {
            Self::PrivateRevalidate | Self::PrivateMaxAge { .. } => {
                Some("Cookie, Authorization, Accept")
            }
            Self::Public { .. } => Some("Accept"),
            Self::NoStore => None,
        }
    }

    /// Returns `true` when this policy emits a strong `ETag` and supports `304 Not Modified`.
    #[inline]
    pub const fn emits_etag(self) -> bool {
        !matches!(self, Self::NoStore)
    }
}

/// Computes a strong `ETag` header value (`"<16-hex-xxh64>"`) over encoded response bytes using
/// `xxh64` (zero FNV-1a).
pub fn format_etag_xxh64(body: &[u8]) -> String {
    let hash = xxh64(body, ETAG_SEED);
    format!("\"{hash:016x}\"")
}

/// Evaluates whether an HTTP `If-None-Match` header value matches `strong_etag` (formatted as
/// `"<opaque>"`), following RFC 9110 §13.1.2 weak comparison rules (supports `*`, comma-separated
/// entity-tags, and `W/` weak prefixes).
pub fn if_none_match_matches(if_none_match: &str, strong_etag: &str) -> bool {
    for raw_item in if_none_match.split(',') {
        let item = raw_item.trim();
        if item == "*" {
            return true;
        }
        let candidate = item.strip_prefix("W/").unwrap_or(item);
        if candidate == strong_etag {
            return true;
        }
    }
    false
}
