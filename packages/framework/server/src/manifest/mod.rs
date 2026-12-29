//! Dynamic multi-tenant per-host `manifest.webmanifest` builder, RFC 8259 strict JSON encoder,
//! `Host` header validator, `ETag`/`If-None-Match` 304 handling, and [`HttpRouter`] mount helper.

use std::fmt::Write as _;
use std::net::{Ipv4Addr, Ipv6Addr};

use bytes::Bytes;
use http::header::{CACHE_CONTROL, CONTENT_TYPE, ETAG, HOST, IF_NONE_MATCH, VARY};
use http::request::Parts;
use http::{HeaderMap, HeaderValue, Method, Request, Response, StatusCode};
use nativeview_rpc::{format_etag_xxh64, if_none_match_matches as rpc_if_none_match_matches};

use crate::csrf::single_header_str;
use crate::origin::dns_name;
use crate::routes::HttpRouter;

/// Canonical MIME type for W3C Web App Manifest documents.
pub const WEB_MANIFEST_CONTENT_TYPE: &str = "application/manifest+json; charset=utf-8";

/// Default safe `Cache-Control` header for dynamic per-host `manifest.webmanifest` responses.
pub const DEFAULT_MANIFEST_CACHE_CONTROL: &str = "public, max-age=300, must-revalidate";

/// Single icon entry inside a [`WebManifest`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebManifestIcon {
    /// Icon URL or relative path (e.g. `"/icons/maskable-512.png"`).
    pub src: String,
    /// Optional space-separated dimensions (e.g. `"512x512"` or `"any"`).
    pub sizes: Option<String>,
    /// Optional MIME type (e.g. `"image/png"`).
    pub mime_type: Option<String>,
    /// Optional W3C `purpose` (e.g. `"maskable"`, `"any"`, `"any maskable"`).
    pub purpose: Option<String>,
}

impl WebManifestIcon {
    /// Creates a new icon entry with `src`.
    #[must_use]
    pub fn new(src: impl Into<String>) -> Self {
        Self {
            src: src.into(),
            sizes: None,
            mime_type: None,
            purpose: None,
        }
    }

    /// Sets the `sizes` attribute (e.g. `"192x192"`).
    #[must_use]
    pub fn with_sizes(mut self, sizes: impl Into<String>) -> Self {
        self.sizes = Some(sizes.into());
        self
    }

    /// Sets the `type` MIME attribute (e.g. `"image/png"`).
    #[must_use]
    pub fn with_mime_type(mut self, mime_type: impl Into<String>) -> Self {
        self.mime_type = Some(mime_type.into());
        self
    }

    /// Sets the `purpose` attribute (e.g. `"maskable"`).
    #[must_use]
    pub fn with_purpose(mut self, purpose: impl Into<String>) -> Self {
        self.purpose = Some(purpose.into());
        self
    }
}

/// W3C Web App Manifest document emitted dynamically per validated tenant `Host`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebManifest {
    /// Full human-readable application name.
    pub name: String,
    /// Optional short display name (defaults to `name` when `None`).
    pub short_name: Option<String>,
    /// Optional W3C Web App Manifest `id`.
    pub id: Option<String>,
    /// Optional application description.
    pub description: Option<String>,
    /// Start URL (default `"/"`).
    pub start_url: String,
    /// Optional navigation scope (e.g. `"/"`).
    pub scope: Option<String>,
    /// Display mode (`"standalone"` default, `"fullscreen"`, `"minimal-ui"`, or `"browser"`).
    pub display: String,
    /// Optional theme color (e.g. `"#0F172A"`).
    pub theme_color: Option<String>,
    /// Optional background color (e.g. `"#0F172A"`).
    pub background_color: Option<String>,
    /// Application icons.
    pub icons: Vec<WebManifestIcon>,
}

impl WebManifest {
    /// Creates a new manifest with `name`, `start_url = "/"`, and `display = "standalone"`.
    #[must_use]
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            short_name: None,
            id: None,
            description: None,
            start_url: "/".to_owned(),
            scope: None,
            display: "standalone".to_owned(),
            theme_color: None,
            background_color: None,
            icons: Vec::new(),
        }
    }

    /// Sets `short_name`.
    #[must_use]
    pub fn with_short_name(mut self, short_name: impl Into<String>) -> Self {
        self.short_name = Some(short_name.into());
        self
    }

    /// Sets `id`.
    #[must_use]
    pub fn with_id(mut self, id: impl Into<String>) -> Self {
        self.id = Some(id.into());
        self
    }

    /// Sets `description`.
    #[must_use]
    pub fn with_description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// Sets `start_url`.
    #[must_use]
    pub fn with_start_url(mut self, start_url: impl Into<String>) -> Self {
        self.start_url = start_url.into();
        self
    }

    /// Sets `scope`.
    #[must_use]
    pub fn with_scope(mut self, scope: impl Into<String>) -> Self {
        self.scope = Some(scope.into());
        self
    }

    /// Sets `display`.
    #[must_use]
    pub fn with_display(mut self, display: impl Into<String>) -> Self {
        self.display = display.into();
        self
    }

    /// Sets `theme_color`.
    #[must_use]
    pub fn with_theme_color(mut self, color: impl Into<String>) -> Self {
        self.theme_color = Some(color.into());
        self
    }

    /// Sets `background_color`.
    #[must_use]
    pub fn with_background_color(mut self, color: impl Into<String>) -> Self {
        self.background_color = Some(color.into());
        self
    }

    /// Appends one [`WebManifestIcon`].
    #[must_use]
    pub fn with_icon(mut self, icon: WebManifestIcon) -> Self {
        self.icons.push(icon);
        self
    }

    /// Serializes this manifest into strictly RFC 8259-escaped JSON UTF-8 bytes with trailing newline.
    #[must_use]
    pub fn to_json_bytes(&self) -> Bytes {
        let mut out = String::with_capacity(256);
        out.push('{');
        let mut first = true;
        let mut push_str_field = |out: &mut String, key: &str, val: &str| {
            if !first {
                out.push(',');
            }
            first = false;
            push_json_string(out, key);
            out.push(':');
            push_json_string(out, val);
        };

        if let Some(ref id) = self.id {
            push_str_field(&mut out, "id", id);
        }
        push_str_field(&mut out, "name", &self.name);
        push_str_field(
            &mut out,
            "short_name",
            self.short_name.as_deref().unwrap_or(&self.name),
        );
        if let Some(ref desc) = self.description {
            push_str_field(&mut out, "description", desc);
        }
        push_str_field(&mut out, "display", &self.display);
        push_str_field(&mut out, "start_url", &self.start_url);
        if let Some(ref scope) = self.scope {
            push_str_field(&mut out, "scope", scope);
        }
        if let Some(ref bg) = self.background_color {
            push_str_field(&mut out, "background_color", bg);
        }
        if let Some(ref theme) = self.theme_color {
            push_str_field(&mut out, "theme_color", theme);
        }
        if !self.icons.is_empty() {
            if !first {
                out.push(',');
            }
            out.push_str("\"icons\":[");
            for (idx, icon) in self.icons.iter().enumerate() {
                if idx > 0 {
                    out.push(',');
                }
                out.push('{');
                push_json_string(&mut out, "src");
                out.push(':');
                push_json_string(&mut out, &icon.src);
                if let Some(ref sizes) = icon.sizes {
                    out.push(',');
                    push_json_string(&mut out, "sizes");
                    out.push(':');
                    push_json_string(&mut out, sizes);
                }
                if let Some(ref mime) = icon.mime_type {
                    out.push(',');
                    push_json_string(&mut out, "type");
                    out.push(':');
                    push_json_string(&mut out, mime);
                }
                if let Some(ref purpose) = icon.purpose {
                    out.push(',');
                    push_json_string(&mut out, "purpose");
                    out.push(':');
                    push_json_string(&mut out, purpose);
                }
                out.push('}');
            }
            out.push(']');
        }
        out.push_str("}\n");
        Bytes::from(out)
    }
}

/// Strictly escapes a Rust `&str` as an RFC 8259 JSON string literal, additionally escaping
/// `<`, `>`, `&`, `U+2028`, and `U+2029` so the output is safe in every web context.
fn push_json_string(out: &mut String, s: &str) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\x08' => out.push_str("\\b"),
            '\x0C' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '<' => out.push_str("\\u003c"),
            '>' => out.push_str("\\u003e"),
            '&' => out.push_str("\\u0026"),
            '\u{2028}' => out.push_str("\\u2028"),
            '\u{2029}' => out.push_str("\\u2029"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

/// Validates and canonicalizes a single HTTP `Host` header value (lowercase host + optional
/// validated `:port`), rejecting duplicate `Host` headers, whitespace, control characters,
/// userinfo (`@`), path separators, leading-zero ports/IPv4 octets, and invalid IPv6 literals.
#[must_use]
pub fn validated_request_host(headers: &HeaderMap) -> Option<String> {
    let raw = single_header_str(headers, HOST).ok()??;
    validate_host_str(raw)
}

/// Validates a raw HTTP `Host` authority string (`host`, `host:port`, or `[ipv6]:port`).
#[must_use]
pub fn validate_host_str(raw: &str) -> Option<String> {
    if raw.bytes().any(|b| b < 0x20 || b == 0x7F) {
        return None;
    }
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.len() > 260
        || trimmed.bytes().any(|b| b <= 0x20 || b == 0x7F)
        || trimmed.contains(['@', '/', '\\', '?', '#'])
    {
        return None;
    }

    if let Some(rest) = trimmed.strip_prefix('[') {
        let (addr, after) = rest.split_once(']')?;
        let parsed: Ipv6Addr = addr.parse().ok()?;
        let port = match after {
            "" => None,
            s => {
                let p = s.strip_prefix(':')?;
                validate_port(p)?;
                Some(p)
            }
        };
        return Some(match port {
            Some(p) => format!("[{parsed}]:{p}"),
            None => format!("[{parsed}]"),
        });
    }

    let (host, port) = match trimmed.rsplit_once(':') {
        Some((h, p)) => {
            if h.contains(':') {
                return None;
            }
            validate_port(p)?;
            (h, Some(p))
        }
        None => (trimmed, None),
    };

    let is_numeric_tld = host
        .rsplit('.')
        .next()
        .is_some_and(|tld| !tld.is_empty() && tld.bytes().all(|b| b.is_ascii_digit()));
    let valid_host = host.eq_ignore_ascii_case("localhost")
        || host.parse::<Ipv4Addr>().is_ok()
        || (!is_numeric_tld && dns_name(host));
    if !valid_host {
        return None;
    }
    let mut lower = String::with_capacity(host.len());
    for b in host.bytes() {
        lower.push(b.to_ascii_lowercase() as char);
    }
    Some(match port {
        Some(p) => format!("{lower}:{p}"),
        None => lower,
    })
}

fn validate_port(p: &str) -> Option<u16> {
    if p.is_empty() || p.starts_with('0') || !p.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    p.parse::<u16>().ok().filter(|&v| v > 0)
}

/// Returns `true` when any `If-None-Match` header matches `strong_etag` via the shared
/// `nativeview_rpc::if_none_match_matches` RFC 9110 evaluator.
#[must_use]
pub(crate) fn header_if_none_match_matches(headers: &HeaderMap, strong_etag: &str) -> bool {
    headers
        .get_all(IF_NONE_MATCH)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .any(|raw| rpc_if_none_match_matches(raw, strong_etag))
}

fn safe_cache_control(raw: Option<&str>) -> HeaderValue {
    if let Some(cc) = raw
        && !cc.trim().is_empty()
        && !cc.bytes().any(|b| b < 0x20 || b == 0x7F)
        && let Ok(hv) = HeaderValue::from_str(cc.trim())
    {
        return hv;
    }
    HeaderValue::from_static(DEFAULT_MANIFEST_CACHE_CONTROL)
}

/// Builds an HTTP 200 `manifest.webmanifest` response with `Content-Type: application/manifest+json; charset=utf-8`,
/// `Vary: Host`, strong `ETag` (`xxh64` via `nativeview_rpc::format_etag_xxh64`), and safe `Cache-Control`.
#[must_use]
pub fn manifest_response(manifest: &WebManifest, cache_control: Option<&str>) -> Response<Bytes> {
    let body = manifest.to_json_bytes();
    let etag = format_etag_xxh64(&body);
    let mut resp = Response::new(body);
    *resp.status_mut() = StatusCode::OK;
    let hdrs = resp.headers_mut();
    hdrs.insert(CONTENT_TYPE, HeaderValue::from_static(WEB_MANIFEST_CONTENT_TYPE));
    hdrs.insert(VARY, HeaderValue::from_static("Host"));
    hdrs.insert(CACHE_CONTROL, safe_cache_control(cache_control));
    if let Ok(val) = HeaderValue::from_str(&etag) {
        hdrs.insert(ETAG, val);
    }
    resp
}

/// Like [`manifest_response`], honoring `If-None-Match` to return `304 Not Modified` with
/// `Vary: Host`, `ETag`, and `Cache-Control`.
#[must_use]
pub fn manifest_response_for_request(
    headers: &HeaderMap,
    manifest: &WebManifest,
    cache_control: Option<&str>,
) -> Response<Bytes> {
    let body = manifest.to_json_bytes();
    let etag = format_etag_xxh64(&body);
    let is_304 = header_if_none_match_matches(headers, &etag);
    let mut resp = Response::new(if is_304 { Bytes::new() } else { body });
    *resp.status_mut() = if is_304 {
        StatusCode::NOT_MODIFIED
    } else {
        StatusCode::OK
    };
    let hdrs = resp.headers_mut();
    if !is_304 {
        hdrs.insert(CONTENT_TYPE, HeaderValue::from_static(WEB_MANIFEST_CONTENT_TYPE));
    }
    hdrs.insert(VARY, HeaderValue::from_static("Host"));
    hdrs.insert(CACHE_CONTROL, safe_cache_control(cache_control));
    if let Ok(val) = HeaderValue::from_str(&etag) {
        hdrs.insert(ETAG, val);
    }
    resp
}

/// Handles a single dynamic per-host `manifest.webmanifest` HTTP request using borrowed
/// [`http::request::Parts`] (zero `HeaderMap` cloning, preserving all `req.extensions()`):
/// - Missing or malformed `Host` -> `400 Bad Request` (`Vary: Host`, `Cache-Control: no-store`).
/// - Unknown tenant (`resolver` returns `None`) -> `404 Not Found` (`Vary: Host`, `Cache-Control: no-store`).
/// - Resolved tenant -> `200 OK` (or `304 Not Modified`) with `application/manifest+json; charset=utf-8`
///   and `Vary: Host`.
pub fn serve_dynamic_manifest(
    parts: &Parts,
    cache_control: Option<&str>,
    resolver: impl FnOnce(&str, &Parts) -> Option<WebManifest>,
) -> Response<Bytes> {
    let Some(host) = validated_request_host(&parts.headers) else {
        let mut resp = Response::new(Bytes::new());
        *resp.status_mut() = StatusCode::BAD_REQUEST;
        resp.headers_mut().insert(VARY, HeaderValue::from_static("Host"));
        resp.headers_mut()
            .insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
        return resp;
    };
    let Some(manifest) = resolver(&host, parts) else {
        let mut resp = Response::new(Bytes::new());
        *resp.status_mut() = StatusCode::NOT_FOUND;
        resp.headers_mut().insert(VARY, HeaderValue::from_static("Host"));
        resp.headers_mut()
            .insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
        return resp;
    };
    manifest_response_for_request(&parts.headers, &manifest, cache_control)
}

impl HttpRouter {
    /// Mounts a dynamic per-host `GET /manifest.webmanifest` route keyed by the validated
    /// request `Host` header, preserving all `req.extensions()`.
    pub fn manifest_route(
        self,
        resolver: impl Fn(&str, &Parts) -> Option<WebManifest> + Send + Sync + 'static,
    ) -> Self {
        self.manifest_route_at("/manifest.webmanifest", None, resolver)
    }

    /// Mounts a dynamic per-host `manifest.webmanifest` route at a custom `path` with optional
    /// `Cache-Control` override, preserving all `req.extensions()`.
    pub fn manifest_route_at(
        self,
        path: impl Into<String>,
        cache_control: Option<String>,
        resolver: impl Fn(&str, &Parts) -> Option<WebManifest> + Send + Sync + 'static,
    ) -> Self {
        let resolver = std::sync::Arc::new(resolver);
        self.route(Method::GET, path, move |req: Request<Bytes>| {
            let resolver = std::sync::Arc::clone(&resolver);
            let cc = cache_control.clone();
            async move {
                let (parts, _body) = req.into_parts();
                serve_dynamic_manifest(&parts, cc.as_deref(), |h, p| resolver(h, p))
            }
        })
    }
}

#[cfg(test)]
mod tests;
