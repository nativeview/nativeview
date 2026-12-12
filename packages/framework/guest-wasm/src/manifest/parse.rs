//! Strict URL normalization, `JsonScanner`-based manifest parsing (zero `serde_json`), and
//! HTML `<head>` `<link rel="nativeview-manifest">` discovery.

use std::collections::BTreeMap;

use nativeview_codec::json::{JsonLimits, JsonScanner, JsonValueKind};
use nativeview_http::{parse_url, ParsedUrl};

use crate::sanitize::is_loopback_host;

use super::{
    Manifest, ManifestError, ManifestPermissions, RouteEntry, WasmAssetSpec,
    MAX_HTML_DISCOVERY_BYTES, MAX_MANIFEST_BYTES, MAX_MANIFEST_DEPTH, MAX_MANIFEST_MEMBERS,
};

/// Maximum URL byte length accepted by [`NormalizedTargetUrl::parse`].
const MAX_TARGET_URL_BYTES: usize = 8 * 1024;

/// Validated, normalized guest target URL split into canonical origin and route path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NormalizedTargetUrl {
    /// Canonical origin string (`https://example.com` or `https://example.com:8443`).
    pub canonical_origin: String,
    /// Full normalized URL string.
    pub full_url: String,
    /// Path (including query if present, without fragment) passed as the guest's `route`.
    pub route_path: String,
    /// Whether the scheme is HTTPS (`false` only in explicit local dev mode).
    pub is_https: bool,
    /// Lowercase ASCII host (punycode / IP literal without brackets).
    pub host: String,
    /// Effective TCP port.
    pub port: u16,
}

impl NormalizedTargetUrl {
    /// Parses and normalizes `raw_url`, rejecting `userinfo@` and non-HTTPS schemes unless
    /// `allow_local_dev` is `true`.
    pub fn parse(raw_url: &str, allow_local_dev: bool) -> Result<Self, ManifestError> {
        let trimmed = raw_url.trim();
        if trimmed.is_empty() {
            return Err(ManifestError::InvalidUrl("empty URL".into()));
        }
        // Strip fragment before HTTP parsing.
        let without_fragment = trimmed.split('#').next().unwrap_or(trimmed);
        // Reject userinfo (`user:pass@host`) explicitly in the authority component.
        if let Some(after_scheme) = without_fragment.split_once("://").map(|(_, rest)| rest) {
            let authority = after_scheme
                .split(['/', '?', '#'])
                .next()
                .unwrap_or(after_scheme);
            if authority.contains('@') {
                return Err(ManifestError::InvalidUrl(
                    "URL userinfo credentials (`user@`) are forbidden".into(),
                ));
            }
        }

        let parsed = parse_url(without_fragment, MAX_TARGET_URL_BYTES)
            .map_err(|e| ManifestError::InvalidUrl(e.to_string()))?;

        if !parsed.is_https {
            if !allow_local_dev {
                return Err(ManifestError::InvalidUrl(
                    "non-HTTPS URLs are forbidden outside local dev mode".into(),
                ));
            }
            if !is_loopback_host(&parsed.host) {
                return Err(ManifestError::InvalidUrl(
                    "plain http:// is restricted to loopback hosts in local dev mode".into(),
                ));
            }
        }

        let canonical_origin = canonical_origin_from_parsed(&parsed);
        let full_url = parsed.to_url_string();
        let route_path = parsed.path_and_query.clone();

        Ok(Self {
            canonical_origin,
            full_url,
            route_path,
            is_https: parsed.is_https,
            host: parsed.host,
            port: parsed.port,
        })
    }

    /// Returns `<canonical_origin>/.well-known/nativeview.json`.
    #[must_use]
    pub fn well_known_manifest_url(&self) -> String {
        format!("{}/.well-known/nativeview.json", self.canonical_origin)
    }

    /// Returns just the path portion (without query string) for route prefix matching.
    #[must_use]
    pub fn path_only(&self) -> &str {
        self.route_path.split('?').next().unwrap_or("/")
    }
}

/// Formats canonical `scheme://host[:port]` (omitting default ports 443/80).
pub(crate) fn canonical_origin_from_parsed(parsed: &ParsedUrl) -> String {
    let scheme = if parsed.is_https { "https" } else { "http" };
    let default_port = if parsed.is_https { 443 } else { 80 };
    let mut lower_host = parsed.host.clone();
    lower_host.make_ascii_lowercase();
    let host_fmt = if lower_host.contains(':') && !lower_host.starts_with('[') {
        format!("[{lower_host}]")
    } else {
        lower_host
    };
    if parsed.port == default_port {
        format!("{scheme}://{host_fmt}")
    } else {
        format!("{scheme}://{host_fmt}:{}", parsed.port)
    }
}

/// Resolves a relative or absolute `href` against `base_url` (which must be a valid HTTP/HTTPS URL).
pub fn resolve_href_against(base_url: &str, href: &str) -> Result<String, ManifestError> {
    let base = parse_url(base_url, MAX_TARGET_URL_BYTES)
        .map_err(|e| ManifestError::InvalidUrl(e.to_string()))?;
    let trimmed = href.trim();
    if trimmed.is_empty() {
        return Err(ManifestError::InvalidUrl("empty href".into()));
    }
    if let Some(after_scheme) = trimmed.split_once("://").map(|(_, rest)| rest) {
        let auth = after_scheme.split(['/', '?', '#']).next().unwrap_or("");
        if auth.contains('@') {
            return Err(ManifestError::InvalidUrl(
                "URL userinfo credentials (`user@`) are forbidden".into(),
            ));
        }
    }
    let resolved = nativeview_http::resolve_redirect(&base, trimmed, MAX_TARGET_URL_BYTES)
        .map_err(|e| ManifestError::InvalidUrl(e.to_string()))?;
    Ok(resolved.to_url_string())
}

/// Parses a Companion origin manifest JSON document using `nativeview_codec::json::JsonScanner`
/// with strict 1 MiB / depth-16 / 1,024-member bounds (zero `serde_json`).
pub fn parse_manifest_json(bytes: &[u8]) -> Result<Manifest, ManifestError> {
    let limits = JsonLimits {
        max_depth: MAX_MANIFEST_DEPTH,
        max_bytes: MAX_MANIFEST_BYTES,
        max_members: MAX_MANIFEST_MEMBERS,
    };
    let mut s = JsonScanner::from_bytes(bytes, limits)
        .map_err(|e| ManifestError::InvalidManifest(e.to_string()))?;

    let mut schema_version: Option<u32> = None;
    let mut app_id: Option<String> = None;
    let mut name: Option<String> = None;
    let mut guest_abi_version: Option<u32> = None;
    let mut table_schema_hash: Option<u64> = None;
    let mut asset_base: Option<String> = None;
    let mut routes: Vec<RouteEntry> = Vec::new();
    let mut required_modules: Vec<String> = Vec::new();
    let mut optional_modules: Vec<String> = Vec::new();
    let mut permissions = ManifestPermissions::default();

    s.begin_object()
        .map_err(|e| ManifestError::InvalidManifest(e.to_string()))?;
    while let Some(key) = s
        .next_key()
        .map_err(|e| ManifestError::InvalidManifest(e.to_string()))?
    {
        match &*key {
            "schema_version" => {
                let v = s
                    .parse_u64()
                    .map_err(|e| ManifestError::InvalidManifest(e.to_string()))?;
                schema_version = Some(
                    u32::try_from(v)
                        .map_err(|_| ManifestError::InvalidManifest("schema_version overflow".into()))?,
                );
            }
            "app_id" => {
                app_id = Some(
                    s.parse_str()
                        .map_err(|e| ManifestError::InvalidManifest(e.to_string()))?
                        .into_owned(),
                );
            }
            "name" => {
                name = Some(
                    s.parse_str()
                        .map_err(|e| ManifestError::InvalidManifest(e.to_string()))?
                        .into_owned(),
                );
            }
            "guest_abi_version" => {
                let v = s
                    .parse_u64()
                    .map_err(|e| ManifestError::InvalidManifest(e.to_string()))?;
                guest_abi_version = Some(u32::try_from(v).map_err(|_| {
                    ManifestError::InvalidManifest("guest_abi_version overflow".into())
                })?);
            }
            "table_schema_hash" => {
                table_schema_hash = Some(parse_schema_hash_value(&mut s)?);
            }
            "asset_base" => {
                if s.peek_kind()
                    .map_err(|e| ManifestError::InvalidManifest(e.to_string()))?
                    == JsonValueKind::Null
                {
                    s.parse_null()
                        .map_err(|e| ManifestError::InvalidManifest(e.to_string()))?;
                    asset_base = None;
                } else {
                    asset_base = Some(
                        s.parse_str()
                            .map_err(|e| ManifestError::InvalidManifest(e.to_string()))?
                            .into_owned(),
                    );
                }
            }
            "routes" => {
                routes = parse_routes_array(&mut s)?;
            }
            "required_modules" => {
                required_modules = parse_string_array(&mut s)?;
            }
            "optional_modules" => {
                optional_modules = parse_string_array(&mut s)?;
            }
            "permissions" => {
                permissions = parse_permissions_object(&mut s)?;
            }
            _ => {
                s.skip_value()
                    .map_err(|e| ManifestError::InvalidManifest(e.to_string()))?;
            }
        }
    }
    s.finish()
        .map_err(|e| ManifestError::InvalidManifest(e.to_string()))?;

    let schema_version = schema_version
        .ok_or_else(|| ManifestError::InvalidManifest("missing `schema_version`".into()))?;
    if schema_version != 1 {
        return Err(ManifestError::InvalidManifest(format!(
            "unsupported manifest schema_version {schema_version}"
        )));
    }
    let app_id = app_id
        .filter(|v| !v.is_empty())
        .ok_or_else(|| ManifestError::InvalidManifest("missing or empty `app_id`".into()))?;
    let name = name
        .filter(|v| !v.is_empty())
        .ok_or_else(|| ManifestError::InvalidManifest("missing or empty `name`".into()))?;
    let guest_abi_version = guest_abi_version
        .ok_or_else(|| ManifestError::InvalidManifest("missing `guest_abi_version`".into()))?;
    if routes.is_empty() {
        return Err(ManifestError::InvalidManifest(
            "manifest must declare at least one route".into(),
        ));
    }

    Ok(Manifest {
        schema_version,
        app_id,
        name,
        guest_abi_version,
        table_schema_hash,
        asset_base,
        routes,
        required_modules,
        optional_modules,
        permissions,
    })
}

fn parse_schema_hash_value(s: &mut JsonScanner<'_>) -> Result<u64, ManifestError> {
    match s
        .peek_kind()
        .map_err(|e| ManifestError::InvalidManifest(e.to_string()))?
    {
        JsonValueKind::Number => s
            .parse_u64()
            .map_err(|e| ManifestError::InvalidManifest(e.to_string())),
        JsonValueKind::String => {
            let raw = s
                .parse_str()
                .map_err(|e| ManifestError::InvalidManifest(e.to_string()))?;
            let hex_part = raw
                .strip_prefix("0x")
                .or_else(|| raw.strip_prefix("0X"))
                .unwrap_or(&raw);
            u64::from_str_radix(hex_part, 16)
                .map_err(|_| ManifestError::InvalidManifest("invalid `table_schema_hash` hex".into()))
        }
        _ => Err(ManifestError::InvalidManifest(
            "`table_schema_hash` must be a hex string or u64".into(),
        )),
    }
}

fn parse_string_array(s: &mut JsonScanner<'_>) -> Result<Vec<String>, ManifestError> {
    let mut out = Vec::new();
    s.begin_array()
        .map_err(|e| ManifestError::InvalidManifest(e.to_string()))?;
    while s
        .next_element()
        .map_err(|e| ManifestError::InvalidManifest(e.to_string()))?
    {
        out.push(
            s.parse_str()
                .map_err(|e| ManifestError::InvalidManifest(e.to_string()))?
                .into_owned(),
        );
    }
    Ok(out)
}

fn parse_routes_array(s: &mut JsonScanner<'_>) -> Result<Vec<RouteEntry>, ManifestError> {
    let mut routes = Vec::new();
    s.begin_array()
        .map_err(|e| ManifestError::InvalidManifest(e.to_string()))?;
    while s
        .next_element()
        .map_err(|e| ManifestError::InvalidManifest(e.to_string()))?
    {
        let mut prefix: Option<String> = None;
        let mut wasm: Option<WasmAssetSpec> = None;
        s.begin_object()
            .map_err(|e| ManifestError::InvalidManifest(e.to_string()))?;
        while let Some(key) = s
            .next_key()
            .map_err(|e| ManifestError::InvalidManifest(e.to_string()))?
        {
            match &*key {
                "prefix" => {
                    prefix = Some(
                        s.parse_str()
                            .map_err(|e| ManifestError::InvalidManifest(e.to_string()))?
                            .into_owned(),
                    );
                }
                "wasm" => {
                    wasm = Some(parse_wasm_asset(s)?);
                }
                _ => {
                    s.skip_value()
                        .map_err(|e| ManifestError::InvalidManifest(e.to_string()))?;
                }
            }
        }
        let prefix = prefix
            .filter(|p| p.starts_with('/'))
            .ok_or_else(|| {
                ManifestError::InvalidManifest("route `prefix` must start with `/`".into())
            })?;
        let wasm = wasm.ok_or_else(|| {
            ManifestError::InvalidManifest("route entry missing `wasm` object".into())
        })?;
        routes.push(RouteEntry { prefix, wasm });
    }
    Ok(routes)
}

fn parse_wasm_asset(s: &mut JsonScanner<'_>) -> Result<WasmAssetSpec, ManifestError> {
    let mut url: Option<String> = None;
    let mut sha256: Option<String> = None;
    let mut size_bytes: Option<u64> = None;
    let mut ed25519_sig: Option<String> = None;

    s.begin_object()
        .map_err(|e| ManifestError::InvalidManifest(e.to_string()))?;
    while let Some(key) = s
        .next_key()
        .map_err(|e| ManifestError::InvalidManifest(e.to_string()))?
    {
        match &*key {
            "url" => {
                url = Some(
                    s.parse_str()
                        .map_err(|e| ManifestError::InvalidManifest(e.to_string()))?
                        .into_owned(),
                );
            }
            "sha256" => {
                sha256 = Some(
                    s.parse_str()
                        .map_err(|e| ManifestError::InvalidManifest(e.to_string()))?
                        .into_owned(),
                );
            }
            "size_bytes" => {
                size_bytes = Some(
                    s.parse_u64()
                        .map_err(|e| ManifestError::InvalidManifest(e.to_string()))?,
                );
            }
            "ed25519_sig" => {
                if s.peek_kind()
                    .map_err(|e| ManifestError::InvalidManifest(e.to_string()))?
                    == JsonValueKind::Null
                {
                    s.parse_null()
                        .map_err(|e| ManifestError::InvalidManifest(e.to_string()))?;
                    ed25519_sig = None;
                } else {
                    ed25519_sig = Some(
                        s.parse_str()
                            .map_err(|e| ManifestError::InvalidManifest(e.to_string()))?
                            .into_owned(),
                    );
                }
            }
            _ => {
                s.skip_value()
                    .map_err(|e| ManifestError::InvalidManifest(e.to_string()))?;
            }
        }
    }

    let url = url
        .filter(|u| !u.is_empty())
        .ok_or_else(|| ManifestError::InvalidManifest("wasm spec missing `url`".into()))?;
    let sha256 = sha256
        .map(|mut h| {
            h.make_ascii_lowercase();
            h
        })
        .filter(|h| h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit()))
        .ok_or_else(|| {
            ManifestError::InvalidManifest("wasm `sha256` must be 64 hex characters".into())
        })?;
    let size_bytes = size_bytes
        .filter(|&n| n > 0)
        .ok_or_else(|| {
            ManifestError::InvalidManifest("wasm `size_bytes` must be a positive integer".into())
        })?;

    Ok(WasmAssetSpec {
        url,
        sha256,
        size_bytes,
        ed25519_sig,
    })
}

fn parse_permissions_object(
    s: &mut JsonScanner<'_>,
) -> Result<ManifestPermissions, ManifestError> {
    let mut reasons = BTreeMap::new();
    let mut http_origins = Vec::new();
    s.begin_object()
        .map_err(|e| ManifestError::InvalidManifest(e.to_string()))?;
    while let Some(key) = s
        .next_key()
        .map_err(|e| ManifestError::InvalidManifest(e.to_string()))?
    {
        if key == "http"
            && s.peek_kind()
                .map_err(|e| ManifestError::InvalidManifest(e.to_string()))?
                == JsonValueKind::Array
        {
            http_origins = parse_string_array(s)?;
        } else {
            match s
                .peek_kind()
                .map_err(|e| ManifestError::InvalidManifest(e.to_string()))?
            {
                JsonValueKind::String => {
                    let val = s
                        .parse_str()
                        .map_err(|e| ManifestError::InvalidManifest(e.to_string()))?
                        .into_owned();
                    reasons.insert(key.into_owned(), val);
                }
                _ => {
                    s.skip_value()
                        .map_err(|e| ManifestError::InvalidManifest(e.to_string()))?;
                }
            }
        }
    }
    Ok(ManifestPermissions {
        reasons,
        http_origins,
    })
}

/// Scans an HTML document (capped at [`MAX_HTML_DISCOVERY_BYTES`]) for
/// `<link rel="nativeview-manifest" href="...">` inside `<head>`.
#[must_use]
pub fn extract_manifest_link_href(html_bytes: &[u8]) -> Option<String> {
    let was_truncated = html_bytes.len() > MAX_HTML_DISCOVERY_BYTES;
    let capped = if was_truncated {
        &html_bytes[..MAX_HTML_DISCOVERY_BYTES]
    } else {
        html_bytes
    };
    let text = match core::str::from_utf8(capped) {
        Ok(s) => s,
        Err(err) if was_truncated && err.error_len().is_none() => {
            core::str::from_utf8(&capped[..err.valid_up_to()]).ok()?
        }
        Err(_) => return None,
    };
    #[expect(
        clippy::disallowed_methods,
        reason = "cold HTML manifest-link discovery path bounded to 256 KiB"
    )]
    let lower = text.to_ascii_lowercase();
    let search_end = lower.find("</head>").unwrap_or(lower.len());
    let head_slice = &text[..search_end];
    let head_lower = &lower[..search_end];

    let mut offset = 0usize;
    while let Some(rel_idx) = head_lower[offset..].find("<link") {
        let tag_start = offset + rel_idx;
        let after_name = tag_start + 5;
        let next_b = head_lower.as_bytes().get(after_name).copied();
        if !matches!(next_b, Some(b' ' | b'\t' | b'\r' | b'\n' | b'/' | b'>')) {
            offset = after_name;
            continue;
        }
        let Some(tag_end_rel) = head_slice[after_name..].find('>') else {
            break;
        };
        let tag_body = &head_slice[after_name..after_name + tag_end_rel];
        offset = after_name + tag_end_rel + 1;

        let mut is_manifest_rel = false;
        let mut href: Option<String> = None;
        for (attr_name, attr_val) in parse_html_attrs(tag_body) {
            if attr_name.eq_ignore_ascii_case("rel") {
                if attr_val
                    .split_ascii_whitespace()
                    .any(|tok| tok.eq_ignore_ascii_case("nativeview-manifest"))
                {
                    is_manifest_rel = true;
                }
            } else if attr_name.eq_ignore_ascii_case("href") {
                href = Some(attr_val.to_owned());
            }
        }
        if is_manifest_rel
            && let Some(h) = href
            && !h.is_empty()
        {
            return Some(h);
        }
    }
    None
}

fn parse_html_attrs(body: &str) -> Vec<(&str, &str)> {
    let mut attrs = Vec::new();
    let bytes = body.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        while i < bytes.len()
            && matches!(bytes[i], b' ' | b'\t' | b'\r' | b'\n' | b'/')
        {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let name_start = i;
        while i < bytes.len()
            && !matches!(bytes[i], b'=' | b' ' | b'\t' | b'\r' | b'\n' | b'/')
        {
            i += 1;
        }
        let name = &body[name_start..i];
        while i < bytes.len() && matches!(bytes[i], b' ' | b'\t' | b'\r' | b'\n') {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] != b'=' {
            continue;
        }
        i += 1;
        while i < bytes.len() && matches!(bytes[i], b' ' | b'\t' | b'\r' | b'\n') {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let val = if bytes[i] == b'"' || bytes[i] == b'\'' {
            let quote = bytes[i];
            i += 1;
            let v_start = i;
            while i < bytes.len() && bytes[i] != quote {
                i += 1;
            }
            let v = &body[v_start..i];
            if i < bytes.len() {
                i += 1;
            }
            v
        } else {
            let v_start = i;
            while i < bytes.len() && !matches!(bytes[i], b' ' | b'\t' | b'\r' | b'\n' | b'>') {
                i += 1;
            }
            &body[v_start..i]
        };
        if !name.is_empty() {
            attrs.push((name, val));
        }
    }
    attrs
}
