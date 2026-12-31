//! Universal Web Boot Plan (`WebBootPlan`) shared by `nativeview-web-pack`, `nativeview-ssr`,
//! hosting adapters (`_headers`, `vercel.json`), and `nv serve --release`.
//!
//! Single-sources RFC 8288 `Link` Early Hints (`preconnect`, `modulepreload`, `.wasm` `preload`),
//! `<head>` link tags, `<script data-nv-early>` early-start fetches/sockets, and
//! `<script type="speculationrules">` so every HTML producer emits the same boot optimizations by
//! default.

mod adaptive;
mod chunks;
mod early_start;
mod image;
mod island;
mod island_loader;
mod policy;
mod soft_nav;
mod url;

use nativeview_codec::json::push_string;

use crate::manifest::{
    AssetManifest, contains_header_control_chars, escape_attr, format_link_target_uri,
    format_modulepreload_tag, format_wasm_preload_tag, resolve_asset_url,
};

pub use self::adaptive::{AdaptiveBootPolicy, DeviceTier};
pub use self::chunks::initial_chunks_statement;
pub use self::early_start::{
    EarlyCacheMode, EarlyCredentials, EarlyFetchMethod, EarlyFetchSpec, EarlySyncSpec,
};
pub use self::image::ImagePreloadSpec;
pub use self::island::{IslandAssetSpec, WebHydrationMode};
pub use self::island_loader::{IslandBootstrapOptions, render_island_bootstrap_script};
pub use self::policy::{PreconnectOrigin, SpeculationPolicy};
pub use self::soft_nav::SoftNavigationPolicy;
pub(crate) use self::url::{escape_script_json, format_nonce_attr, normalize_origin_url};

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
    /// Policy controlling the inline `<script data-nv-device-tier>` capability probe.
    pub adaptive_boot: AdaptiveBootPolicy,
    /// Optional server-side [`DeviceTier`] from HTTP Client Hints (`Constrained` disables
    /// speculation and skips non-critical manifest preloads).
    pub device_tier: Option<DeviceTier>,
    /// Route-scoped split chunk IDs mounted on Frame 0 for this page.
    pub initial_chunks: Vec<String>,
    /// Optional responsive LCP image `<link rel="preload" as="image" imagesrcset="...">` specs.
    pub image_preloads: Vec<ImagePreloadSpec>,
    /// Progressive client-side soft-navigation policy (defaults to [`SoftNavigationPolicy::Auto`]).
    pub soft_navigation: SoftNavigationPolicy,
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
            adaptive_boot: AdaptiveBootPolicy::default(),
            device_tier: None,
            initial_chunks: Vec::new(),
            image_preloads: Vec::new(),
            soft_navigation: SoftNavigationPolicy::Auto,
        }
    }

    /// Creates a boot plan backed by `manifest` under `base_path`, with default
    /// [`SpeculationPolicy::ModeratePrefetch`].
    #[must_use]
    pub fn from_manifest(manifest: &AssetManifest, base_path: impl Into<String>) -> Self {
        let mut plan = Self::new(base_path);
        plan.manifest = Some(manifest.clone());
        plan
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

    /// Registers one route-scoped initial split chunk ID to preload before Frame 0 hydration.
    pub fn add_initial_chunk(&mut self, chunk_id: &str) -> &mut Self {
        let trimmed = chunk_id.trim();
        if !trimmed.is_empty()
            && !contains_header_control_chars(trimmed)
            && !self.initial_chunks.iter().any(|c| c == trimmed)
        {
            self.initial_chunks.push(trimmed.to_owned());
        }
        self
    }

    /// Builder: registers route-scoped initial split chunk IDs mounted on this SSR route so only
    /// those chunks receive `<link rel="preload">` tags and pre-Frame-0 instantiation.
    #[must_use]
    pub fn with_initial_chunks(mut self, chunks: &[&str]) -> Self {
        for &chunk_id in chunks {
            self.add_initial_chunk(chunk_id);
        }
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

    /// Builder: sets an optional `<link rel="icon" ...>` URL (relative, `http(s)://`, or raster
    /// `data:image/*`). Blank, unsafe, or malformed URLs are ignored.
    #[must_use]
    pub fn with_favicon(mut self, href: impl Into<String>) -> Self {
        let raw = href.into();
        if nativeview_codec::web_url::is_safe_resource_url(&raw, true) {
            self.favicon = Some(raw.trim_matches(' ').to_owned());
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
                let manifest_links = manifest
                    .early_hints_link_header_filtered(&self.base_path, !self.is_constrained());
                if !manifest_links.is_empty() {
                    entries.push(manifest_links);
                }
                if !manifest.is_dual_engine() {
                    for chunk_id in &self.initial_chunks {
                        if let Some(rec) = manifest.wasm_chunks.get(chunk_id)
                            && let Some(uri) = format_link_target_uri(&self.base_path, &rec.path)
                        {
                            entries.push(format!("<{uri}>; rel=preload; as=fetch; crossorigin"));
                        } else if manifest.wasm.is_none()
                            && let Some(fb) = &manifest.js_fallback
                            && fb.is_esm_split()
                            && let Some(rec) = fb.chunks.get(chunk_id)
                            && let Some(uri) = format_link_target_uri(&self.base_path, &rec.path)
                        {
                            entries.push(format!("<{uri}>; rel=modulepreload; crossorigin"));
                        }
                    }
                }
            } else if !self.is_constrained() {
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

    /// Resolves `self.favicon` against `self.base_path` (preserving root-relative, `./`, `../`,
    /// `http(s)://`, and raster `data:image/*` URLs) and validates the resolved URL.
    #[must_use]
    pub fn resolved_favicon_href(&self) -> Option<String> {
        let raw = self.favicon.as_deref()?;
        if !nativeview_codec::web_url::is_safe_resource_url(raw, true) {
            return None;
        }
        let trimmed = raw.trim_matches(' ');
        let passthrough = trimmed.get(..7).is_some_and(|p| p.eq_ignore_ascii_case("http://"))
            || trimmed.get(..8).is_some_and(|p| p.eq_ignore_ascii_case("https://"))
            || trimmed.starts_with('/') || trimmed.starts_with("./") || trimmed.starts_with("../")
            || trimmed.get(..5).is_some_and(|p| p.eq_ignore_ascii_case("data:"));
        let resolved = if passthrough {
            trimmed.to_owned()
        } else {
            let base = self.base_path.trim_matches(' ');
            if !base.is_empty() && !nativeview_codec::web_url::is_safe_resource_url(&self.base_path, false) {
                return None;
            }
            resolve_asset_url(&self.base_path, trimmed)
        };
        nativeview_codec::web_url::is_safe_resource_url(&resolved, true).then_some(resolved)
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
                entries.extend(manifest.head_preload_entries(&self.base_path, !self.is_constrained()));
                if !manifest.is_dual_engine() {
                    for chunk_id in &self.initial_chunks {
                        if let Some(rec) = manifest.wasm_chunks.get(chunk_id) {
                            let entry = format_wasm_preload_tag(
                                &self.base_path,
                                &rec.path,
                                rec.integrity.as_deref(),
                            );
                            if !entries.iter().any(|(href, _, _)| href == &entry.0) {
                                entries.push(entry);
                            }
                        } else if manifest.wasm.is_none()
                            && let Some(fb) = &manifest.js_fallback
                            && fb.is_esm_split()
                            && let Some(rec) = fb.chunks.get(chunk_id)
                        {
                            let entry = format_modulepreload_tag(
                                &self.base_path,
                                &rec.path,
                                rec.integrity.as_deref(),
                            );
                            if !entries.iter().any(|(href, _, _)| href == &entry.0) {
                                entries.push(entry);
                            }
                        }
                    }
                    if manifest.wasm.is_none()
                        && let Some(fb) = &manifest.js_fallback
                        && fb.is_esm_split()
                    {
                        for rec in [&fb.shim, &fb.app] {
                            let entry = format_modulepreload_tag(
                                &self.base_path,
                                &rec.path,
                                rec.integrity.as_deref(),
                            );
                            if !entries.iter().any(|(href, _, _)| href == &entry.0) {
                                entries.push(entry);
                            }
                        }
                        let has_initial_js_chunk = self
                            .initial_chunks
                            .iter()
                            .any(|id| fb.chunks.contains_key(id.as_str()));
                        if has_initial_js_chunk && let Some(shared) = &fb.shared {
                            let entry = format_modulepreload_tag(
                                &self.base_path,
                                &shared.path,
                                shared.integrity.as_deref(),
                            );
                            if !entries.iter().any(|(href, _, _)| href == &entry.0) {
                                entries.push(entry);
                            }
                        }
                    }
                }
            } else if !self.is_constrained() {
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
        self.append_image_preload_entries(&mut entries);
        if let Some(href) = self.resolved_favicon_href() {
            let escaped = escape_attr(&href);
            let tag = match nativeview_codec::media_type::for_url(&href).filter(|m| m.starts_with("image/")) {
                Some(mime) => format!("<link rel=\"icon\" type=\"{mime}\" href=\"{escaped}\">"),
                None => format!("<link rel=\"icon\" href=\"{escaped}\">"),
            };
            entries.push((href, escaped, tag));
        }
        entries
    }

    /// Renders `<script data-nv-chunks>` declaring route-scoped initial split chunks on
    /// `document.__nvHost._initialChunks` so `init()` instantiates them before Frame 0 mounts.
    #[must_use]
    pub fn initial_chunks_script_tag(&self) -> Option<String> {
        if self.hydration_mode != WebHydrationMode::Full || self.initial_chunks.is_empty() {
            return None;
        }
        let active: Vec<&str> = match &self.manifest {
            Some(manifest) => self
                .initial_chunks
                .iter()
                .filter(|id| {
                    manifest.wasm_chunks.contains_key(id.as_str())
                        || manifest
                            .js_fallback
                            .as_ref()
                            .is_some_and(|fb| fb.chunks.contains_key(id.as_str()))
                })
                .map(String::as_str)
                .collect(),
            None => self.initial_chunks.iter().map(String::as_str).collect(),
        };
        (!active.is_empty()).then(|| {
            format!(
                "<script data-nv-chunks>{}</script>",
                initial_chunks_statement(&active)
            )
        })
    }

    /// Renders the optional `<script data-nv-early>` block when early fetches or early sync are
    /// configured.
    #[must_use]
    pub fn early_start_script_tag(&self) -> Option<String> {
        self.early_start_script_tag_with_nonce(None)
    }

    /// Renders the optional `<script data-nv-early [nonce="..."]>` block with an optional CSP
    /// `nonce` attribute when early fetches or early sync are configured.
    #[must_use]
    pub fn early_start_script_tag_with_nonce(&self, script_nonce: Option<&str>) -> Option<String> {
        if self.early_fetches.is_empty() && self.early_sync.is_none() {
            return None;
        }
        early_start::render_early_start_script(
            &self.early_fetches,
            self.early_sync.as_ref(),
            script_nonce,
        )
    }

    /// Renders the optional `<script type="speculationrules">` block for this plan.
    #[must_use]
    pub fn speculation_script_tag(&self) -> Option<String> {
        self.speculation_script_tag_with_nonce(None)
    }

    /// Renders the optional `<script type="speculationrules" [nonce="..."]>` block for this plan.
    #[must_use]
    pub fn speculation_script_tag_with_nonce(&self, script_nonce: Option<&str>) -> Option<String> {
        self.speculation.script_tag_with_nonce(script_nonce)
    }

    /// Renders `<script data-nv-wasm-preload>` for dual-engine bundles (`wasm` + `js_fallback`),
    /// injecting `modulepreload` / `.wasm` `preload` `<link>` tags at runtime ONLY when
    /// `typeof WebAssembly === "object"` so Lockdown Mode (`--jitless`) browsers fetch 0 bytes
    /// of `.wasm` while normal browsers still preload WASM in parallel before `<body>` parses.
    #[must_use]
    pub fn dual_wasm_preload_script_tag(&self) -> Option<String> {
        if self.hydration_mode != WebHydrationMode::Full {
            return None;
        }
        let manifest = self.manifest.as_ref()?;
        if !manifest.is_dual_engine() {
            return None;
        }
        let mut items = String::from("[");
        let mut count = 0usize;
        let mut push_item = |rel: &str, path: &str, integrity: Option<&str>| {
            let href = resolve_asset_url(&self.base_path, path);
            if count > 0 {
                items.push(',');
            }
            items.push('[');
            push_string(&mut items, rel);
            items.push(',');
            push_string(&mut items, &href);
            if let Some(sri) = integrity
                && !sri.is_empty()
            {
                items.push(',');
                push_string(&mut items, sri);
            }
            items.push(']');
            count += 1;
        };
        if !self.is_constrained() {
            for chunk in &manifest.chunks {
                push_item("modulepreload", &chunk.path, chunk.integrity.as_deref());
            }
        }
        if let Some(wasm) = &manifest.wasm {
            push_item("preload", &wasm.path, wasm.integrity.as_deref());
        }
        for chunk_id in &self.initial_chunks {
            if let Some(rec) = manifest.wasm_chunks.get(chunk_id) {
                push_item("preload", &rec.path, rec.integrity.as_deref());
            }
        }
        items.push(']');
        if count == 0 {
            return None;
        }
        let safe = escape_script_json(&items);
        Some(format!(
            "<script data-nv-wasm-preload>if(typeof WebAssembly===\"object\")for(const [r,h,i] of {safe}){{const k=document.createElement(\"link\");k.rel=r;k.href=h;if(r===\"preload\")k.as=\"fetch\";if(i)k.integrity=i;k.crossOrigin=\"anonymous\";document.head.appendChild(k);}}</script>"
        ))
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
        if let Some(wasm_preload) = self.dual_wasm_preload_script_tag() {
            lines.push(wasm_preload);
        }
        if let Some(chunks) = self.initial_chunks_script_tag() {
            lines.push(chunks);
        }
        if let Some(early) = self.early_start_script_tag() {
            lines.push(early);
        }
        if let Some(spec) = self.speculation.script_tag() {
            lines.push(spec);
        }
        if let Some(adaptive) = self.adaptive_boot_script_tag(None) {
            lines.push(adaptive);
        }
        lines.join("\n")
    }
}

#[cfg(test)]
mod tests;
