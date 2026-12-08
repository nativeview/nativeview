//! Shared web-auth URL and callback-scheme validation policy.
//!
//! Every `authenticate` ingress passes through [`WebAuthRules`] (`contract = "crate::WebAuthRules"`),
//! ensuring identical URL/scheme safety and byte caps across Rust, Apple, Linux, Windows, Android,
//! Web, Dart, and Flutter leaves.

use std::cell::Cell;

use nativeview_abi::NvModStatus;
use nativeview_abi::policy::{PolicyConsumer, PolicyHome, PolicyLang};

use crate::spec::{WebAuthContract, WebAuthRequest, WebAuthResult};

nativeview_abi::nv_policy! {
    /// Shared web-auth limits consumed by all host leaves (`nativeview_web_auth::contract`).
    pub policy WEB_AUTH_POLICY = "web-auth" in PolicyHome::Module("web-auth"), consumers [
        PolicyConsumer {
            lang: PolicyLang::C,
            path: "packages/modules/web-auth/cxx/include/",
        },
        PolicyConsumer {
            lang: PolicyLang::JavaScript,
            path: "packages/modules/web-auth/web/js/",
        },
        PolicyConsumer {
            lang: PolicyLang::Java,
            path: "packages/modules/web-auth/android/src/main/java/io/github/nativeview/webauth/",
        },
        PolicyConsumer {
            lang: PolicyLang::Dart,
            path: "packages/modules/web-auth/dart/lib/src/",
        },
    ];
    /// Maximum UTF-8 byte length of an authorization URL.
    pub const MAX_WEB_AUTH_URL_BYTES: usize = 8_192;
    /// Maximum ASCII byte length of a callback URI scheme (RFC 3986).
    pub const MAX_WEB_AUTH_CALLBACK_SCHEME_BYTES: usize = 64;
    /// Maximum UTF-8 byte length of a returned callback URL.
    pub const MAX_WEB_AUTH_CALLBACK_URL_BYTES: usize = 8_192;
}

/// Maximum HTTP request buffer size accepted by RFC 8252 desktop loopback listeners.
pub const MAX_WEB_AUTH_LOOPBACK_HTTP_BYTES: usize = 16_384;

const DISALLOWED_CALLBACK_SCHEMES: &[&str] = &[
    "javascript",
    "data",
    "file",
    "about",
    "vbscript",
    "blob",
    "filesystem",
];

#[inline]
const fn is_ascii_disallowed_uri_char(b: u8) -> bool {
    b <= 0x20
        || b == 0x7F
        || matches!(
            b,
            b'"' | b'<' | b'>' | b'\\' | b'`' | b'{' | b'}' | b'|' | b'^'
        )
}

#[inline]
const fn is_unicode_disallowed_control_or_bidi(ch: char) -> bool {
    matches!(
        ch,
        '\u{0080}'..='\u{009F}'
            | '\u{00A0}'
            | '\u{061C}'
            | '\u{1680}'
            | '\u{2000}'..='\u{200F}'
            | '\u{2028}'..='\u{202F}'
            | '\u{205F}'
            | '\u{2066}'..='\u{2069}'
            | '\u{3000}'
    )
}

#[inline]
fn has_disallowed_url_chars(s: &str) -> bool {
    if s.is_ascii() {
        return s.bytes().any(is_ascii_disallowed_uri_char);
    }
    s.chars().any(|ch| {
        (ch.is_ascii() && is_ascii_disallowed_uri_char(ch as u8))
            || ch.is_control()
            || ch.is_whitespace()
            || is_unicode_disallowed_control_or_bidi(ch)
    })
}

/// Checks whether `authority` begins with a valid non-empty host (without userinfo `@` or empty host).
#[inline]
fn extract_authority_host(rest: &str) -> Option<&str> {
    let authority_end = rest
        .as_bytes()
        .iter()
        .position(|&b| matches!(b, b'/' | b'?' | b'#'))
        .unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    if authority.is_empty() || authority.as_bytes().contains(&b'@') {
        return None;
    }
    if let Some(after_open) = authority.strip_prefix('[') {
        let close = after_open.find(']')?;
        let bracketed = &authority[..=close + 1];
        let tail = &authority[close + 2..];
        if !tail.is_empty() {
            let port = tail.strip_prefix(':')?;
            if !is_valid_port(port) {
                return None;
            }
        }
        return Some(bracketed);
    }
    let (host, port_opt) = match authority.find(':') {
        Some(colon) => (&authority[..colon], Some(&authority[colon + 1..])),
        None => (authority, None),
    };
    if host.is_empty() {
        return None;
    }
    if let Some(port) = port_opt
        && !is_valid_port(port)
    {
        return None;
    }
    Some(host)
}

#[inline]
fn is_valid_port(port: &str) -> bool {
    if port.is_empty() || port.len() > 5 || !port.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    let mut val: u32 = 0;
    for b in port.bytes() {
        val = val * 10 + u32::from(b - b'0');
    }
    val <= 65_535
}

#[inline]
fn is_loopback_host(host: &str) -> bool {
    host == "127.0.0.1" || host == "[::1]" || host.eq_ignore_ascii_case("localhost")
}

/// Validates an authorization URL with zero heap allocations on both success and failure.
///
/// Permits `https://` with a non-empty host, or `http://` strictly for RFC 8252 loopback hosts
/// (`127.0.0.1`, `[::1]`, or `localhost`). Rejects `javascript:`, `file:`, `data:`, non-loopback
/// `http://`, embedded userinfo, control/whitespace/Bidi characters, and URLs exceeding
/// [`MAX_WEB_AUTH_URL_BYTES`].
#[inline]
pub fn validate_auth_url(url: &str) -> Result<&str, NvModStatus> {
    if url.is_empty() || url.len() > MAX_WEB_AUTH_URL_BYTES || has_disallowed_url_chars(url) {
        return Err(NvModStatus::InvalidArg);
    }
    let colon = url.find("://").ok_or(NvModStatus::InvalidArg)?;
    let scheme = &url[..colon];
    let rest = &url[colon + 3..];
    let host = extract_authority_host(rest).ok_or(NvModStatus::InvalidArg)?;

    if scheme.eq_ignore_ascii_case("https") {
        // Require at least one valid host character (no bare dots or spaces).
        if host.bytes().all(|b| b == b'.') {
            return Err(NvModStatus::InvalidArg);
        }
        return Ok(url);
    }
    if scheme.eq_ignore_ascii_case("http") && is_loopback_host(host) {
        return Ok(url);
    }
    Err(NvModStatus::InvalidArg)
}

/// Validates a callback URI scheme with zero heap allocations on both success and failure.
///
/// Enforces RFC 3986 scheme grammar (`[A-Za-z][A-Za-z0-9+.-]*`, `1..=64` ASCII bytes) and rejects
/// dangerous schemes (`javascript`, `data`, `file`, `about`, `vbscript`, `blob`, `filesystem`).
/// Permits custom app schemes (e.g. `nvauth`, `myapp`) and `http`/`https` (e.g. for RFC 8252
/// loopback or universal-link / same-origin web callbacks).
#[inline]
pub fn validate_callback_scheme(scheme: &str) -> Result<&str, NvModStatus> {
    let bytes = scheme.as_bytes();
    if bytes.is_empty() || bytes.len() > MAX_WEB_AUTH_CALLBACK_SCHEME_BYTES {
        return Err(NvModStatus::InvalidArg);
    }
    if !bytes[0].is_ascii_alphabetic() {
        return Err(NvModStatus::InvalidArg);
    }
    if !bytes[1..]
        .iter()
        .all(|&b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
    {
        return Err(NvModStatus::InvalidArg);
    }
    for &denied in DISALLOWED_CALLBACK_SCHEMES {
        if scheme.eq_ignore_ascii_case(denied) {
            return Err(NvModStatus::InvalidArg);
        }
    }
    Ok(scheme)
}

/// Validates a returned callback URL against `expected_scheme` with zero heap allocations.
#[inline]
pub fn validate_callback_url<'a>(
    callback_url: &'a str,
    expected_scheme: &str,
) -> Result<&'a str, NvModStatus> {
    validate_callback_scheme(expected_scheme)?;
    if callback_url.is_empty()
        || callback_url.len() > MAX_WEB_AUTH_CALLBACK_URL_BYTES
        || has_disallowed_url_chars(callback_url)
    {
        return Err(NvModStatus::InvalidArg);
    }
    let colon = callback_url.find(':').ok_or(NvModStatus::InvalidArg)?;
    let actual_scheme = &callback_url[..colon];
    if !actual_scheme.eq_ignore_ascii_case(expected_scheme) {
        return Err(NvModStatus::InvalidArg);
    }
    Ok(callback_url)
}

/// Validates a complete [`WebAuthRequest`] with zero heap allocations.
#[inline]
pub fn validate_web_auth_request(request: &WebAuthRequest) -> Result<(), NvModStatus> {
    validate_auth_url(&request.url)?;
    validate_callback_scheme(&request.callback_scheme)?;
    Ok(())
}

thread_local! {
    static IN_CONTRACT_SCOPE: Cell<bool> = const { Cell::new(false) };
}

struct ContractScopeGuard(bool);

impl ContractScopeGuard {
    #[inline]
    fn enter() -> Self {
        let prev = IN_CONTRACT_SCOPE.with(|flag| flag.replace(true));
        Self(prev)
    }
}

impl Drop for ContractScopeGuard {
    #[inline]
    fn drop(&mut self) {
        IN_CONTRACT_SCOPE.with(|flag| flag.set(self.0));
    }
}

/// Returns `true` when executing inside a [`WebAuthRules`] contract hook on this thread, letting
/// backend implementations skip redundant second-pass validation.
#[inline]
pub fn is_in_web_auth_contract_scope() -> bool {
    IN_CONTRACT_SCOPE.with(Cell::get)
}

/// Validates `request` unless the current thread is already inside [`WebAuthRules::authenticate`].
#[inline]
pub fn validate_web_auth_request_if_unchecked(request: &WebAuthRequest) -> Result<(), NvModStatus> {
    if is_in_web_auth_contract_scope() {
        Ok(())
    } else {
        validate_web_auth_request(request)
    }
}

/// Spec contract (`contract = "crate::WebAuthRules"`): enforces single-source URL and callback
/// scheme validation before every `authenticate` call across all platform leaves and callers.
#[derive(Debug, Clone, Copy, Default)]
pub struct WebAuthRules;

impl WebAuthContract for WebAuthRules {
    #[inline]
    fn authenticate(
        request: WebAuthRequest,
        on_done: Box<dyn FnOnce(Result<WebAuthResult, NvModStatus>) + Send>,
        next: impl FnOnce(
            WebAuthRequest,
            Box<dyn FnOnce(Result<WebAuthResult, NvModStatus>) + Send>,
        ) -> Option<u64>,
    ) -> Option<u64> {
        if let Err(status) = validate_web_auth_request_if_unchecked(&request) {
            on_done(Err(status));
            return None;
        }
        let _guard = ContractScopeGuard::enter();
        next(request, on_done)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_rs_bootstrap_policy_matches_web_auth_policy() {
        let build_rs = include_str!("../build.rs");
        for (name, val) in [
            ("NV_MAX_WEB_AUTH_URL_BYTES", MAX_WEB_AUTH_URL_BYTES),
            (
                "NV_MAX_WEB_AUTH_CALLBACK_SCHEME_BYTES",
                MAX_WEB_AUTH_CALLBACK_SCHEME_BYTES,
            ),
            (
                "NV_MAX_WEB_AUTH_CALLBACK_URL_BYTES",
                MAX_WEB_AUTH_CALLBACK_URL_BYTES,
            ),
        ] {
            let expected = format!("#define {name} {val}u");
            assert!(
                build_rs.contains(&expected),
                "build.rs bootstrap header drifted: missing `{expected}`"
            );
        }
    }

    #[test]
    fn auth_url_validation_accepts_https_and_loopback_http_only() {
        assert!(validate_auth_url("https://accounts.example.com/authorize?client_id=123").is_ok());
        assert!(validate_auth_url("HTTPS://auth.example.com:8443/login").is_ok());
        assert!(validate_auth_url("http://127.0.0.1:8080/authorize").is_ok());
        assert!(validate_auth_url("http://127.0.0.1/authorize").is_ok());
        assert!(validate_auth_url("http://[::1]:8080/authorize").is_ok());
        assert!(validate_auth_url("http://localhost:3000/oauth?state=abc").is_ok());
        assert!(validate_auth_url("http://LOCALHOST/oauth").is_ok());

        for bad in [
            "",
            "http://example.com/authorize",
            "http://127.0.0.1.evil.com/authorize",
            "http://localhost.evil.com/authorize",
            "http://user@127.0.0.1/authorize",
            "https://user:pass@example.com/authorize",
            "https:///missing-host",
            "https://.../dots",
            "javascript:alert(1)",
            "file:///etc/passwd",
            "data:text/html,<h1>x</h1>",
            "https://example.com/a b",
            "https://example.com/a\nb",
            "https://example.com/a\0b",
            "https://example.com/\u{202E}spoof",
            "https://example.com/\u{200B}zwsp",
            "https://example.com/\u{200C}zwnj",
            "https://example.com/\u{200D}zwj",
            "https://example.com/\"quote",
            "https://example.com/<tag>",
            "https://example.com/a\\b",
            "https://example.com/`cmd`",
            "https://example.com/{brace}",
            "https://example.com/a|b",
            "https://example.com/a^b",
            "http://127.0.0.1:99999/bad-port",
        ] {
            assert_eq!(
                validate_auth_url(bad),
                Err(NvModStatus::InvalidArg),
                "expected `{bad}` to be rejected"
            );
        }
        let oversized = format!("https://example.com/{}", "a".repeat(MAX_WEB_AUTH_URL_BYTES));
        assert_eq!(validate_auth_url(&oversized), Err(NvModStatus::InvalidArg));
    }

    #[test]
    fn callback_scheme_validation_enforces_rfc3986_and_denylist() {
        for good in ["nvauth", "myapp", "com.example.app", "a+b-c.1", "http", "https"] {
            assert!(
                validate_callback_scheme(good).is_ok(),
                "expected `{good}` to be accepted"
            );
        }
        for bad in [
            "",
            "1abc",
            "+abc",
            "my_app",
            "my app",
            "nvauth://",
            "javascript",
            "JavaScript",
            "data",
            "file",
            "about",
            "vbscript",
            "blob",
            "filesystem",
        ] {
            assert_eq!(
                validate_callback_scheme(bad),
                Err(NvModStatus::InvalidArg),
                "expected `{bad}` to be rejected"
            );
        }
        let oversized = "a".repeat(MAX_WEB_AUTH_CALLBACK_SCHEME_BYTES + 1);
        assert_eq!(
            validate_callback_scheme(&oversized),
            Err(NvModStatus::InvalidArg)
        );
    }
}
