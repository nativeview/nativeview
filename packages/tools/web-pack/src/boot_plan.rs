//! Universal Web Boot Plan (`WebBootPlan`) shared by `nativeview-web-pack`, `nativeview-ssr`,
//! hosting adapters (`_headers`, `vercel.json`), and `nv serve --release`.
//!
//! Single-sources RFC 8288 `Link` Early Hints (`preconnect`, `modulepreload`, `.wasm` `preload`),
//! `<head>` link tags, and `<script type="speculationrules">` so every HTML producer emits the
//! same boot optimizations by default.

use serde::{Deserialize, Serialize};

use crate::manifest::{AssetManifest, contains_header_control_chars, escape_attr};

const SPECULATION_EXCLUDE_SELECTOR: &str =
    r#"[data-nv-hard-nav], [data-nv-hard-nav="true"], [download], [rel~=nofollow]"#;

/// Normalized third-party or API origin for `<link rel="preconnect">` and RFC 8288 `Link` headers.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct PreconnectOrigin {
    /// Canonical `scheme://host[:port]` origin (lowercase scheme/host, default port stripped).
    pub origin: String,
    /// Whether to emit `crossorigin` (defaults to `true` for CORS/fetch/API/WASM origins).
    pub crossorigin: bool,
}

impl PreconnectOrigin {
    /// Parses `http://`, `https://`, `ws://`, or `wss://` URLs into a canonical
    /// [`PreconnectOrigin`], converting `ws:` -> `http:` and `wss:` -> `https:`, stripping default
    /// ports (`80`/`443`), skipping relative or same-origin URLs (when `page_origin` matches),
    /// and rejecting control characters or malformed authorities.
    #[must_use]
    pub fn from_url(url: &str, page_origin: Option<&str>) -> Option<Self> {
        let canonical = normalize_origin_url(url)?;
        if let Some(page) = page_origin
            && let Some(page_canonical) = normalize_origin_url(page)
            && page_canonical == canonical
        {
            return None;
        }
        Some(Self {
            origin: canonical,
            crossorigin: true,
        })
    }

    /// Sets whether `crossorigin` is emitted on `<link rel="preconnect">` and `Link` headers.
    #[must_use]
    pub const fn with_crossorigin(mut self, crossorigin: bool) -> Self {
        self.crossorigin = crossorigin;
        self
    }

    /// Formats this origin as an RFC 8288 `Link` header entry (`<origin>; rel=preconnect...`),
    /// returning `None` if `origin` is empty or contains ASCII control characters.
    #[must_use]
    pub fn link_header_entry(&self) -> Option<String> {
        let canonical = normalize_origin_url(&self.origin)?;
        if self.crossorigin {
            Some(format!("<{canonical}>; rel=preconnect; crossorigin"))
        } else {
            Some(format!("<{canonical}>; rel=preconnect"))
        }
    }

    /// Formats this origin as an HTML `<link rel="preconnect" ...>` tag, returning `None` if
    /// `origin` is not a valid `http(s)` / `ws(s)` origin (e.g. constructed directly or via
    /// `Deserialize`).
    #[must_use]
    pub fn head_link_tag(&self) -> Option<String> {
        let canonical = normalize_origin_url(&self.origin)?;
        let escaped = escape_attr(&canonical);
        if self.crossorigin {
            Some(format!("<link rel=\"preconnect\" href=\"{escaped}\" crossorigin>"))
        } else {
            Some(format!("<link rel=\"preconnect\" href=\"{escaped}\">"))
        }
    }
}

/// Document Speculation Rules policy emitted in `<head>` via `<script type="speculationrules">`.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SpeculationPolicy {
    /// Emit no `<script type="speculationrules">` block.
    Disabled,
    /// Default: moderate-eagerness document prefetch for same-origin navigations, excluding
    /// `/rpc/*` and links with `[data-nv-hard-nav]`, `[download]`, or `[rel~=nofollow]`.
    #[default]
    ModeratePrefetch,
    /// Opt-in moderate-eagerness document prerender, excluding `/rpc/*`, `exclude_paths`, and
    /// hard-nav/download/nofollow links.
    ModeratePrerender {
        /// Additional URL patterns (e.g. `"/logout"`, `"/admin/*"`) excluded from prerendering.
        exclude_paths: Vec<String>,
    },
}

impl SpeculationPolicy {
    /// Renders `<script type="speculationrules">...</script>`, or `None` when disabled.
    ///
    /// Escapes `<` and `>` as `\u003c` / `\u003e` inside the JSON payload so `</script>` or
    /// `<!--` breakouts are impossible even with arbitrary `exclude_paths`.
    #[must_use]
    pub fn script_tag(&self) -> Option<String> {
        let selector_json = serde_json::to_string(SPECULATION_EXCLUDE_SELECTOR).ok()?;
        let json = match self {
            Self::Disabled => return None,
            Self::ModeratePrefetch => format!(
                r#"{{"prefetch":[{{"where":{{"and":[{{"href_matches":"/*"}},{{"not":{{"href_matches":"/rpc/*"}}}},{{"not":{{"selector_matches":{selector_json}}}}}]}},"eagerness":"moderate"}}]}}"#,
            ),
            Self::ModeratePrerender { exclude_paths } => {
                let mut clauses = vec![
                    r#"{"href_matches":"/*"}"#.to_owned(),
                    r#"{"not":{"href_matches":"/rpc/*"}}"#.to_owned(),
                ];
                let mut seen = std::collections::BTreeSet::new();
                seen.insert("/rpc/*".to_owned());
                for raw in exclude_paths {
                    let trimmed = raw.trim();
                    if trimmed.is_empty()
                        || contains_header_control_chars(trimmed)
                        || !seen.insert(trimmed.to_owned())
                    {
                        continue;
                    }
                    let encoded = serde_json::to_string(trimmed).ok()?;
                    clauses.push(format!(r#"{{"not":{{"href_matches":{encoded}}}}}"#));
                }
                clauses.push(format!(
                    r#"{{"not":{{"selector_matches":{selector_json}}}}}"#
                ));
                format!(
                    r#"{{"prerender":[{{"where":{{"and":[{}]}},"eagerness":"moderate"}}]}}"#,
                    clauses.join(","),
                )
            }
        };
        let safe_json = escape_script_json(&json);
        Some(format!(
            "<script type=\"speculationrules\">{safe_json}</script>"
        ))
    }
}

/// Shared web boot optimization plan consumed by standalone HTML rewriting, hosting adapters,
/// `nv serve --release`, and `nativeview-ssr`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebBootPlan {
    /// Optional packed asset manifest providing entry/chunk `modulepreload` and `.wasm` `preload`.
    pub manifest: Option<AssetManifest>,
    /// Public URL base path or relative prefix (e.g. `"/"`, `"/nv"`, `"./"`).
    pub base_path: String,
    /// Deduplicated third-party / API origins to preconnect before asset fetches.
    pub preconnect_origins: Vec<PreconnectOrigin>,
    /// Speculation Rules policy for same-origin navigations.
    pub speculation: SpeculationPolicy,
}

impl WebBootPlan {
    /// Creates a boot plan without an [`AssetManifest`], with default [`SpeculationPolicy::ModeratePrefetch`].
    #[must_use]
    pub fn new(base_path: impl Into<String>) -> Self {
        Self {
            manifest: None,
            base_path: base_path.into(),
            preconnect_origins: Vec::new(),
            speculation: SpeculationPolicy::default(),
        }
    }

    /// Creates a boot plan backed by `manifest` under `base_path`, with default
    /// [`SpeculationPolicy::ModeratePrefetch`].
    #[must_use]
    pub fn from_manifest(manifest: &AssetManifest, base_path: impl Into<String>) -> Self {
        Self {
            manifest: Some(manifest.clone()),
            base_path: base_path.into(),
            preconnect_origins: Vec::new(),
            speculation: SpeculationPolicy::default(),
        }
    }

    /// Parses and adds a preconnect origin from `url` (skipping relative, invalid, or same-origin
    /// URLs and deduplicating by canonical origin).
    pub fn add_preconnect_url(&mut self, url: &str, page_origin: Option<&str>) -> &mut Self {
        if let Some(origin) = PreconnectOrigin::from_url(url, page_origin) {
            self.add_preconnect_origin(origin);
        }
        self
    }

    /// Adds a preconnect origin, normalizing its canonical origin and deduplicating.
    pub fn add_preconnect_origin(&mut self, origin: PreconnectOrigin) -> &mut Self {
        let Some(canonical) = normalize_origin_url(&origin.origin) else {
            return self;
        };
        if let Some(existing) = self
            .preconnect_origins
            .iter_mut()
            .find(|o| o.origin == canonical)
        {
            existing.crossorigin |= origin.crossorigin;
            return self;
        }
        self.preconnect_origins.push(PreconnectOrigin {
            origin: canonical,
            crossorigin: origin.crossorigin,
        });
        self
    }

    /// Builder: parses and adds a preconnect origin from `url`.
    #[must_use]
    pub fn with_preconnect_url(mut self, url: &str, page_origin: Option<&str>) -> Self {
        self.add_preconnect_url(url, page_origin);
        self
    }

    /// Builder: adds a [`PreconnectOrigin`].
    #[must_use]
    pub fn with_preconnect_origin(mut self, origin: PreconnectOrigin) -> Self {
        self.add_preconnect_origin(origin);
        self
    }

    /// Builder: overrides the [`SpeculationPolicy`].
    #[must_use]
    pub fn with_speculation(mut self, speculation: SpeculationPolicy) -> Self {
        self.speculation = speculation;
        self
    }

    /// Formats an RFC 8288 `Link` header combining `preconnect` origins first, followed by
    /// `modulepreload` for entry/chunks and `preload; as=fetch; crossorigin` for `.wasm`.
    #[must_use]
    pub fn early_hints_link_header(&self) -> String {
        let mut entries = Vec::with_capacity(self.preconnect_origins.len() + 3);
        for origin in &self.preconnect_origins {
            if let Some(entry) = origin.link_header_entry() {
                entries.push(entry);
            }
        }
        if let Some(ref manifest) = self.manifest {
            let manifest_links = manifest.early_hints_link_header(&self.base_path);
            if !manifest_links.is_empty() {
                entries.push(manifest_links);
            }
        }
        entries.join(", ")
    }

    /// Returns `(raw_href, escaped_href, link_tag_html)` tuples for all `<link>` tags in order:
    /// `preconnect` origins first, then `modulepreload` / `.wasm` `preload` from `manifest`.
    #[must_use]
    pub fn head_link_entries(&self) -> Vec<(String, String, String)> {
        let mut entries = Vec::with_capacity(self.preconnect_origins.len() + 3);
        for origin in &self.preconnect_origins {
            let Some(canonical) = normalize_origin_url(&origin.origin) else {
                continue;
            };
            let Some(tag) = origin.head_link_tag() else {
                continue;
            };
            let escaped = escape_attr(&canonical);
            entries.push((canonical, escaped, tag));
        }
        if let Some(ref manifest) = self.manifest {
            entries.extend(manifest.head_preload_entries(&self.base_path));
        }
        entries
    }

    /// Renders the optional `<script type="speculationrules">` block for this plan.
    #[must_use]
    pub fn speculation_script_tag(&self) -> Option<String> {
        self.speculation.script_tag()
    }

    /// Renders all `<head>` boot tags (`preconnect`, `modulepreload`, `.wasm` `preload`, and
    /// `<script type="speculationrules">`) separated by newlines.
    #[must_use]
    pub fn head_html(&self) -> String {
        let mut lines: Vec<String> = self
            .head_link_entries()
            .into_iter()
            .map(|(_, _, tag)| tag)
            .collect();
        if let Some(spec) = self.speculation.script_tag() {
            lines.push(spec);
        }
        lines.join("\n")
    }
}

fn escape_script_json(json: &str) -> String {
    let mut out = String::with_capacity(json.len());
    for ch in json.chars() {
        match ch {
            '<' => out.push_str("\\u003c"),
            '>' => out.push_str("\\u003e"),
            _ => out.push(ch),
        }
    }
    out
}

fn normalize_origin_url(raw: &str) -> Option<String> {
    if contains_header_control_chars(raw) {
        return None;
    }
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let (scheme_raw, rest) = trimmed.split_once("://")?;
    let (scheme, default_port) = if scheme_raw.eq_ignore_ascii_case("http")
        || scheme_raw.eq_ignore_ascii_case("ws")
    {
        ("http", 80u16)
    } else if scheme_raw.eq_ignore_ascii_case("https") || scheme_raw.eq_ignore_ascii_case("wss") {
        ("https", 443u16)
    } else {
        return None;
    };

    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    if authority.is_empty()
        || authority.bytes().any(|b| {
            b <= 0x20 || b >= 0x7f || matches!(b, b'@' | b'<' | b'>' | b'"' | b'\'' | b'\\' | b',' | b';')
        })
    {
        return None;
    }

    let (host, port) = if let Some(after_open) = authority.strip_prefix('[') {
        let close = after_open.find(']')?;
        let ipv6_inner = &after_open[..close];
        let addr = ipv6_inner.parse::<std::net::Ipv6Addr>().ok()?;
        let host = format!("[{addr}]");
        let rem = &after_open[close + 1..];
        let port = parse_optional_port(rem)?;
        (host, port)
    } else {
        let (host_raw, port_rem) = match authority.find(':') {
            Some(idx) => (&authority[..idx], &authority[idx..]),
            None => (authority, ""),
        };
        if host_raw.is_empty()
            || host_raw.starts_with('.')
            || host_raw.starts_with('-')
            || host_raw.ends_with('-')
            || host_raw.contains("..")
            || !host_raw
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.')
        {
            return None;
        }
        let port = parse_optional_port(port_rem)?;
        (host_raw.to_ascii_lowercase(), port)
    };

    match port {
        Some(p) if p != default_port => Some(format!("{scheme}://{host}:{p}")),
        _ => Some(format!("{scheme}://{host}")),
    }
}

fn parse_optional_port(rem: &str) -> Option<Option<u16>> {
    if rem.is_empty() {
        return Some(None);
    }
    let digits = rem.strip_prefix(':')?;
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let port: u16 = digits.parse().ok()?;
    if port == 0 {
        return None;
    }
    Some(Some(port))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::manifest::{ASSET_MANIFEST_SCHEMA_VERSION, AssetRecord};

    fn sample_manifest() -> AssetManifest {
        AssetManifest {
            schema_version: ASSET_MANIFEST_SCHEMA_VERSION,
            entry: AssetRecord {
                path: "assets/app.112233445566.js".to_owned(),
                hash: "112233445566".to_owned(),
                raw_bytes: 1024,
                gz_bytes: None,
                br_bytes: None,
                integrity: None,
            },
            chunks: vec![AssetRecord {
                path: "assets/chunk.77889900aabb.js".to_owned(),
                hash: "77889900aabb".to_owned(),
                raw_bytes: 512,
                gz_bytes: None,
                br_bytes: None,
                integrity: None,
            }],
            wasm: Some(AssetRecord {
                path: "assets/app.aabbccddeeff.wasm".to_owned(),
                hash: "aabbccddeeff".to_owned(),
                raw_bytes: 4096,
                gz_bytes: None,
                br_bytes: None,
                integrity: None,
            }),
            assets: BTreeMap::new(),
            dictionaries: Vec::new(),
            fonts: Vec::new(),
        }
    }

    #[test]
    fn preconnect_origin_normalizes_schemes_ports_ipv6_same_origin_and_rejects_bad_urls() {
        assert_eq!(
            PreconnectOrigin::from_url("wss://API.Example.COM:443/ws?token=1", None),
            Some(PreconnectOrigin {
                origin: "https://api.example.com".to_owned(),
                crossorigin: true,
            })
        );
        assert_eq!(
            PreconnectOrigin::from_url("ws://localhost:8080/ws", None),
            Some(PreconnectOrigin {
                origin: "http://localhost:8080".to_owned(),
                crossorigin: true,
            })
        );
        assert_eq!(
            PreconnectOrigin::from_url("http://example.com:80/api", None),
            Some(PreconnectOrigin {
                origin: "http://example.com".to_owned(),
                crossorigin: true,
            })
        );
        assert_eq!(
            PreconnectOrigin::from_url("https://[::1]:8443/rpc", None),
            Some(PreconnectOrigin {
                origin: "https://[::1]:8443".to_owned(),
                crossorigin: true,
            })
        );
        // Same-origin skipped (including ws/https equivalence and default port stripping).
        assert_eq!(
            PreconnectOrigin::from_url(
                "wss://app.example.com:443/sync",
                Some("https://app.example.com/")
            ),
            None
        );
        // Relative, non-http(s)/ws(s), userinfo, control chars, invalid port all rejected.
        for bad in [
            "",
            "/rpc/users",
            "./api",
            "api.example.com",
            "ftp://files.example.com",
            "javascript:alert(1)",
            "https://user:pass@api.example.com",
            "https://api.example.com\r\nX-Evil: 1",
            "https://api.example.com:0",
            "https://api.example.com:99999",
            "https://api.example.com:abc",
            "https://bad host.com",
        ] {
            assert_eq!(PreconnectOrigin::from_url(bad, None), None, "expected None for {bad:?}");
        }
    }

    #[test]
    fn boot_plan_deduplicates_preconnect_and_orders_link_header_and_head_html() {
        let manifest = sample_manifest();
        let plan = WebBootPlan::from_manifest(&manifest, "/")
            .with_preconnect_url("wss://api.example.com:443/ws", None)
            .with_preconnect_url("https://api.example.com/v1", None)
            .with_preconnect_url("http://cdn.example.com:8080/assets", None);

        assert_eq!(plan.preconnect_origins.len(), 2);

        let link = plan.early_hints_link_header();
        assert_eq!(
            link,
            "<https://api.example.com>; rel=preconnect; crossorigin, \
             <http://cdn.example.com:8080>; rel=preconnect; crossorigin, \
             </assets/app.112233445566.js>; rel=modulepreload; crossorigin, \
             </assets/chunk.77889900aabb.js>; rel=modulepreload; crossorigin, \
             </assets/app.aabbccddeeff.wasm>; rel=preload; as=fetch; crossorigin"
        );

        let head = plan.head_html();
        let lines: Vec<&str> = head.lines().collect();
        assert_eq!(lines[0], "<link rel=\"preconnect\" href=\"https://api.example.com\" crossorigin>");
        assert_eq!(lines[1], "<link rel=\"preconnect\" href=\"http://cdn.example.com:8080\" crossorigin>");
        assert!(lines[2].starts_with("<link rel=\"modulepreload\" href=\"/assets/app.112233445566.js\""));
        assert!(lines[3].starts_with("<link rel=\"modulepreload\" href=\"/assets/chunk.77889900aabb.js\""));
        assert!(lines[4].starts_with("<link rel=\"preload\" href=\"/assets/app.aabbccddeeff.wasm\" as=\"fetch\""));
        assert_eq!(
            lines[5],
            r#"<script type="speculationrules">{"prefetch":[{"where":{"and":[{"href_matches":"/*"},{"not":{"href_matches":"/rpc/*"}},{"not":{"selector_matches":"[data-nv-hard-nav], [data-nv-hard-nav=\"true\"], [download], [rel~=nofollow]"}}]},"eagerness":"moderate"}]}</script>"#
        );
    }

    #[test]
    fn speculation_policy_escapes_script_breakout_and_supports_prerender_and_disabled() {
        assert_eq!(SpeculationPolicy::Disabled.script_tag(), None);

        let prerender = SpeculationPolicy::ModeratePrerender {
            exclude_paths: vec![
                "/logout".to_owned(),
                "/evil</script><script>alert(1)</script>".to_owned(),
                "/bad\r\npath".to_owned(),
            ],
        };
        let tag = prerender.script_tag().expect("prerender tag");
        assert!(tag.starts_with("<script type=\"speculationrules\">"));
        assert!(tag.ends_with("</script>"));
        assert!(!tag.contains("</script><script>"), "script breakout leaked: {tag}");
        assert!(tag.contains("\\u003c/script\\u003e"));
        assert!(!tag.contains("bad\r\npath"));
        assert!(tag.contains("\"/logout\""));

        // Payload inside `<script>` is still valid JSON.
        let inner = tag
            .strip_prefix("<script type=\"speculationrules\">")
            .unwrap()
            .strip_suffix("</script>")
            .unwrap();
        let parsed: serde_json::Value = serde_json::from_str(inner).expect("valid json");
        assert!(parsed["prerender"].is_array());
    }

    #[test]
    fn ipv6_validation_canonicalization_and_head_link_tag_validation() {
        // Canonical IPv6 normalization and deduplication.
        assert_eq!(
            PreconnectOrigin::from_url("https://[0:0:0:0:0:0:0:1]:443/api", None),
            Some(PreconnectOrigin {
                origin: "https://[::1]".to_owned(),
                crossorigin: true,
            })
        );
        let plan = WebBootPlan::new("/")
            .with_preconnect_url("https://[0:0:0:0:0:0:0:1]/a", None)
            .with_preconnect_url("https://[::1]/b", None);
        assert_eq!(plan.preconnect_origins.len(), 1);
        assert_eq!(plan.preconnect_origins[0].origin, "https://[::1]");

        // Invalid IPv6 literals are rejected.
        for bad in [
            "https://[:::]/",
            "https://[::1::2]/",
            "https://[]/",
            "https://[gggg]/",
        ] {
            assert_eq!(PreconnectOrigin::from_url(bad, None), None, "expected None for {bad:?}");
        }

        // Direct construction or Deserialize with invalid/non-HTTP(S) origin returns None in head_link_tag
        // and is skipped by head_link_entries().
        let mut raw_plan = WebBootPlan::new("/");
        for bad_origin in [
            "javascript:alert(1)",
            "ftp://files.example.com",
            "https://evil.example.com\r\nX-Bad: 1",
            "https://[:::]/",
        ] {
            let direct = PreconnectOrigin {
                origin: bad_origin.to_owned(),
                crossorigin: true,
            };
            assert_eq!(direct.head_link_tag(), None, "expected None for {bad_origin:?}");
            raw_plan.preconnect_origins.push(direct);
        }
        let deserialized: PreconnectOrigin =
            serde_json::from_str(r#"{"origin":"javascript:alert(1)","crossorigin":false}"#)
                .expect("deserialize");
        assert_eq!(deserialized.head_link_tag(), None);
        raw_plan.preconnect_origins.push(deserialized);
        assert!(raw_plan.head_link_entries().is_empty());
    }
}
