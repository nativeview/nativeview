//! Pure-Rust AWS Signature Version 4 (`AWS4-HMAC-SHA256`) request signing for S3 and
//! Cloudflare R2 backed by `ring::hmac::HMAC_SHA256` and `nativeview-hash`.

use std::collections::BTreeMap;
use std::time::{SystemTime, UNIX_EPOCH};

use nativeview_hash::hex_lower;
use ring::hmac;

use super::crypto::{sha256_bytes_hex, CryptoError};

/// Inputs for AWS Signature Version 4 (`AWS4-HMAC-SHA256`) request signing.
#[derive(Debug, Clone)]
pub struct AwsSigV4Params<'a> {
    /// HTTP method (e.g. `"GET"`, `"PUT"`, `"HEAD"`, `"DELETE"`).
    pub method: &'a str,
    /// Full request URL (supports both path-style and virtual-host S3/R2 URLs).
    pub url: &'a str,
    /// AWS/S3 region (e.g. `"us-east-1"` or `"auto"` for Cloudflare R2).
    pub region: &'a str,
    /// AWS service name (e.g. `"s3"`).
    pub service: &'a str,
    /// AWS Access Key ID.
    pub access_key_id: &'a str,
    /// AWS Secret Access Key.
    pub secret_access_key: &'a str,
    /// Optional STS session token (`x-amz-security-token`).
    pub session_token: Option<&'a str>,
    /// UTC timestamp formatted as `YYYYMMDDTHHMMSSZ` (e.g. via [`format_amz_date`]).
    pub amz_date: &'a str,
    /// Hex SHA-256 of the request body or `"UNSIGNED-PAYLOAD"`.
    pub content_sha256: &'a str,
    /// Additional request headers to include in the canonical signature (e.g. `Content-Type`).
    pub extra_headers: &'a [(&'a str, &'a str)],
}

/// Computed AWS Signature Version 4 headers to attach to an outbound HTTP request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AwsSigV4Headers {
    /// Target `Host` header value extracted from the URL.
    pub host: String,
    /// `x-amz-date` timestamp (`YYYYMMDDTHHMMSSZ`).
    pub amz_date: String,
    /// `x-amz-content-sha256` payload digest (or `"UNSIGNED-PAYLOAD"`).
    pub content_sha256: String,
    /// Optional `x-amz-security-token` value.
    pub security_token: Option<String>,
    /// Semicolon-separated list of lowercased signed header names.
    pub signed_headers: String,
    /// Hex-encoded 64-char `AWS4-HMAC-SHA256` signature.
    pub signature: String,
    /// Complete `Authorization` header value (`AWS4-HMAC-SHA256 Credential=..., ...`).
    pub authorization: String,
}

fn aws_uri_encode_bytes(input: &[u8], encode_slash: bool) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(input.len());
    for &b in input {
        let is_unreserved =
            b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~');
        if is_unreserved || (!encode_slash && b == b'/') {
            out.push(b as char);
        } else {
            out.push('%');
            out.push(HEX[usize::from(b >> 4)] as char);
            out.push(HEX[usize::from(b & 0x0f)] as char);
        }
    }
    out
}

fn percent_decode_bytes(input: &str) -> Vec<u8> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (hex_nibble(bytes[i + 1]), hex_nibble(bytes[i + 2]))
        {
            out.push((hi << 4) | lo);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    out
}

const fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn parse_sigv4_url(url: &str) -> Result<(String, &str, &str), CryptoError> {
    let (is_https, rest) = if let Some(r) = url.strip_prefix("https://") {
        (true, r)
    } else if let Some(r) = url.strip_prefix("http://") {
        (false, r)
    } else {
        return Err(CryptoError::InvalidInput(format!(
            "SigV4 URL must start with http:// or https://: '{url}'"
        )));
    };
    let (authority, path_and_query) = match rest.find(['/', '?']) {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, ""),
    };
    if authority.is_empty() {
        return Err(CryptoError::InvalidInput(format!("SigV4 URL missing host: '{url}'")));
    }
    let lowered: String = authority.chars().map(|c| c.to_ascii_lowercase()).collect();
    let default_port = if is_https { ":443" } else { ":80" };
    let canonical_host = lowered
        .strip_suffix(default_port)
        .filter(|h| !h.is_empty())
        .unwrap_or(&lowered)
        .to_owned();
    let without_fragment = path_and_query.split('#').next().unwrap_or("");
    let (raw_path, raw_query) = match without_fragment.split_once('?') {
        Some((p, q)) => (p, q),
        None => (without_fragment, ""),
    };
    let path = if raw_path.is_empty() { "/" } else { raw_path };
    Ok((canonical_host, path, raw_query))
}

fn canonicalize_uri_path(raw_path: &str) -> String {
    let encoded: Vec<String> = raw_path
        .split('/')
        .map(|seg| aws_uri_encode_bytes(&percent_decode_bytes(seg), true))
        .collect();
    let joined = encoded.join("/");
    if joined.starts_with('/') {
        joined
    } else {
        format!("/{joined}")
    }
}

fn canonicalize_query_string(raw_query: &str) -> String {
    if raw_query.is_empty() {
        return String::new();
    }
    let mut pairs: Vec<(String, String)> = raw_query
        .split('&')
        .filter(|part| !part.is_empty())
        .map(|part| {
            let (k, v) = part.split_once('=').unwrap_or((part, ""));
            (
                aws_uri_encode_bytes(&percent_decode_bytes(k), true),
                aws_uri_encode_bytes(&percent_decode_bytes(v), true),
            )
        })
        .collect();
    pairs.sort();
    pairs
        .into_iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("&")
}

fn normalize_header_value(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut prev_space = false;
    for ch in raw.trim().chars() {
        if ch == ' ' || ch == '\t' {
            if !prev_space {
                out.push(' ');
                prev_space = true;
            }
        } else {
            out.push(ch);
            prev_space = false;
        }
    }
    out
}

fn hmac_sha256(key: &[u8], data: &[u8]) -> [u8; 32] {
    let signing_key = hmac::Key::new(hmac::HMAC_SHA256, key);
    let tag = hmac::sign(&signing_key, data);
    let mut out = [0u8; 32];
    out.copy_from_slice(tag.as_ref());
    out
}

/// Computes AWS Signature Version 4 (`AWS4-HMAC-SHA256`) headers for S3 / Cloudflare R2 requests.
pub fn sign_aws_sigv4(params: &AwsSigV4Params<'_>) -> Result<AwsSigV4Headers, CryptoError> {
    if params.amz_date.len() != 16
        || !params.amz_date.ends_with('Z')
        || params.amz_date.as_bytes()[8] != b'T'
    {
        return Err(CryptoError::InvalidInput(format!(
            "amz_date must match YYYYMMDDTHHMMSSZ (got '{}')",
            params.amz_date
        )));
    }
    if params.access_key_id.is_empty()
        || params.secret_access_key.is_empty()
        || params.region.is_empty()
        || params.service.is_empty()
    {
        return Err(CryptoError::InvalidInput(
            "SigV4 access_key_id, secret_access_key, region, and service must not be empty"
                .to_owned(),
        ));
    }

    let (host, raw_path, raw_query) = parse_sigv4_url(params.url)?;
    let date_stamp = &params.amz_date[..8];
    let canonical_uri = canonicalize_uri_path(raw_path);
    let canonical_query = canonicalize_query_string(raw_query);

    let mut header_map: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for &(k, v) in params.extra_headers {
        let lower_name: String = k.trim().chars().map(|c| c.to_ascii_lowercase()).collect();
        header_map
            .entry(lower_name)
            .or_default()
            .push(normalize_header_value(v));
    }
    header_map.insert("host".to_owned(), vec![normalize_header_value(&host)]);
    header_map.insert(
        "x-amz-content-sha256".to_owned(),
        vec![normalize_header_value(params.content_sha256)],
    );
    header_map.insert("x-amz-date".to_owned(), vec![params.amz_date.to_owned()]);
    if let Some(tok) = params.session_token {
        header_map.insert("x-amz-security-token".to_owned(), vec![normalize_header_value(tok)]);
    }

    let mut canonical_headers = String::new();
    let mut signed_header_names = Vec::with_capacity(header_map.len());
    for (k, vals) in &header_map {
        canonical_headers.push_str(k);
        canonical_headers.push(':');
        canonical_headers.push_str(&vals.join(","));
        canonical_headers.push('\n');
        signed_header_names.push(k.as_str());
    }
    let signed_headers = signed_header_names.join(";");

    let canonical_request = format!(
        "{}\n{}\n{}\n{}\n{}\n{}",
        params.method.to_ascii_uppercase(),
        canonical_uri,
        canonical_query,
        canonical_headers,
        signed_headers,
        params.content_sha256,
    );

    let credential_scope =
        format!("{date_stamp}/{}/{}/aws4_request", params.region, params.service);
    let canonical_request_hash = sha256_bytes_hex(canonical_request.as_bytes());
    let string_to_sign =
        format!("AWS4-HMAC-SHA256\n{}\n{credential_scope}\n{canonical_request_hash}", params.amz_date);

    let mut k_secret = Vec::with_capacity(4 + params.secret_access_key.len());
    k_secret.extend_from_slice(b"AWS4");
    k_secret.extend_from_slice(params.secret_access_key.as_bytes());
    let k_date = hmac_sha256(&k_secret, date_stamp.as_bytes());
    let k_region = hmac_sha256(&k_date, params.region.as_bytes());
    let k_service = hmac_sha256(&k_region, params.service.as_bytes());
    let k_signing = hmac_sha256(&k_service, b"aws4_request");
    let sig_bytes = hmac_sha256(&k_signing, string_to_sign.as_bytes());
    let signature = hex_lower(&sig_bytes);

    let authorization = format!(
        "AWS4-HMAC-SHA256 Credential={}/{credential_scope}, SignedHeaders={signed_headers}, Signature={signature}",
        params.access_key_id
    );

    Ok(AwsSigV4Headers {
        host,
        amz_date: params.amz_date.to_owned(),
        content_sha256: params.content_sha256.to_owned(),
        security_token: params.session_token.map(str::to_owned),
        signed_headers,
        signature,
        authorization,
    })
}

/// Splits Unix epoch seconds into `(year, month, day, hour, minute, second, weekday_sun0)`
/// in proleptic Gregorian UTC using Howard Hinnant's civil-from-days algorithm.
#[must_use]
pub(crate) fn unix_secs_to_utc_calendar(unix_secs: u64) -> (i64, u64, u64, u64, u64, u64, usize) {
    let days = (unix_secs / 86_400) as i64;
    let rem = unix_secs % 86_400;
    let hour = rem / 3_600;
    let minute = (rem % 3_600) / 60;
    let second = rem % 60;
    // 1970-01-01 was a Thursday (index 4 where Sun = 0).
    let weekday = (days.rem_euclid(7) as usize + 4) % 7;

    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + i64::from(month <= 2);

    (year, month, day, hour, minute, second, weekday)
}

/// Formats a [`SystemTime`] as an AWS SigV4 UTC timestamp (`YYYYMMDDTHHMMSSZ`).
#[must_use]
pub fn format_amz_date(time: SystemTime) -> String {
    let secs = time.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
    let (year, month, day, hour, minute, second, _) = unix_secs_to_utc_calendar(secs);
    format!("{year:04}{month:02}{day:02}T{hour:02}{minute:02}{second:02}Z")
}
