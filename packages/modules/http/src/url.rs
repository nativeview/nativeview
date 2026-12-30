//! Strict HTTP/HTTPS URL parsing, redirect resolution, origin comparison, and header validation.

use nativeview_abi::{starts_with_ignore_ascii_case, strip_prefix_ignore_ascii_case};

use crate::error::HttpError;

/// Parsed HTTP or HTTPS URL components used for DNS resolution, `Host` header, TLS SNI, and
/// same-origin redirect checks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedUrl {
    /// `true` for `https://`, `false` for `http://`.
    pub is_https: bool,
    /// Hostname or unbracketed IP literal (used for DNS resolution and TLS SNI).
    pub host: String,
    /// Resolved TCP port (`443` or `80` by default).
    pub port: u16,
    /// Canonical `Host` header value (brackets IPv6 literals; omits default port).
    pub host_header: String,
    /// Request target path and optional query string (always begins with `'/'`).
    pub path_and_query: String,
}

impl ParsedUrl {
    /// Returns `true` iff `self` and `other` share scheme, ASCII-lowercased host, and port.
    #[must_use]
    pub fn same_origin(&self, other: &Self) -> bool {
        self.is_https == other.is_https
            && self.port == other.port
            && self.host.eq_ignore_ascii_case(&other.host)
    }

    /// Reconstructs the canonical URL string without any `#fragment`.
    #[must_use]
    pub fn to_url_string(&self) -> String {
        let scheme = if self.is_https { "https" } else { "http" };
        format!("{scheme}://{}{}", self.host_header, self.path_and_query)
    }
}

/// Owned lower-case form of a host or header name that serves as a key.
#[cfg(not(target_arch = "wasm32"))]
#[expect(
    clippy::disallowed_methods,
    reason = "keys are stored, so they have to be owned"
)]
pub(crate) fn lowercase_key(text: &str) -> String {
    text.to_ascii_lowercase()
}

/// Parses and validates an `http://` or `https://` URL within `max_url_bytes`.
pub fn parse_url(raw: &str, max_url_bytes: usize) -> Result<ParsedUrl, HttpError> {
    let url = raw.trim_matches(' ');
    if url.is_empty() {
        return Err(HttpError::InvalidUrl("URL must not be empty".into()));
    }
    if url.len() > max_url_bytes {
        return Err(HttpError::InvalidUrl(format!(
            "URL length ({}) exceeds limit ({max_url_bytes})",
            url.len()
        )));
    }
    if url.bytes().any(|b| b <= 0x1F || b == 0x7F) {
        return Err(HttpError::InvalidUrl(
            "URL contains ASCII control characters".into(),
        ));
    }
    let (is_https, rest) = if let Some(r) = strip_prefix_ignore_ascii_case(url, "https://") {
        (true, r)
    } else if let Some(r) = strip_prefix_ignore_ascii_case(url, "http://") {
        (false, r)
    } else if let Some((scheme, _)) = url.split_once(':')
        && !scheme.contains(['/', '?', '#'])
    {
        return Err(HttpError::SchemeBlocked(format!(
            "unsupported scheme '{scheme}'"
        )));
    } else {
        return Err(HttpError::InvalidUrl(
            "URL is missing http:// or https:// scheme".into(),
        ));
    };

    let rest = rest.split('#').next().unwrap_or(rest);
    let (authority, path_and_query) = match rest.find(['/', '?']) {
        Some(idx) => {
            let (a, tail) = rest.split_at(idx);
            if tail.starts_with('?') {
                (a, format!("/{tail}"))
            } else {
                (a, tail.to_owned())
            }
        }
        None => (rest, "/".to_owned()),
    };

    if authority.is_empty() {
        return Err(HttpError::InvalidUrl(
            "URL is missing host authority".into(),
        ));
    }
    if authority.contains('@') {
        return Err(HttpError::InvalidUrl(
            "URL userinfo credentials are not permitted".into(),
        ));
    }
    if authority.bytes().any(|b| b == b' ' || b == b'\\') {
        return Err(HttpError::InvalidUrl(
            "URL authority contains illegal whitespace or backslash".into(),
        ));
    }
    if path_and_query.bytes().any(|b| b == b' ') {
        return Err(HttpError::InvalidUrl(
            "URL path/query contains unencoded space".into(),
        ));
    }

    let default_port = if is_https { 443 } else { 80 };
    let (host, port) = if let Some(after_open) = authority.strip_prefix('[') {
        let Some(close) = after_open.find(']') else {
            return Err(HttpError::InvalidUrl(
                "unterminated IPv6 host literal".into(),
            ));
        };
        let host = &after_open[..close];
        if host.parse::<core::net::Ipv6Addr>().is_err() {
            return Err(HttpError::InvalidUrl(format!(
                "invalid IPv6 host literal '[{host}]'"
            )));
        }
        let tail = &after_open[close + 1..];
        let port = if let Some(p) = tail.strip_prefix(':') {
            parse_port(p)?
        } else if tail.is_empty() {
            default_port
        } else {
            return Err(HttpError::InvalidUrl(
                "invalid trailing characters after IPv6 host".into(),
            ));
        };
        (host, port)
    } else if let Some((h, p)) = authority.rsplit_once(':') {
        if h.contains(':') {
            return Err(HttpError::InvalidUrl(
                "IPv6 literal host must be enclosed in [...]".into(),
            ));
        }
        if h.contains('[') || h.contains(']') {
            return Err(HttpError::InvalidUrl(
                "unexpected bracket in URL host".into(),
            ));
        }
        (h, parse_port(p)?)
    } else {
        if authority.contains('[') || authority.contains(']') {
            return Err(HttpError::InvalidUrl(
                "unexpected bracket in URL host".into(),
            ));
        }
        (authority, default_port)
    };

    if host.contains(['%', '<', '>', '^', '|']) {
        return Err(HttpError::InvalidUrl(
            "invalid character in URL host".into(),
        ));
    }
    if host.is_empty() {
        return Err(HttpError::InvalidUrl("URL host is empty".into()));
    }

    let host_header = if port == default_port {
        if host.contains(':') {
            format!("[{host}]")
        } else {
            host.to_owned()
        }
    } else if host.contains(':') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    };

    Ok(ParsedUrl {
        is_https,
        host: host.to_owned(),
        port,
        host_header,
        path_and_query,
    })
}

fn parse_port(raw: &str) -> Result<u16, HttpError> {
    if !raw.bytes().all(|b| b.is_ascii_digit()) {
        return Err(HttpError::InvalidUrl(format!("invalid TCP port '{raw}'")));
    }
    let port = raw
        .parse::<u16>()
        .map_err(|_| HttpError::InvalidUrl(format!("invalid TCP port '{raw}'")))?;
    if port == 0 {
        return Err(HttpError::InvalidUrl("TCP port 0 is invalid".into()));
    }
    Ok(port)
}

/// Resolves an HTTP `Location` header relative to `base` and parses it into a validated [`ParsedUrl`].
///
/// Rejects non-HTTP redirect schemes (such as `file://`, `data:`, `javascript:`, `nv://`) with
/// [`HttpError::SchemeBlocked`].
pub fn resolve_redirect(
    base: &ParsedUrl,
    location: &str,
    max_url_bytes: usize,
) -> Result<ParsedUrl, HttpError> {
    let loc = location.trim_matches([' ', '\t']);
    if loc.is_empty() {
        return Err(HttpError::MalformedResponse(
            "HTTP redirect Location header is empty".into(),
        ));
    }
    if loc.len() > max_url_bytes || loc.bytes().any(|b| b <= b' ' || b == 0x7f || b == b'\\') {
        return Err(HttpError::InvalidUrl("invalid redirect Location".into()));
    }
    let scheme = if base.is_https { "https" } else { "http" };
    let path = base.path_and_query.split('?').next().unwrap_or("/");
    let mut next = if starts_with_ignore_ascii_case(loc, "http://")
        || starts_with_ignore_ascii_case(loc, "https://")
    {
        parse_url(loc, max_url_bytes)?
    } else if loc.starts_with("//") {
        parse_url(&format!("{scheme}:{loc}"), max_url_bytes)?
    } else {
        let prefix = if loc.starts_with('/') {
            ""
        } else if loc.starts_with('?') {
            path
        } else if loc.starts_with('#') {
            &base.path_and_query
        } else {
            // A colon in the first path segment denotes a scheme, never a relative path.
            if let Some((other, _)) = loc.split_once(':')
                && !other.contains(['/', '?', '#'])
            {
                return Err(HttpError::SchemeBlocked(format!(
                    "redirect to non-HTTP scheme '{other}'"
                )));
            }
            path.rfind('/').map_or("/", |i| &path[..=i])
        };
        parse_url(
            &format!("{scheme}://{}{prefix}{loc}", base.host_header),
            max_url_bytes,
        )?
    };
    normalize_redirect_path(&mut next.path_and_query);
    Ok(next)
}

/// Resolve dot segments as in a browser URL, including escaped dots. Keep empty segments,
/// the final slash of a directory and the entire query. Never reinterpret a path as a host.
fn normalize_redirect_path(target: &mut String) {
    let (path, query) = target.split_at(target.find('?').unwrap_or(target.len()));
    let mut normalized = None;
    let mut start = 0;
    for segment in path[1..].split('/') {
        let end = start + 1 + segment.len();
        let parent = ["..", ".%2e", "%2e.", "%2e%2e"]
            .iter()
            .any(|token| segment.eq_ignore_ascii_case(token));
        if parent || segment == "." || segment.eq_ignore_ascii_case("%2e") {
            let out = normalized.get_or_insert_with(|| {
                let mut out = String::with_capacity(target.len());
                out.push_str(&path[..start]);
                out
            });
            if parent {
                out.truncate(out.rfind('/').unwrap_or(0));
            }
            if end == path.len() {
                out.push('/');
            }
        } else if let Some(out) = &mut normalized {
            out.push('/');
            out.push_str(segment);
        }
        start = end;
    }
    if let Some(mut out) = normalized {
        out.push_str(query);
        *target = out;
    }
}

/// Validates an RFC 7230 HTTP header name token (non-empty ASCII tchar, zero CR/LF/NUL/whitespace).
pub fn validate_header_name(name: &str) -> Result<(), HttpError> {
    if name.is_empty() {
        return Err(HttpError::InvalidHeader(
            "header name must not be empty".into(),
        ));
    }
    let valid = name.bytes().all(|b| {
        b.is_ascii_alphanumeric()
            || matches!(
                b,
                b'!' | b'#'
                    | b'$'
                    | b'%'
                    | b'&'
                    | b'\''
                    | b'*'
                    | b'+'
                    | b'-'
                    | b'.'
                    | b'^'
                    | b'_'
                    | b'`'
                    | b'|'
                    | b'~'
            )
    });
    if !valid {
        return Err(HttpError::InvalidHeader(format!(
            "header name '{name}' contains invalid token characters"
        )));
    }
    Ok(())
}

/// Validates an HTTP header value (rejects `\r`, `\n`, `\0` and disallowed control bytes).
pub fn validate_header_value(value: &str) -> Result<(), HttpError> {
    if value
        .bytes()
        .any(|b| b == b'\r' || b == b'\n' || b == 0 || (b < 0x20 && b != b'\t') || b == 0x7F)
    {
        return Err(HttpError::InvalidHeader(
            "header value contains forbidden control or CRLF characters".into(),
        ));
    }
    Ok(())
}

/// Returns `true` if `name` is a credential header that must be stripped on cross-origin redirects.
#[must_use]
#[inline]
pub fn is_sensitive_redirect_header(name: &str) -> bool {
    name.eq_ignore_ascii_case("authorization")
        || name.eq_ignore_ascii_case("proxy-authorization")
        || name.eq_ignore_ascii_case("cookie")
}
