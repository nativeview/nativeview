//! Universal Web Boot Plan (`WebBootPlan`) shared by `nativeview-web-pack`, `nativeview-ssr`,
//! hosting adapters (`_headers`, `vercel.json`), and `nv serve --release`.
//!
//! Single-sources RFC 8288 `Link` Early Hints (`preconnect`, `modulepreload`, `.wasm` `preload`),
//! `<head>` link tags, `<script data-nv-early>` early-start fetches/sockets, and
//! `<script type="speculationrules">` so every HTML producer emits the same boot optimizations by
//! default.

mod early_start;
mod island;

use serde::{Deserialize, Serialize};

use crate::manifest::{AssetManifest, contains_header_control_chars, escape_attr, resolve_asset_url};

pub use self::early_start::{
    EarlyCacheMode, EarlyCredentials, EarlyFetchMethod, EarlyFetchSpec, EarlySyncSpec,
};
pub use self::island::{IslandAssetSpec, WebHydrationMode};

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
    /// Optional initial `fetch()` calls launched in `<head>` in parallel with WASM download.
    pub early_fetches: Vec<EarlyFetchSpec>,
    /// Optional `WebTransport` / `WebSocket` sync connection pre-opened in `<head>`.
    pub early_sync: Option<EarlySyncSpec>,
    /// Optional `<link rel="icon" ...>` URL (relative to `base_path`, root-relative, or absolute).
    pub favicon: Option<String>,
    /// Controls whether parent `manifest` and/or `islands` assets are preloaded.
    pub hydration_mode: WebHydrationMode,
    /// Optional mounted island bundles to preload alongside (or instead of) `manifest`.
    pub islands: Vec<IslandAssetSpec>,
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
            early_fetches: Vec::new(),
            early_sync: None,
            favicon: None,
            hydration_mode: WebHydrationMode::Full,
            islands: Vec::new(),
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
            early_fetches: Vec::new(),
            early_sync: None,
            favicon: None,
            hydration_mode: WebHydrationMode::Full,
            islands: Vec::new(),
        }
    }

    /// Creates a static-document boot plan ([`WebHydrationMode::Static`], no parent app manifest,
    /// keeping default [`SpeculationPolicy::ModeratePrefetch`]).
    #[must_use]
    pub fn static_document(base_path: impl Into<String>) -> Self {
        Self::new(base_path).with_hydration_mode(WebHydrationMode::Static)
    }

    /// Creates an islands-only boot plan ([`WebHydrationMode::IslandsOnly`], no parent app
    /// manifest, keeping default [`SpeculationPolicy::ModeratePrefetch`]).
    #[must_use]
    pub fn islands_only(base_path: impl Into<String>) -> Self {
        Self::new(base_path).with_hydration_mode(WebHydrationMode::IslandsOnly)
    }

    /// Builder: overrides the [`WebHydrationMode`].
    #[must_use]
    pub const fn with_hydration_mode(mut self, mode: WebHydrationMode) -> Self {
        self.hydration_mode = mode;
        self
    }

    /// Registers an [`IslandAssetSpec`] for `modulepreload` / `.wasm` `preload` and `103 Early Hints`.
    pub fn add_island(&mut self, spec: IslandAssetSpec) -> &mut Self {
        let js = spec.js_path.trim();
        if js.is_empty() || contains_header_control_chars(js) {
            return self;
        }
        if !self.islands.iter().any(|existing| existing == &spec) {
            self.islands.push(spec);
        }
        self
    }

    /// Builder: registers an [`IslandAssetSpec`].
    #[must_use]
    pub fn with_island(mut self, spec: IslandAssetSpec) -> Self {
        self.add_island(spec);
        self
    }

    /// Builder: registers an island derived from a packed [`AssetManifest`].
    #[must_use]
    pub fn with_island_manifest(mut self, manifest: &AssetManifest) -> Self {
        self.add_island(IslandAssetSpec::from_manifest(manifest));
        self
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

    /// Builder: sets an optional `<link rel="icon" ...>` URL. Blank or control-character URLs are ignored.
    #[must_use]
    pub fn with_favicon(mut self, href: impl Into<String>) -> Self {
        let raw = href.into();
        let trimmed = raw.trim();
        if !trimmed.is_empty() && !contains_header_control_chars(trimmed) {
            self.favicon = Some(trimmed.to_owned());
        }
        self
    }

    /// Registers an [`EarlyFetchSpec`] and automatically adds its cross-origin origin (if any) to
    /// `preconnect_origins`.
    pub fn add_early_fetch(&mut self, spec: EarlyFetchSpec) -> &mut Self {
        self.add_preconnect_url(&spec.url, None);
        self.early_fetches.push(spec);
        self
    }

    /// Builder: adds an [`EarlyFetchSpec`] and automatically registers its cross-origin preconnect.
    #[must_use]
    pub fn with_early_fetch(mut self, spec: EarlyFetchSpec) -> Self {
        self.add_early_fetch(spec);
        self
    }

    /// Builder: adds an early `GET` fetch for `url` (`Accept: application/cbor`,
    /// `credentials: "same-origin"`) and automatically registers its cross-origin preconnect.
    #[must_use]
    pub fn with_early_get_fetch(self, url: impl Into<String>) -> Self {
        self.with_early_fetch(EarlyFetchSpec::get(url))
    }

    /// Builder: adds an early `GET` RPC query matching `<base><prefix>/<proc_name>?q=<b64url>` and
    /// automatically registers its cross-origin preconnect.
    #[must_use]
    pub fn with_early_rpc_query(
        self,
        base_url: &str,
        rpc_prefix: &str,
        proc_name: &str,
        encoded_q_param: &str,
    ) -> Self {
        self.with_early_fetch(EarlyFetchSpec::rpc_query(
            base_url,
            rpc_prefix,
            proc_name,
            encoded_q_param,
        ))
    }

    /// Configures an [`EarlySyncSpec`] and automatically registers any cross-origin
    /// `webtransport_url` / `ws_url` origins in `preconnect_origins`.
    pub fn set_early_sync(&mut self, spec: EarlySyncSpec) -> &mut Self {
        if let Some(ref wt) = spec.webtransport_url {
            self.add_preconnect_url(wt, None);
        }
        if let Some(ref ws) = spec.ws_url {
            self.add_preconnect_url(ws, None);
        }
        self.early_sync = Some(spec);
        self
    }

    /// Builder: configures an [`EarlySyncSpec`] and automatically registers cross-origin preconnects.
    #[must_use]
    pub fn with_early_sync(mut self, spec: EarlySyncSpec) -> Self {
        self.set_early_sync(spec);
        self
    }

    /// Formats an RFC 8288 `Link` header combining `preconnect` origins first, followed by
    /// `modulepreload` for entry/chunks/islands and `preload; as=fetch; crossorigin` for `.wasm`
    /// according to [`WebBootPlan::hydration_mode`].
    #[must_use]
    pub fn early_hints_link_header(&self) -> String {
        let mut entries = Vec::with_capacity(
            self.preconnect_origins.len() + self.islands.len().saturating_mul(2) + 3,
        );
        for origin in &self.preconnect_origins {
            if let Some(entry) = origin.link_header_entry() {
                entries.push(entry);
            }
        }
        if let Some(ref manifest) = self.manifest {
            if self.hydration_mode == WebHydrationMode::Full {
                let manifest_links = manifest.early_hints_link_header(&self.base_path);
                if !manifest_links.is_empty() {
                    entries.push(manifest_links);
                }
            } else {
                for font in manifest.font_preloads(&self.base_path) {
                    entries.push(format!("<{}>; rel=preload; as=font; type={}; crossorigin", font.href, font.mime));
                }
            }
        }
        if matches!(
            self.hydration_mode,
            WebHydrationMode::Full | WebHydrationMode::IslandsOnly
        ) {
            for island in &self.islands {
                for entry in island.early_hints_link_entries(&self.base_path) {
                    if !entries
                        .iter()
                        .any(|e| e == &entry || e.split(", ").any(|part| part == entry))
                    {
                        entries.push(entry);
                    }
                }
            }
        }
        entries.join(", ")
    }

    /// Resolves `self.favicon` against `self.base_path` (preserving absolute, `./`, `//`, `data:`).
    #[must_use]
    pub fn resolved_favicon_href(&self) -> Option<String> {
        let trimmed = self.favicon.as_deref()?.trim();
        if trimmed.is_empty() || contains_header_control_chars(trimmed) {
            return None;
        }
        let passthrough = trimmed.get(..7).is_some_and(|p| p.eq_ignore_ascii_case("http://"))
            || trimmed.get(..8).is_some_and(|p| p.eq_ignore_ascii_case("https://"))
            || trimmed.starts_with("//") || trimmed.starts_with('/') || trimmed.starts_with("./")
            || trimmed.get(..5).is_some_and(|p| p.eq_ignore_ascii_case("data:"));
        Some(if passthrough { trimmed.to_owned() } else { resolve_asset_url(&self.base_path, trimmed) })
    }

    /// Returns `(raw_href, escaped_href, link_tag_html)` entries for registered islands when
    /// `hydration_mode` is [`WebHydrationMode::Full`] or [`WebHydrationMode::IslandsOnly`].
    #[must_use]
    pub fn island_head_link_entries(&self) -> Vec<(String, String, String)> {
        if self.hydration_mode == WebHydrationMode::Static || self.islands.is_empty() {
            return Vec::new();
        }
        let mut entries = Vec::with_capacity(self.islands.len().saturating_mul(2));
        for island in &self.islands {
            for entry in island.head_preload_entries(&self.base_path) {
                if !entries.iter().any(|(href, _, _)| href == &entry.0) {
                    entries.push(entry);
                }
            }
        }
        entries
    }

    /// Returns `(raw_href, escaped_href, link_tag_html)` tuples for all `<link>` tags in order:
    /// `preconnect` origins first, then `modulepreload` / `.wasm` `preload` from `manifest` and
    /// `islands` (respecting [`WebBootPlan::hydration_mode`]), then optional `favicon`.
    #[must_use]
    pub fn head_link_entries(&self) -> Vec<(String, String, String)> {
        let mut entries = Vec::with_capacity(
            self.preconnect_origins.len() + self.islands.len().saturating_mul(2) + 3,
        );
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
            if self.hydration_mode == WebHydrationMode::Full {
                entries.extend(manifest.head_preload_entries(&self.base_path));
            } else {
                for font in manifest.font_preloads(&self.base_path) {
                    let escaped = escape_attr(&font.href);
                    let tag = format!("<link rel=\"preload\" href=\"{escaped}\" as=\"font\" type=\"{}\" crossorigin>", font.mime);
                    entries.push((font.href, escaped, tag));
                }
            }
        }
        for entry in self.island_head_link_entries() {
            if !entries.iter().any(|(href, _, _)| href == &entry.0) {
                entries.push(entry);
            }
        }
        if let Some(href) = self.resolved_favicon_href() {
            let escaped = escape_attr(&href);
            let tag = match favicon_mime_type(&href) {
                Some(mime) => format!("<link rel=\"icon\" type=\"{mime}\" href=\"{escaped}\">"),
                None => format!("<link rel=\"icon\" href=\"{escaped}\">"),
            };
            entries.push((href, escaped, tag));
        }
        entries
    }

    /// Renders the optional `<script data-nv-early>` block when early fetches or early sync are
    /// configured.
    #[must_use]
    pub fn early_start_script_tag(&self) -> Option<String> {
        if self.early_fetches.is_empty() && self.early_sync.is_none() {
            return None;
        }
        early_start::render_early_start_script(&self.early_fetches, self.early_sync.as_ref())
    }

    /// Renders the optional `<script type="speculationrules">` block for this plan.
    #[must_use]
    pub fn speculation_script_tag(&self) -> Option<String> {
        self.speculation.script_tag()
    }

    /// Renders all `<head>` boot tags (`preconnect`, `modulepreload`, `.wasm` `preload`,
    /// `<script data-nv-early>`, and `<script type="speculationrules">`) separated by newlines.
    #[must_use]
    pub fn head_html(&self) -> String {
        let mut lines: Vec<String> = self
            .head_link_entries()
            .into_iter()
            .map(|(_, _, tag)| tag)
            .collect();
        if let Some(early) = self.early_start_script_tag() {
            lines.push(early);
        }
        if let Some(spec) = self.speculation.script_tag() {
            lines.push(spec);
        }
        lines.join("\n")
    }
}

fn favicon_mime_type(href: &str) -> Option<&'static str> {
    if href
        .get(..5)
        .is_some_and(|p| p.eq_ignore_ascii_case("data:"))
    {
        return None;
    }
    let path = href.split(['?', '#']).next().unwrap_or(href);
    let (_, ext) = path.rsplit_once('.')?;
    if ext.eq_ignore_ascii_case("svg") {
        Some("image/svg+xml")
    } else if ext.eq_ignore_ascii_case("png") {
        Some("image/png")
    } else if ext.eq_ignore_ascii_case("ico") {
        Some("image/x-icon")
    } else {
        None
    }
}

pub(crate) fn escape_script_json(json: &str) -> String {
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

pub(super) fn normalize_origin_url(raw: &str) -> Option<String> {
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
mod tests;
