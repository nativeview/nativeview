//! Commit one HTTP head before either transport sends the first byte.
use crate::{DocumentHead, FAST_PATH_HTTP_HEADERS, ResponseControl, SsrError, SsrPageOptions};
use http::{HeaderName, HeaderValue, Response};
use nativeview_reactive::{ScopeId, provide_context_in_scope, try_use_context};
use nativeview_view::ReactiveSurface;

/// Returns the active request's [`ResponseControl`] handle during SSR rendering, or `None`
/// outside an SSR render scope.
#[inline]
pub fn try_use_response_control() -> Option<ResponseControl> {
    try_use_context::<ResponseControl>()
}

impl SsrPageOptions {
    /// Install root attributes and structured metadata on both rendering paths.
    ///
    /// The script reads `nv-theme-mode`, `nv-skin` and `nv-brand` from local storage.
    /// Author CSS for `html.dark`, `html.light`, `[data-skin]` and `[data-brand]`.
    /// Match these values when initializing the client. Include other script hashes
    /// and origins required by your own boot plan in the page policy.
    ///
    /// ```
    /// use nativeview_ssr::{DocumentHead, SsrPageOptions, THEME_SCRIPT_CSP};
    /// use nativeview_backend_web::WebBackend;
    /// let head = DocumentHead::default()
    ///     .canonical("https://calendar.example/events")
    ///     .open_graph("title", "Events")
    ///     .twitter("card", "summary")
    ///     .theme_color("#112233", Some("(prefers-color-scheme: dark)"))
    ///     .html_data("skin", "ocean")?
    ///     .hydrate_theme(None)?;
    /// let policy = format!("script-src 'self' {THEME_SCRIPT_CSP}");
    /// let page = SsrPageOptions::new("Events", WebBackend::new)
    ///     .with_head(head)
    ///     .with_header(http::header::CONTENT_SECURITY_POLICY, policy.parse().unwrap())?;
    /// # Ok::<(), &'static str>(())
    /// ```
    pub fn with_head(mut self, head: DocumentHead) -> Self {
        self.generated = None;
        self.head = head;
        self
    }

    /// Set a default response field for this page.
    pub fn with_header(
        mut self,
        name: HeaderName,
        value: HeaderValue,
    ) -> Result<Self, &'static str> {
        self.response.set_header(name, value)?;
        Ok(self)
    }

    /// Append a default response field without overwriting earlier values (e.g. `Link`, `Vary`).
    pub fn with_append_header(
        mut self,
        name: HeaderName,
        value: HeaderValue,
    ) -> Result<Self, &'static str> {
        self.response.append_header(name, value)?;
        Ok(self)
    }

    /// Parse and set a default response header from strings, rejecting CRLF injection and
    /// reserved framing headers.
    pub fn with_header_str(mut self, name: &str, value: &str) -> Result<Self, &'static str> {
        self.response.set_header_str(name, value)?;
        Ok(self)
    }

    /// Parse and append a default response header from strings, rejecting CRLF injection and
    /// reserved framing headers.
    pub fn with_append_header_str(mut self, name: &str, value: &str) -> Result<Self, &'static str> {
        self.response.append_header_str(name, value)?;
        Ok(self)
    }

    /// Append one `Set-Cookie` field.
    pub fn with_cookie(mut self, value: HeaderValue) -> Result<Self, &'static str> {
        self.response.set_cookie(value)?;
        Ok(self)
    }

    /// Parse and append one `Set-Cookie` field from a string, rejecting CRLF injection.
    pub fn with_cookie_str(mut self, cookie: &str) -> Result<Self, &'static str> {
        self.response.append_cookie(cookie)?;
        Ok(self)
    }
    pub(crate) fn install_response(&self, surface: &ReactiveSurface) -> ResponseControl {
        let control = ResponseControl::new(self.response.clone());
        surface.in_root_scope(|| provide_context_in_scope(ScopeId::ROOT, control.clone()));
        control
    }

    pub(crate) fn commit_response(
        &self,
        control: &ResponseControl,
        streaming: bool,
    ) -> Result<Response<()>, SsrError> {
        let mut builder = Response::builder().status(self.status);
        let stream_headers = nativeview_backend_web::streaming_http_headers();
        let fields: &[(&str, &str)] = if streaming {
            &stream_headers
        } else {
            &FAST_PATH_HTTP_HEADERS
        };
        for &(name, value) in fields {
            builder = builder.header(name, value);
        }
        if let Some(link) = self
            .early_hints_link_header()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            builder = builder.header("Link", link);
        }
        let mut response = builder
            .body(())
            .map_err(|e| SsrError::Http(e.to_string()))?;
        control.finish().apply(&mut response);
        if !(200..600).contains(&response.status().as_u16()) {
            return Err(SsrError::Http("expected a final response status".into()));
        }
        if bodyless(response.status()) {
            response.headers_mut().remove(http::header::CONTENT_TYPE);
        }
        Ok(response)
    }
}

pub(crate) fn bodyless(status: http::StatusCode) -> bool {
    matches!(status.as_u16(), 204 | 205 | 304)
}
