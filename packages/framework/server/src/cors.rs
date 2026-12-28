//! Opt-in Cross-Origin Resource Sharing (`CorsPolicy`) for preflighted binary RPC endpoints.
//!
//! Security invariants:
//! - Disabled by default (`ServerConfig::cors == None`): browser calls remain strictly same-origin.
//! - Never emits `Access-Control-Allow-Origin: *`; every allowed origin is pre-canonicalized at
//!   startup and echoed explicitly, always paired with `Vary: Origin`.
//! - Applies ONLY to non-simple `POST /rpc/*` (`application/cbor`) and `OPTIONS` preflights —
//!   NEVER to `FormRoute` (`application/x-www-form-urlencoded`), which browsers send without
//!   triggering a CORS preflight.
//! - Always exposes `nv-error-kind` and `nv-invalidate` so cross-origin `FetchTransport` can
//!   classify domain errors and apply cache invalidations.

use crate::origin::Predicate;
use crate::prepared::AdmittedOrigin;
use bytes::Bytes;
use http::header::{
    ACCESS_CONTROL_ALLOW_CREDENTIALS, ACCESS_CONTROL_ALLOW_HEADERS, ACCESS_CONTROL_ALLOW_METHODS,
    ACCESS_CONTROL_ALLOW_ORIGIN, ACCESS_CONTROL_EXPOSE_HEADERS, ACCESS_CONTROL_MAX_AGE,
    ACCESS_CONTROL_REQUEST_METHOD, ORIGIN, VARY,
};
use http::request::Parts;
use http::{HeaderMap, HeaderName, HeaderValue, Method, Response, StatusCode};
use nativeview_rpc::{HEADER_ERROR_KIND, HEADER_INVALIDATE, RpcStatus};

use crate::cache::strip_cookie_for_auth;
use crate::csrf::{canonicalize_origin, origin_matches_canonical, single_header_str};
use crate::response::{PreflightError, protocol_error_response};

const HDR_SEC_FETCH_SITE: HeaderName = HeaderName::from_static("sec-fetch-site");

const EXPOSE_HEADERS_VALUE: &str = const_expose_headers();
const ALLOW_METHODS_VALUE: &str = "GET, POST, OPTIONS";
const ALLOW_HEADERS_VALUE: &str = "content-type, authorization";
const VARY_PREFLIGHT_VALUE: &str =
    "Origin, Access-Control-Request-Method, Access-Control-Request-Headers";

const fn const_expose_headers() -> &'static str {
    // Keep in sync with `nativeview_rpc::HEADER_ERROR_KIND` & `nativeview_rpc::HEADER_INVALIDATE`.
    assert!(HEADER_ERROR_KIND.len() == 13);
    assert!(HEADER_INVALIDATE.len() == 13);
    "nv-error-kind, nv-invalidate, etag"
}

/// Opt-in CORS policy for cross-origin browser RPC deployments (e.g. separate dev-server ports).
///
/// # Examples
///
/// ```rust
/// use nativeview_server::CorsPolicy;
///
/// let cors = CorsPolicy::allow_origins(["http://localhost:8080/"])
///     .allow_credentials(true)
///     .max_age_secs(300);
/// assert_eq!(cors.allowed_origins(), &["http://localhost:8080"]);
/// ```
#[derive(Debug, Clone)]
pub struct CorsPolicy {
    allowed_origins: Vec<String>,
    predicate: Option<Predicate>,
    allowed_header_values: Vec<HeaderValue>,
    allow_credentials: bool,
    max_age_secs: u32,
    max_age_header: HeaderValue,
}

impl CorsPolicy {
    /// Creates a CORS policy trusting only the listed canonical origins (e.g.
    /// `"http://localhost:8080"`). Panics on malformed or empty origin lists.
    pub fn allow_origins<I, S>(origins: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Self::try_allow_origins(origins).expect("invalid CorsPolicy origin")
    }

    /// Fallible version of [`Self::allow_origins`], normalizing each origin and pre-validating
    /// its [`HeaderValue`] at startup for zero per-response allocation.
    pub fn try_allow_origins<I, S>(origins: I) -> Result<Self, &'static str>
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let mut allowed_origins = Vec::new();
        let mut allowed_header_values = Vec::new();
        for raw in origins {
            let raw_s = raw.into();
            let canonical = canonicalize_origin(&raw_s)?;
            if !allowed_origins
                .iter()
                .any(|existing| existing == &canonical)
            {
                let hdr = HeaderValue::from_str(&canonical)
                    .map_err(|_| "canonical CORS origin is not a valid HTTP header value")?;
                allowed_origins.push(canonical);
                allowed_header_values.push(hdr);
            }
        }
        if allowed_origins.is_empty() {
            return Err("CorsPolicy::allow_origins requires at least one origin");
        }
        Ok(Self::new(allowed_origins, allowed_header_values, None))
    }

    /// Check the canonical origin against a tenant-specific predicate on every request.
    /// Both OPTIONS and the actual RPC go through this decision. An error in the
    /// tenant lookup should return false. Use trusted extensions for tenant identity.
    ///
    /// ```
    /// use nativeview_server::CorsPolicy;
    /// struct TenantOrigin(String);
    /// let policy = CorsPolicy::dynamic(|origin, parts| Box::pin(async move {
    ///     parts.extensions.get::<TenantOrigin>().is_some_and(|tenant| tenant.0 == origin)
    /// }));
    /// ```
    pub fn dynamic(
        predicate: impl for<'a> Fn(&'a str, &'a Parts) -> nativeview_rpc::BoxFuture<'a, bool>
        + Send
        + Sync
        + 'static,
    ) -> Self {
        Self::new(
            Vec::new(),
            Vec::new(),
            Some(Predicate(std::sync::Arc::new(predicate))),
        )
    }

    /// Attaches a dynamic per-request origin predicate alongside any static allowlist.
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

    fn new(
        allowed_origins: Vec<String>,
        allowed_header_values: Vec<HeaderValue>,
        predicate: Option<Predicate>,
    ) -> Self {
        Self {
            predicate,
            allowed_origins,
            allowed_header_values,
            allow_credentials: true,
            max_age_secs: 600,
            max_age_header: HeaderValue::from_static("600"),
        }
    }

    /// Controls `Access-Control-Allow-Credentials: true` (default: `true`).
    #[inline]
    pub fn allow_credentials(mut self, allow: bool) -> Self {
        self.allow_credentials = allow;
        self
    }

    /// Returns whether `Access-Control-Allow-Credentials: true` is enabled.
    #[inline]
    pub fn allows_credentials(&self) -> bool {
        self.allow_credentials
    }

    /// Controls `Access-Control-Max-Age` in seconds (default: `600`).
    #[inline]
    pub fn max_age_secs(mut self, secs: u32) -> Self {
        self.max_age_secs = secs;
        self.max_age_header = HeaderValue::from_str(&secs.to_string())
            .unwrap_or_else(|_| HeaderValue::from_static("600"));
        self
    }

    /// Returns the pre-canonicalized origins allowed by this CORS policy.
    #[inline]
    pub fn allowed_origins(&self) -> &[String] {
        &self.allowed_origins
    }

    /// Checks whether `headers` carries a single valid `Origin` matching an entry in this policy.
    /// Returns `Err` on duplicate or non-UTF-8 `Origin` headers.
    pub(crate) fn match_origin(&self, headers: &HeaderMap) -> Result<Option<usize>, &'static str> {
        let Some(origin_val) = single_header_str(headers, ORIGIN)? else {
            return Ok(None);
        };
        let trimmed = origin_val.trim();
        if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("null") {
            return Ok(None);
        }
        Ok(self
            .allowed_origins
            .iter()
            .position(|allowed| origin_matches_canonical(allowed, trimmed)))
    }

    pub(crate) async fn admit(
        &self,
        parts: &Parts,
    ) -> Result<Option<AdmittedOrigin>, &'static str> {
        if let Some(idx) = self.match_origin(&parts.headers)? {
            return Ok(Some(AdmittedOrigin::Static(idx)));
        }
        if let Some(predicate) = &self.predicate {
            let Some(raw) = single_header_str(&parts.headers, ORIGIN)? else {
                return Ok(None);
            };
            return predicate
                .admit(raw, parts)
                .await
                .map(|s| {
                    HeaderValue::from_maybe_shared(Bytes::from(s))
                        .map(AdmittedOrigin::Dynamic)
                        .map_err(|_| "invalid Origin")
                })
                .transpose();
        }
        Ok(None)
    }

    fn value<'a>(&'a self, origin: &'a AdmittedOrigin) -> Option<&'a HeaderValue> {
        match origin {
            AdmittedOrigin::Static(idx) => self.allowed_header_values.get(*idx),
            AdmittedOrigin::Dynamic(value) => Some(value),
        }
    }

    pub(crate) async fn check_preflight(
        &self,
        parts: &Parts,
    ) -> Result<AdmittedOrigin, &'static str> {
        let origin = self
            .admit(parts)
            .await?
            .ok_or("CORS preflight Origin is not allowed")?;
        let headers = &parts.headers;
        let req_method = single_header_str(headers, ACCESS_CONTROL_REQUEST_METHOD)?
            .ok_or("CORS preflight requires Access-Control-Request-Method")?;
        let trimmed = req_method.trim();
        if !(trimmed.eq_ignore_ascii_case(Method::POST.as_str())
            || trimmed.eq_ignore_ascii_case(Method::GET.as_str()))
        {
            return Err("CORS preflight only permits GET and POST");
        }
        Ok(origin)
    }

    /// Builds a `204 No Content` CORS preflight response for a validated origin.
    pub(crate) fn preflight_response(&self, origin: AdmittedOrigin) -> Response<Bytes> {
        let Some(origin_hdr) = self.value(&origin) else {
            return protocol_error_response(RpcStatus::Internal, "invalid CORS origin index");
        };
        let mut resp = Response::builder()
            .status(StatusCode::NO_CONTENT)
            .header(ACCESS_CONTROL_ALLOW_ORIGIN, origin_hdr.clone())
            .header(ACCESS_CONTROL_ALLOW_METHODS, ALLOW_METHODS_VALUE)
            .header(ACCESS_CONTROL_ALLOW_HEADERS, ALLOW_HEADERS_VALUE)
            .header(ACCESS_CONTROL_EXPOSE_HEADERS, EXPOSE_HEADERS_VALUE)
            .header(ACCESS_CONTROL_MAX_AGE, self.max_age_header.clone())
            .header(VARY, VARY_PREFLIGHT_VALUE)
            .body(Bytes::new())
            .expect("static CORS preflight headers build cleanly");
        if self.allow_credentials {
            resp.headers_mut().insert(
                ACCESS_CONTROL_ALLOW_CREDENTIALS,
                HeaderValue::from_static("true"),
            );
        }
        resp
    }

    /// Attaches CORS response headers for an already-validated origin with zero string
    /// allocation.
    pub(crate) fn apply_origin_headers(&self, origin: AdmittedOrigin, resp: &mut Response<Bytes>) {
        let Some(origin_hdr) = self.value(&origin) else {
            return;
        };
        let headers = resp.headers_mut();
        headers.insert(ACCESS_CONTROL_ALLOW_ORIGIN, origin_hdr.clone());
        headers.insert(
            ACCESS_CONTROL_EXPOSE_HEADERS,
            HeaderValue::from_static(EXPOSE_HEADERS_VALUE),
        );
        if self.allow_credentials {
            headers.insert(
                ACCESS_CONTROL_ALLOW_CREDENTIALS,
                HeaderValue::from_static("true"),
            );
        }
        append_vary_origin(headers);
    }

    /// Validates non-simple binary RPC headers for an admitted origin,
    /// stripping `Cookie` when Bearer auth is present, `allow_credentials(false)`, or
    /// `CsrfPolicy::bearer_only()`.
    pub(crate) fn check_rpc_headers(
        &self,
        headers: &mut HeaderMap,
        expected_content_type: &str,
        csrf_allows_cookies: bool,
    ) -> Result<(), PreflightError> {
        crate::CsrfPolicy::check_media_type(headers, expected_content_type)
            .map_err(|rej| PreflightError::protocol(rej.status, rej.reason))?;
        self.check_auth_and_fetch_metadata(headers, csrf_allows_cookies)
    }

    /// Validates `GET` query RPC headers for an admitted origin (no
    /// `Content-Type` requirement since `GET` carries no body), stripping `Cookie` when Bearer
    /// auth is present, `allow_credentials(false)`, or `CsrfPolicy::bearer_only()`.
    pub(crate) fn check_get_rpc_headers(
        &self,
        headers: &mut HeaderMap,
        csrf_allows_cookies: bool,
    ) -> Result<(), PreflightError> {
        self.check_auth_and_fetch_metadata(headers, csrf_allows_cookies)
    }

    fn check_auth_and_fetch_metadata(
        &self,
        headers: &mut HeaderMap,
        csrf_allows_cookies: bool,
    ) -> Result<(), PreflightError> {
        let _ = single_header_str(headers, &HDR_SEC_FETCH_SITE).map_err(|_| {
            PreflightError::protocol(
                RpcStatus::PermissionDenied,
                "duplicate or invalid Sec-Fetch-Site header",
            )
        })?;
        strip_cookie_for_auth(headers, self.allow_credentials && csrf_allows_cookies)?;
        Ok(())
    }

    /// Attaches CORS response headers if `req_headers` contains a single allowed `Origin`.
    pub(crate) fn apply_if_allowed(&self, req_headers: &HeaderMap, resp: &mut Response<Bytes>) {
        if let Ok(Some(idx)) = self.match_origin(req_headers) {
            self.apply_origin_headers(AdmittedOrigin::Static(idx), resp);
        }
    }
}

pub(crate) fn append_vary_origin(headers: &mut HeaderMap) {
    let already_has_origin = headers.get_all(VARY).iter().any(|val| {
        val.to_str().is_ok_and(|s| {
            s.split(',')
                .any(|part| part.trim().eq_ignore_ascii_case("origin"))
        })
    });
    if !already_has_origin {
        headers.append(VARY, HeaderValue::from_static("Origin"));
    }
}
