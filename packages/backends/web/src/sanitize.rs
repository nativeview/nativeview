//! Security sanitizers for web URLs, custom HTML tags, and HTML attribute name/value pairs.

use nativeview_abi::starts_with_ignore_ascii_case;

const RASTER_IMAGE_DATA_PREFIXES: &[&str] = &[
    "data:image/png;", "data:image/jpeg;", "data:image/jpg;",
    "data:image/webp;", "data:image/gif;", "data:image/avif;",
];

#[inline]
fn is_safe_raster_image_data_url(url: &str) -> bool {
    RASTER_IMAGE_DATA_PREFIXES.iter().any(|p| starts_with_ignore_ascii_case(url, p))
}

#[inline]
fn is_valid_port(port: &str) -> bool {
    port.bytes().all(|b| b.is_ascii_digit()) && port.parse::<u16>().is_ok()
}

fn is_valid_http_authority(authority: &str) -> bool {
    if authority.is_empty() || authority.chars().any(char::is_whitespace) {
        return false;
    }
    let hostport = authority.rsplit_once('@').map_or(authority, |(_, hp)| hp);
    if let Some(rest) = hostport.strip_prefix('[') {
        let Some((ipv6, after)) = rest.split_once(']') else {
            return false;
        };
        if ipv6.is_empty()
            || !ipv6.contains(':')
            || !ipv6.bytes().all(|b| b.is_ascii_hexdigit() || matches!(b, b':' | b'.'))
        {
            return false;
        }
        after.is_empty() || after.strip_prefix(':').is_some_and(is_valid_port)
    } else {
        if hostport.contains(['[', ']']) {
            return false;
        }
        let (host, port) = hostport.split_once(':').map_or((hostport, None), |(h, p)| (h, Some(p)));
        !host.is_empty() && port.is_none_or(is_valid_port)
    }
}

/// Security helper for document `<head>` and asset resource URLs (`canonical`, `manifest`,
/// `apple-touch-icon`, `icon`, stylesheets, scripts, and preloads).
///
/// Permits only safe relative URLs, well-formed `http://` / `https://` URLs with a non-empty
/// whitespace-free host, and (when `allow_image_data` is `true`) raster-only
/// `data:image/{png,jpeg,jpg,webp,gif,avif};` URIs. Rejects control characters anywhere in the
/// raw input (before trimming), backslashes, protocol-relative `//` URLs, non-HTTP(S) schemes,
/// and empty or malformed authorities. Always performs zero heap allocations.
pub fn is_safe_resource_url(raw: &str, allow_image_data: bool) -> bool {
    if raw.chars().any(char::is_control) {
        return false;
    }
    let url = raw.trim();
    if url.is_empty() || url.contains('\\') || url.starts_with("//") {
        return false;
    }
    let first = url.split(['/', '?', '#']).next().unwrap_or("");
    let Some((scheme, _)) = first.split_once(':') else {
        return true;
    };
    if allow_image_data && scheme.eq_ignore_ascii_case("data") {
        return is_safe_raster_image_data_url(url);
    }
    if !scheme.eq_ignore_ascii_case("https") && !scheme.eq_ignore_ascii_case("http") {
        return false;
    }
    let Some(rest) = url.get(scheme.len()..).and_then(|s| s.strip_prefix("://")) else {
        return false;
    };
    is_valid_http_authority(rest.split(['/', '?', '#']).next().unwrap_or(""))
}

/// Security helper: allows only safe URL schemes (`https:`, `http:`, `mailto:`, `tel:`, `blob:`,
/// raster-only `data:image/{png,jpeg,jpg,webp,gif,avif};`, or safe relative/fragment URLs).
///
/// Strips WHATWG ASCII tab/LF/CR and trims leading/trailing C0 controls & space before checking,
/// and rejects protocol-relative `//` and `/\` URLs as well as `data:image/svg+xml`.
pub fn is_safe_web_url(url: &str) -> bool {
    let trimmed = url.trim_matches(|c: char| (c as u32) <= 0x20 || c as u32 == 0x7F);
    if trimmed.is_empty() {
        return false;
    }
    let cleaned: std::borrow::Cow<'_, str> = if trimmed.bytes().any(|b| matches!(b, b'\t' | b'\n' | b'\r')) {
        std::borrow::Cow::Owned(trimmed.chars().filter(|&c| !matches!(c, '\t' | '\n' | '\r')).collect())
    } else {
        std::borrow::Cow::Borrowed(trimmed)
    };
    if cleaned.is_empty()
        || cleaned.starts_with("//")
        || cleaned.starts_with("/\\")
        || cleaned.starts_with('\\')
    {
        return false;
    }
    if cleaned.starts_with('/')
        || cleaned.starts_with("./")
        || cleaned.starts_with("../")
        || cleaned.starts_with('#')
        || cleaned.starts_with('?')
    {
        return true;
    }
    match cleaned.find([':', '/', '?', '#']) {
        None => return true,
        Some(idx) if cleaned.as_bytes()[idx] != b':' => return true,
        _ => {}
    }
    const SAFE_SCHEMES: &[&str] = &["https://", "http://", "mailto:", "tel:", "blob:"];
    SAFE_SCHEMES.iter().any(|p| starts_with_ignore_ascii_case(&cleaned, p))
        || is_safe_raster_image_data_url(&cleaned)
}

/// Security helper: validates an HTML element tag name (strict untrimmed ASCII alphabetic start,
/// alphanumeric + `-`), denying scriptable, raw-text, style, embedded, frame, foreignObject, and
/// SVG/MathML breakout tags.
pub fn is_safe_custom_tag(tag: &str) -> bool {
    if tag.is_empty() || tag.len() > 64 || tag.trim() != tag {
        return false;
    }
    const BANNED_TAGS: &[&str] = &[
        "script", "style", "object", "embed", "applet", "base", "meta", "link",
        "iframe", "frame", "frameset", "foreignobject", "animate", "set", "template",
        "noscript", "plaintext", "xmp", "textarea", "title", "svg", "math",
    ];
    if BANNED_TAGS.iter().any(|b| tag.eq_ignore_ascii_case(b)) {
        return false;
    }
    let mut chars = tag.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    first.is_ascii_alphabetic()
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '-')
}

/// Parses an HTML `srcset` candidate list without splitting inside `data:` URI headers.
fn is_safe_srcset(value: &str) -> bool {
    let mut rest = value;
    let mut count = 0usize;
    loop {
        rest = rest.trim_start_matches(|c: char| c.is_ascii_whitespace());
        if rest.is_empty() {
            return count > 0;
        }
        if rest.starts_with(',') {
            return false;
        }
        let ws_end = rest
            .find(|c: char| c.is_ascii_whitespace())
            .unwrap_or(rest.len());
        let token = &rest[..ws_end];
        let is_data_uri = token
            .get(..5)
            .is_some_and(|p| p.eq_ignore_ascii_case("data:"));

        let (url, had_comma, after) = if is_data_uri {
            if let Some(stripped) = token.strip_suffix(',') {
                (stripped, true, &rest[ws_end..])
            } else {
                (token, false, &rest[ws_end..])
            }
        } else if let Some(comma) = token.find(',') {
            (&token[..comma], true, &rest[comma + 1..])
        } else {
            (token, false, &rest[ws_end..])
        };

        if url.is_empty() || !is_safe_web_url(url) {
            return false;
        }
        count += 1;

        if had_comma {
            rest = after;
            if rest.trim_start_matches(|c: char| c.is_ascii_whitespace()).is_empty() {
                return false;
            }
            continue;
        }

        let after_ws = after.trim_start_matches(|c: char| c.is_ascii_whitespace());
        if after_ws.is_empty() {
            return true;
        }
        if let Some(comma) = after_ws.find(',') {
            rest = &after_ws[comma + 1..];
            if rest.trim_start_matches(|c: char| c.is_ascii_whitespace()).is_empty() {
                return false;
            }
        } else {
            // Trailing descriptor on the final candidate (e.g. `2x` or `640w`).
            return true;
        }
    }
}

/// Security helper: validates an HTML attribute name/value pair (strict untrimmed attribute name;
/// blocks `on*` event handlers, `is`, `srcdoc`, `style`, `class`, all engine-internal `data-nv-*`
/// attributes outside the explicit public allowlist, SVG animation attributes, and unsafe URLs on
/// all URL-bearing attributes including multi-URL `ping` and `data:`-aware `srcset`).
pub fn is_safe_web_attr(name: &str, value: &str) -> bool {
    if name.is_empty() || name.len() > 64 || name.trim() != name {
        return false;
    }
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !first.is_ascii_alphabetic()
        || !chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | ':'))
    {
        return false;
    }
    const ALLOWED_NV_ATTRS: &[&str] = &[
        "data-nv-hard-nav", "data-nv-dirty", "data-nv-draft-restored",
        "data-nv-focus-group", "data-nv-focus-trap", "data-nv-spatial-nav",
        "data-nv-next-up", "data-nv-next-down", "data-nv-next-left", "data-nv-next-right",
        "data-nv-numeric", "data-nv-persist", "data-nv-persist-reuse",
        "data-nv-active-href", "data-nv-active-class",
        "data-nv-bleed-table", "data-nv-bleed-scroll", "data-nv-bleed-toolbar",
        "data-nv-bleed-expand", "data-nv-bleed-close-label", "data-nv-bleed-title",
        "data-nv-sticky-first-col", "data-nv-fn-ref", "data-nv-fn-item",
        "data-nv-fn-list", "data-nv-fn-backref", "data-nv-fn-jump-label",
    ];
    if starts_with_ignore_ascii_case(name, "data-nv-")
        && !ALLOWED_NV_ATTRS.iter().any(|a| name.eq_ignore_ascii_case(a))
    {
        return false;
    }
    const BANNED_ATTRS: &[&str] = &[
        "is", "srcdoc", "style", "class", "attributename", "to", "from", "values", "by",
    ];
    if starts_with_ignore_ascii_case(name, "on")
        || BANNED_ATTRS.iter().any(|b| name.eq_ignore_ascii_case(b))
    {
        return false;
    }
    if name.eq_ignore_ascii_case("ping") {
        let mut any = false;
        for tok in value.split_ascii_whitespace() {
            any = true;
            if !is_safe_web_url(tok) {
                return false;
            }
        }
        return any;
    }
    const URL_ATTRS: &[&str] = &[
        "href", "src", "action", "formaction", "xlink:href",
        "poster", "cite", "data", "background",
    ];
    if URL_ATTRS.iter().any(|u| name.eq_ignore_ascii_case(u)) {
        return is_safe_web_url(value);
    }
    if name.eq_ignore_ascii_case("srcset") {
        return is_safe_srcset(value);
    }
    true
}
