//! Preconnect origin and Speculation Rules policies for [`super::WebBootPlan`].

use nativeview_codec::json::push_string;
use serde::{Deserialize, Serialize};

use crate::manifest::{contains_header_control_chars, escape_attr};

use super::{escape_script_json, format_nonce_attr, normalize_origin_url};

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
    /// Escapes `<`, `>`, `\u{2028}`, and `\u{2029}` inside the JSON payload so `</script>` or
    /// `<!--` breakouts are impossible even with arbitrary `exclude_paths`.
    #[must_use]
    pub fn script_tag(&self) -> Option<String> {
        self.script_tag_with_nonce(None)
    }

    /// Renders `<script type="speculationrules" [nonce="..."]>...</script>`, or `None` when
    /// disabled, attaching an escaped CSP `nonce` attribute when provided.
    #[must_use]
    pub fn script_tag_with_nonce(&self, script_nonce: Option<&str>) -> Option<String> {
        let mut selector_json = String::new();
        push_string(&mut selector_json, SPECULATION_EXCLUDE_SELECTOR);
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
                    let mut clause = String::from(r#"{"not":{"href_matches":"#);
                    push_string(&mut clause, trimmed);
                    clause.push_str("}}");
                    clauses.push(clause);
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
        let nonce_attr = format_nonce_attr(script_nonce);
        Some(format!(
            "<script type=\"speculationrules\"{nonce_attr}>{safe_json}</script>"
        ))
    }
}
