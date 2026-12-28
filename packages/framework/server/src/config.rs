//! Server configuration (`ServerConfig`), validated progressive form routes (`FormRoute`),
//! and path prefix normalization helpers.

use core::fmt;
use std::sync::Arc;

use nativeview_rpc::{Action, DEFAULT_MAX_FORM_FIELDS, DEFAULT_RPC_PREFIX, Procedure, Tag64};

use crate::cors::CorsPolicy;
use crate::csrf::validate_same_origin_redirect;

/// Callback fired after any HTTP, Form, or `DirectTransport` [`Action`] commits with non-empty
/// invalidations: receives `(explicit_tags, invalidate_all)`.
pub type InvalidationHook = Arc<dyn Fn(&[Tag64], bool) + Send + Sync>;

/// Optional egress sanitizer rewriting protocol/codec error messages before JSON serialization.
pub type ErrorSanitizer = Arc<dyn Fn(nativeview_rpc::RpcStatus, &str) -> String + Send + Sync>;

/// Server-configured progressive HTML `<form method="post">` route bound to a registered
/// [`Action`] procedure and a validated same-origin `303 See Other` redirect target.
///
/// Fields are sealed behind [`FormRoute::new`] so unnormalized paths, non-action procedures, or
/// open-redirect targets cannot be constructed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormRoute {
    path: String,
    proc_name: &'static str,
    success_redirect: String,
}

impl FormRoute {
    /// Creates a validated [`FormRoute`], panicking immediately if `path` or `success_redirect`
    /// is invalid.
    pub fn new<P: Procedure<Effect = Action>>(
        path: impl Into<String>,
        success_redirect: impl Into<String>,
    ) -> Self {
        let path = normalize_exact_path(&path.into());
        assert!(!path.is_empty(), "form route path must not be empty");
        let redirect = success_redirect.into();
        let redirect_check = validate_same_origin_redirect(&redirect);
        assert!(
            redirect_check.is_ok(),
            "invalid FormRoute success_redirect `{redirect}`: {}",
            redirect_check.err().unwrap_or("")
        );
        Self {
            path,
            proc_name: P::NAME,
            success_redirect: redirect,
        }
    }

    /// Returns the normalized exact HTTP path served by this form route.
    #[inline]
    pub fn path(&self) -> &str {
        &self.path
    }

    /// Returns the stable `Procedure::NAME` bound to this form route.
    #[inline]
    pub fn proc_name(&self) -> &'static str {
        self.proc_name
    }

    /// Returns the validated same-origin redirect path emitted on `303 See Other`.
    #[inline]
    pub fn success_redirect(&self) -> &str {
        &self.success_redirect
    }
}

/// Configuration for [`crate::Server`].
#[derive(Clone)]
pub struct ServerConfig {
    /// Raw HTTP routes, middleware and telemetry.
    pub http: crate::HttpRouter,
    /// URL path prefix for RPC procedures (default: `"/rpc"`).
    pub rpc_prefix: String,
    /// Hard maximum incoming request body size in bytes (default: `1 MiB`).
    pub max_body_bytes: usize,
    /// Hard maximum form field pairs accepted in `application/x-www-form-urlencoded` bodies
    /// (default: `1024`).
    pub max_form_fields: usize,
    /// Optional server-owned progressive HTML form routes dispatched automatically by
    /// [`crate::Server::handle_request`] and [`crate::Server::preflight_request`].
    pub form_routes: Vec<FormRoute>,
    /// Optional opt-in CORS policy for preflighted cross-origin binary RPC endpoints
    /// (`POST /rpc/*` + `OPTIONS`). Disabled (`None`) by default.
    pub cors: Option<CorsPolicy>,
    /// Optional callback invoked when an HTTP, Form, or `DirectTransport` [`Action`] commits with
    /// invalidated cache tags (used by server-push bridges such as `nativeview-rpc-wire`).
    pub invalidation_hook: Option<InvalidationHook>,
    /// Optional egress hook rewriting protocol/codec error messages (`BadInput`, `EncodeFailure`,
    /// preflight/internal protocol errors) before JSON serialization.
    pub error_sanitizer: Option<ErrorSanitizer>,
}

impl fmt::Debug for ServerConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ServerConfig")
            .field("rpc_prefix", &self.rpc_prefix)
            .field("max_body_bytes", &self.max_body_bytes)
            .field("max_form_fields", &self.max_form_fields)
            .field("form_routes", &self.form_routes)
            .field("cors", &self.cors)
            .field("has_invalidation_hook", &self.invalidation_hook.is_some())
            .field("has_error_sanitizer", &self.error_sanitizer.is_some())
            .finish()
    }
}

impl ServerConfig {
    /// Appends a validated server-owned HTML `<form method="post">` route for action `P`.
    pub fn with_form_route<P: Procedure<Effect = Action>>(
        mut self,
        path: impl Into<String>,
        success_redirect: impl Into<String>,
    ) -> Self {
        self.form_routes
            .push(FormRoute::new::<P>(path, success_redirect));
        self
    }

    /// Enables opt-in CORS preflight and `Access-Control-*` headers for binary RPC routes.
    pub fn with_cors(mut self, cors: CorsPolicy) -> Self {
        self.cors = Some(cors);
        self
    }

    /// Installs a hook notified whenever an HTTP, Form, or `DirectTransport` [`Action`] commits
    /// cache invalidations.
    pub fn with_invalidation_hook(mut self, hook: InvalidationHook) -> Self {
        self.invalidation_hook = Some(hook);
        self
    }

    /// Installs an egress sanitizer rewriting protocol/codec error messages before JSON
    /// serialization.
    pub fn with_error_sanitizer(
        mut self,
        sanitizer: impl Fn(nativeview_rpc::RpcStatus, &str) -> String + Send + Sync + 'static,
    ) -> Self {
        self.error_sanitizer = Some(Arc::new(sanitizer));
        self
    }
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            http: Default::default(),
            rpc_prefix: DEFAULT_RPC_PREFIX.to_owned(),
            max_body_bytes: 1024 * 1024,
            max_form_fields: DEFAULT_MAX_FORM_FIELDS,
            form_routes: Vec::new(),
            cors: None,
            invalidation_hook: None,
            error_sanitizer: None,
        }
    }
}

pub(crate) fn normalize_prefix(raw: &str) -> String {
    let trimmed = raw.trim().trim_matches('/');
    if trimmed.is_empty() {
        String::new()
    } else {
        format!("/{trimmed}")
    }
}

pub(crate) fn normalize_exact_path(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let clean = trimmed.trim_end_matches('/');
    if clean.is_empty() {
        "/".to_owned()
    } else if clean.starts_with('/') {
        clean.to_owned()
    } else {
        format!("/{clean}")
    }
}

pub(crate) fn strip_rpc_prefix<'a>(path: &'a str, clean_prefix: &str) -> Option<&'a str> {
    let rest = if clean_prefix.is_empty() {
        path.strip_prefix('/')?
    } else {
        let after = path.strip_prefix(clean_prefix)?;
        after.strip_prefix('/')?
    };
    if rest.is_empty() { None } else { Some(rest) }
}
