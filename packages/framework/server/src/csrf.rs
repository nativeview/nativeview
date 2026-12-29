//! Standalone composable CSRF policy, strict Content-Type checks, session cookie helper,
//! and same-origin redirect validation.

use crate::origin::{Predicate, dns_name};
use core::fmt;
use http::request::Parts;

use http::header::{AsHeaderName, CONTENT_TYPE, COOKIE, ORIGIN};
use http::{HeaderMap, HeaderName, Method};
use nativeview_rpc::RpcStatus;

use crate::auth::extract_bearer_token_strict;

const HDR_SEC_FETCH_SITE: HeaderName = HeaderName::from_static("sec-fetch-site");

/// Outcome returned when [`CsrfPolicy`] admits a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CsrfVerdict {
    /// True when browser Origin/Fetch-Metadata checks were bypassed because a valid single
    /// `Authorization: Bearer` header was present. Callers MUST strip `Cookie` before running
    /// authentication or handlers whenever this is `true`.
    pub bypassed_via_bearer: bool,
}

/// The synchronous checks either establish authority or require a tenant lookup.
enum OriginCheck<'a> {
    Accepted(CsrfVerdict),
    Verify(&'a str),
}

const UNTRUSTED_ORIGIN: PolicyRejection =
    PolicyRejection::forbidden("Origin does not match configured canonical origins");

/// Failure returned by [`CsrfPolicy`] checks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PolicyRejection {
    /// HTTP-native RPC status (`PermissionDenied` or `UnsupportedMediaType`).
    pub status: RpcStatus,
    /// Static reason string explaining why the request was rejected.
    pub reason: &'static str,
}

impl PolicyRejection {
    /// Creates a `403 Forbidden` ([`RpcStatus::PermissionDenied`]) policy rejection.
    #[inline]
    pub const fn forbidden(reason: &'static str) -> Self {
        Self {
            status: RpcStatus::PermissionDenied,
            reason,
        }
    }

    /// Creates a `415 Unsupported Media Type` ([`RpcStatus::UnsupportedMediaType`]) rejection.
    #[inline]
    pub const fn unsupported_media_type(reason: &'static str) -> Self {
        Self {
            status: RpcStatus::UnsupportedMediaType,
            reason,
        }
    }
}

impl fmt::Display for PolicyRejection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.status.code_str(), self.reason)
    }
}

impl std::error::Error for PolicyRejection {}

/// Fail-closed CSRF and media-type policy layer kept strictly separate from [`crate::AuthResolver`].
///
/// Rules enforced on non-safe methods (`POST`, `PUT`, `PATCH`, `DELETE`):
/// 1. Duplicate single-value security headers (`Authorization`, `Sec-Fetch-Site`, `Origin`,
///    `Content-Type`) fail closed immediately (`403` / `415`).
/// 2. A single `Authorization: Bearer <token>` request bypasses browser Origin checks and signals
///    [`CsrfVerdict::bypassed_via_bearer`] so [`crate::Server`] strips `Cookie` before auth.
/// 3. `Sec-Fetch-Site`, when present, MUST be `"same-origin"` or `"none"`; `"cross-site"`,
///    `"same-site"` (sibling subdomains), and unknown values fail closed (`403`).
/// 4. `Origin`, when present, MUST NOT be `"null"` and MUST match a canonical configured origin
///    in `allowed_origins` (case-insensitive scheme/host, default `:80`/`:443` normalized, never
///    compared against the untrusted `Host` header).
/// 5. When BOTH `Sec-Fetch-Site` and `Origin` are absent AND a `Cookie` header is present,
///    fail closed (`403`).
/// 6. Binary RPC endpoints additionally require an exact media type essence match (e.g.
///    `application/cbor`), blocking CORS simple-request smuggling via `text/plain`.
///
/// # Examples
///
/// ```rust
/// use http::{HeaderMap, HeaderValue, Method};
/// use nativeview_server::CsrfPolicy;
///
/// let policy = CsrfPolicy::allow_origins(["https://app.example.com"]);
/// let mut headers = HeaderMap::new();
/// headers.insert("origin", HeaderValue::from_static("https://app.example.com"));
/// headers.insert("sec-fetch-site", HeaderValue::from_static("same-origin"));
/// assert!(policy.check_origin(&Method::POST, &headers).is_ok());
/// ```
#[derive(Debug, Clone)]
pub struct CsrfPolicy {
    allowed_origins: Vec<String>,
    predicate: Option<Predicate>,
    same_site: bool,
}

impl CsrfPolicy {
    /// Creates a policy trusting only the listed canonical same-origin entries (e.g.
    /// `"https://app.example.com"`). Entries represent this server's own canonical origin(s):
    /// `Sec-Fetch-Site: same-site` (sibling subdomains) and `cross-site` are rejected by default.
    ///
    /// Denies all cookie origins if any entry is malformed (missing `http://`/`https://`, contains a path/query/userinfo,
    /// or has an invalid port). Use [`Self::try_allow_origins`] for fallible construction from runtime
    /// configuration, or [`Self::bearer_only`] for token-only APIs.
    pub fn allow_origins<I, S>(origins: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Self::try_allow_origins(origins).unwrap_or_else(|_| Self::bearer_only())
    }

    /// Fallible version of [`Self::allow_origins`] validating and normalizing each origin at startup.
    pub fn try_allow_origins<I, S>(origins: I) -> Result<Self, &'static str>
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let mut allowed_origins = Vec::new();
        for raw in origins {
            let raw_s = raw.into();
            let canonical = configured_origin(&raw_s)?;
            if !allowed_origins
                .iter()
                .any(|existing| existing == &canonical)
            {
                allowed_origins.push(canonical);
            }
        }
        if allowed_origins.is_empty() {
            return Err(
                "allow_origins requires at least one origin; use CsrfPolicy::bearer_only() for token-only APIs",
            );
        }
        Ok(Self {
            allowed_origins,
            ..Self::bearer_only()
        })
    }

    /// Creates a policy with an empty browser origin allowlist: only `Authorization: Bearer`
    /// requests (or non-cookie server-to-server requests with no `Origin` header) are admitted.
    #[inline]
    pub const fn bearer_only() -> Self {
        Self {
            allowed_origins: Vec::new(),
            predicate: None,
            same_site: false,
        }
    }

    /// Authorizes browser origins asynchronously. No decision is cached across requests.
    pub fn dynamic(
        predicate: impl for<'a> Fn(&'a str, &'a Parts) -> nativeview_rpc::BoxFuture<'a, bool>
        + Send
        + Sync
        + 'static,
    ) -> Self {
        Self {
            predicate: Some(Predicate(std::sync::Arc::new(predicate))),
            ..Self::bearer_only()
        }
    }

    /// Attaches an asynchronous per-request origin predicate alongside any static allowlist.
    /// Static origins are checked first with zero allocations; non-matching origins fall through
    /// to `predicate`.
    pub fn with_dynamic(
        mut self,
        predicate: impl for<'a> Fn(&'a str, &'a Parts) -> nativeview_rpc::BoxFuture<'a, bool>
        + Send
        + Sync
        + 'static,
    ) -> Self {
        self.predicate = Some(Predicate(std::sync::Arc::new(predicate)));
        self
    }

    /// Admit sibling subdomains only when accompanied by an independently trusted Origin.
    pub fn allow_same_site(mut self, allow: bool) -> Self {
        self.same_site = allow;
        self
    }

    /// Returns `true` when `Sec-Fetch-Site: same-site` requests with a trusted `Origin` are admitted.
    #[inline]
    pub const fn allows_same_site(&self) -> bool {
        self.same_site
    }

    /// Request-aware variant of the static origin check, including tenant predicates.
    pub async fn check_request_origin(
        &self,
        parts: &Parts,
    ) -> Result<CsrfVerdict, PolicyRejection> {
        self.check_for_request(parts, false).await
    }

    pub(crate) async fn check_for_request(
        &self,
        parts: &Parts,
        cookie_get: bool,
    ) -> Result<CsrfVerdict, PolicyRejection> {
        match self.check_headers(&parts.method, &parts.headers, cookie_get)? {
            OriginCheck::Accepted(verdict) => Ok(verdict),
            OriginCheck::Verify(raw) => {
                if let Some(predicate) = &self.predicate
                    && predicate.admit(raw, parts).await.is_some()
                {
                    Ok(CsrfVerdict {
                        bypassed_via_bearer: false,
                    })
                } else {
                    Err(UNTRUSTED_ORIGIN)
                }
            }
        }
    }

    /// Returns the configured canonical allowed origins.
    #[inline]
    pub fn allowed_origins(&self) -> &[String] {
        &self.allowed_origins
    }

    /// Returns `true` when cookie-authenticated browser origins are configured (`false` for
    /// [`Self::bearer_only`]).
    #[inline]
    pub fn allows_cookies(&self) -> bool {
        self.predicate.is_some() || !self.allowed_origins.is_empty()
    }

    /// Returns `true` when `incoming` matches one of the configured canonical allowed origins.
    #[inline]
    pub(crate) fn is_origin_allowed(&self, incoming: &str) -> bool {
        self.allowed_origins
            .iter()
            .any(|allowed| origin_matches_canonical(allowed, incoming))
    }

    /// Validates origin & fetch-metadata rules for a state-changing request without allocating.
    ///
    /// For dynamic origin predicates (`CsrfPolicy::dynamic` / `with_dynamic`), call
    /// [`Self::check_request_origin`] instead.
    pub fn check_origin(
        &self,
        method: &Method,
        headers: &HeaderMap,
    ) -> Result<CsrfVerdict, PolicyRejection> {
        match self.check_headers(method, headers, false)? {
            OriginCheck::Accepted(verdict) => Ok(verdict),
            OriginCheck::Verify(_) => Err(UNTRUSTED_ORIGIN),
        }
    }

    fn check_headers<'a>(
        &self,
        method: &Method,
        headers: &'a HeaderMap,
        cookie_get: bool,
    ) -> Result<OriginCheck<'a>, PolicyRejection> {
        if !cookie_get && matches!(*method, Method::GET | Method::HEAD | Method::OPTIONS) {
            return Ok(OriginCheck::Accepted(CsrfVerdict {
                bypassed_via_bearer: false,
            }));
        }

        let origin = single_header_str(headers, ORIGIN)
            .map_err(|_| PolicyRejection::forbidden("duplicate or invalid Origin header"))?;
        let sec_fetch_site = single_header_str(headers, &HDR_SEC_FETCH_SITE).map_err(|_| {
            PolicyRejection::forbidden("duplicate or invalid Sec-Fetch-Site header")
        })?;
        match extract_bearer_token_strict(headers) {
            Ok(Some(_)) => {
                return Ok(OriginCheck::Accepted(CsrfVerdict {
                    bypassed_via_bearer: true,
                }));
            }
            Err(_) => {
                return Err(PolicyRejection::forbidden(
                    "duplicate or invalid Authorization header",
                ));
            }
            Ok(None) => {}
        }

        if !self.allows_cookies() && headers.contains_key(COOKIE) {
            return Err(PolicyRejection::forbidden(
                "cookie-authenticated POST rejected by bearer-only policy",
            ));
        }

        if let Some(site) = sec_fetch_site {
            let trimmed = site.trim();
            if !(trimmed.eq_ignore_ascii_case("same-origin")
                || trimmed.eq_ignore_ascii_case("none")
                || (self.same_site
                    && origin.is_some()
                    && trimmed.eq_ignore_ascii_case("same-site")))
            {
                return Err(PolicyRejection::forbidden(
                    "rejected by Sec-Fetch-Site policy",
                ));
            }
        }

        if let Some(origin_val) = origin {
            let trimmed = origin_val.trim();
            if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("null") {
                return Err(PolicyRejection::forbidden("rejected null or empty Origin"));
            }
            if !self.is_origin_allowed(trimmed) {
                return Ok(OriginCheck::Verify(trimmed));
            }
        }

        if !cookie_get
            && sec_fetch_site.is_none()
            && origin.is_none()
            && headers.contains_key(COOKIE)
        {
            return Err(PolicyRejection::forbidden(
                "cookie-authenticated POST requires Origin or Sec-Fetch-Site",
            ));
        }

        Ok(OriginCheck::Accepted(CsrfVerdict {
            bypassed_via_bearer: false,
        }))
    }

    /// Validates both origin rules AND a single exact `Content-Type` essence (e.g.
    /// `"application/cbor"`). Zero heap allocations.
    pub fn check_content_type_and_origin(
        &self,
        method: &Method,
        headers: &HeaderMap,
        expected_media_type: &str,
    ) -> Result<CsrfVerdict, PolicyRejection> {
        let verdict = self.check_origin(method, headers)?;
        Self::check_media_type(headers, expected_media_type)?;
        Ok(verdict)
    }

    pub(crate) async fn check_request(
        &self,
        parts: &Parts,
        media: &str,
    ) -> Result<CsrfVerdict, PolicyRejection> {
        Self::check_media_type(&parts.headers, media)?;
        self.check_request_origin(parts).await
    }

    pub(crate) fn check_media_type(
        headers: &HeaderMap,
        expected_media_type: &str,
    ) -> Result<(), PolicyRejection> {
        let raw_ct = single_header_str(headers, CONTENT_TYPE)
            .map_err(|_| {
                PolicyRejection::unsupported_media_type("duplicate or invalid Content-Type header")
            })?
            .ok_or_else(|| {
                PolicyRejection::unsupported_media_type("missing Content-Type header")
            })?;
        if !crate::media::matches_content_type(raw_ct, expected_media_type) {
            return Err(PolicyRejection::unsupported_media_type(
                "unexpected Content-Type media type",
            ));
        }
        Ok(())
    }
}

#[inline]
pub(crate) fn single_header_str<K: AsHeaderName>(
    headers: &HeaderMap,
    name: K,
) -> Result<Option<&str>, &'static str> {
    let mut iter = headers.get_all(name).iter();
    let Some(first) = iter.next() else {
        return Ok(None);
    };
    if iter.next().is_some() {
        return Err("duplicate header");
    }
    first.to_str().map(Some).map_err(|_| "non-utf8 header")
}

/// Accept a root URL in configuration only. A serialized request Origin has no path.
pub(crate) fn configured_origin(raw: &str) -> Result<String, &'static str> {
    let raw = raw.trim();
    canonicalize_origin(raw.strip_suffix('/').unwrap_or(raw))
}

/// Normalizes and validates an origin string (`scheme://host[:port]` with default `:80`/`:443`
/// stripped and ASCII lowercased).
pub(crate) fn canonicalize_origin(raw: &str) -> Result<String, &'static str> {
    let trimmed = raw.trim();
    let (scheme, rest, default_port) =
        if let Some(rest) = strip_prefix_ignore_ascii_case(trimmed, "https://") {
            ("https://", rest, "443")
        } else if let Some(rest) = strip_prefix_ignore_ascii_case(trimmed, "http://") {
            ("http://", rest, "80")
        } else {
            return Err("origin must start with http:// or https://");
        };

    if rest.is_empty()
        || rest
            .bytes()
            .any(|b| b <= 0x20 || b >= 0x7f || matches!(b, b'/' | b'?' | b'#' | b'@' | b'\\'))
    {
        return Err(
            "origin must contain only scheme://host[:port] with no path, query, or userinfo",
        );
    }

    let (host, port) = split_host_port(rest)?;
    if !(dns_name(host)
        || (host.starts_with('[')
            && host.ends_with(']')
            && host[1..host.len() - 1]
                .parse::<std::net::Ipv6Addr>()
                .is_ok()))
    {
        return Err("invalid origin host");
    }

    let default_port_num: u16 = default_port.parse().unwrap_or(0);
    let parsed_port = match port {
        Some(p) => Some(p.parse::<u16>().map_err(|_| "invalid port in origin")?),
        None => None,
    };
    let normalized_port = parsed_port.filter(|&num| num != default_port_num);
    let port_str = normalized_port.map(|n| n.to_string());
    let mut out = String::with_capacity(
        scheme.len() + host.len() + port_str.as_ref().map_or(0, |p| 1 + p.len()),
    );
    out.push_str(scheme);
    for b in host.bytes() {
        // allow(to_ascii_lowercase): single byte by value, zero heap allocation
        out.push(b.to_ascii_lowercase() as char);
    }
    if let Some(p) = port_str {
        out.push(':');
        out.push_str(&p);
    }
    Ok(out)
}

/// Zero-allocation comparison between a pre-canonicalized allowed origin and an incoming
/// `Origin` header (normalizing optional default `:80`/`:443` ports and ASCII case).
pub(crate) fn origin_matches_canonical(allowed: &str, incoming: &str) -> bool {
    if allowed.eq_ignore_ascii_case(incoming) {
        return true;
    }
    // A default port can only be appended to an authority without an existing port.
    for (scheme, suffix) in [("https://", ":443"), ("http://", ":80")] {
        if let Some(without_port) = incoming.strip_suffix(suffix)
            && allowed.eq_ignore_ascii_case(without_port)
            && let Some(authority) = allowed.strip_prefix(scheme)
            && matches!(split_host_port(authority), Ok((_, None)))
        {
            return true;
        }
    }
    false
}

fn split_host_port(authority: &str) -> Result<(&str, Option<&str>), &'static str> {
    if let Some(after_bracket) = authority.strip_prefix('[') {
        let end = after_bracket
            .find(']')
            .ok_or("unclosed IPv6 bracket in origin")?;
        if end == 0 {
            return Err("empty IPv6 host in origin");
        }
        let host = &authority[..end + 2];
        let tail = &after_bracket[end + 1..];
        if tail.is_empty() {
            return Ok((host, None));
        }
        let port = tail
            .strip_prefix(':')
            .ok_or("unexpected trailing bytes after IPv6 origin host")?;
        validate_port(port)?;
        return Ok((host, Some(port)));
    }

    if let Some((host, port)) = authority.rsplit_once(':') {
        if host.contains(':') {
            return Err("IPv6 origin host must be enclosed in brackets");
        }
        validate_port(port)?;
        Ok((host, Some(port)))
    } else {
        Ok((authority, None))
    }
}

fn validate_port(port: &str) -> Result<(), &'static str> {
    if port.is_empty() || !port.bytes().all(|b| b.is_ascii_digit()) {
        return Err("invalid port in origin");
    }
    let parsed: u16 = port.parse().map_err(|_| "origin port out of u16 range")?;
    if parsed == 0 {
        return Err("origin port must be non-zero");
    }
    Ok(())
}

#[inline]
fn strip_prefix_ignore_ascii_case<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    if s.as_bytes()
        .get(..prefix.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(prefix.as_bytes()))
    {
        Some(&s[prefix.len()..])
    } else {
        None
    }
}

/// Formats a hardened `Set-Cookie` header value with explicit `HttpOnly; SameSite=Lax; Path=/`
/// (avoiding Chrome's 2-minute implicit Lax+POST window).
///
/// For production HTTPS deployments (`secure = true`), prefer prefixing the cookie name with
/// `"__Host-"` (e.g. `"__Host-nv_session"`) so browsers enforce `Secure`, `Path=/`, and no
/// `Domain` attribute against sibling-subdomain cookie tossing.
/// Use a trusted parent domain such as `app.com` to include subdomains. Do not copy
/// the incoming Host header into this attribute. `None` keeps the cookie host-only.
pub fn build_session_cookie(
    name: &str,
    value: &str,
    secure: bool,
    max_age_secs: Option<u64>,
    domain: Option<&str>,
) -> Result<String, &'static str> {
    if name.is_empty()
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
    {
        return Err("invalid cookie name");
    }
    if value.is_empty()
        || !value
            .bytes()
            .all(|b| (0x21..=0x7e).contains(&b) && !matches!(b, b';' | b',' | b'"' | b'\\'))
    {
        return Err("invalid cookie value");
    }
    let host_only = strip_prefix_ignore_ascii_case(name, "__Host-").is_some();
    if host_only && domain.is_some()
        || !secure
            && (host_only
                || strip_prefix_ignore_ascii_case(name, "__Secure-").is_some()
                || strip_prefix_ignore_ascii_case(name, "__Http-").is_some())
    {
        return Err("cookie prefix requirements violated");
    }
    let mut out = format!("{name}={value}; Path=/; HttpOnly; SameSite=Lax");
    if secure {
        out.push_str("; Secure");
    }
    if let Some(domain) = domain {
        let domain = domain.strip_prefix('.').unwrap_or(domain);
        if !dns_name(domain) {
            return Err("invalid cookie domain");
        }
        let mut lower_buf = [0u8; 253];
        let lower = &mut lower_buf[..domain.len()];
        for (dst, &src) in lower.iter_mut().zip(domain.as_bytes()) {
            *dst = src.to_ascii_lowercase();
        }
        let domain = core::str::from_utf8(lower).map_err(|_| "invalid cookie domain")?;
        if domain
            .rsplit('.')
            .next()
            .is_none_or(|tld| tld.bytes().all(|b| b.is_ascii_digit()))
            || psl::domain_str(domain).is_none()
        {
            return Err("invalid cookie domain");
        }
        out.push_str("; Domain=");
        out.push_str(domain);
    }
    if let Some(max_age) = max_age_secs {
        use core::fmt::Write as _;
        let _ = write!(out, "; Max-Age={max_age}");
    }
    Ok(out)
}

/// Validates a server-selected same-origin relative redirect target (`303 See Other`), rejecting
/// protocol-relative URLs (`//evil.com`), backslash tricks (`/\evil.com`), absolute schemes,
/// spaces, control characters (CRLF header injection), and non-ASCII bytes (`>= 0x80`).
pub fn validate_same_origin_redirect(location: &str) -> Result<&str, &'static str> {
    if !location.starts_with('/') {
        return Err("redirect target must start with '/'");
    }
    if location.starts_with("//") || location.starts_with("/\\") {
        return Err("redirect target must be same-origin relative");
    }
    if !location.bytes().all(|b| (0x21..=0x7e).contains(&b)) {
        return Err("redirect target must contain only visible ASCII URI characters");
    }
    Ok(location)
}
