//! Configuration types (`SsrLocalPoolConfig`, `StreamPlan`, `SsrPageOptions`).

use core::time::Duration;
use crate::links::split_rfc8288_link_entries;

use http::StatusCode;
use nativeview_backend_web::{SsrPartitionMode, WebBackend, sanitize::is_safe_resource_url};
use nativeview_web_delivery::client_hints::ClientHintsSnapshot;
use nativeview_web_delivery::boot_plan::{
    AdaptiveBootPolicy, DeviceTier, EarlyFetchSpec, EarlySyncSpec, PreconnectOrigin,
    SoftNavigationPolicy, SpeculationPolicy, WebBootPlan, WebHydrationMode,
};
use nativeview_web_delivery::font::FontPreload;
use nativeview_web_delivery::manifest::{AssetManifest, resolve_asset_url};

/// Default hard ceiling for the entire streaming SSR response (5 seconds).
pub const DEFAULT_TOTAL_DEADLINE: Duration = Duration::from_secs(5);

/// Default proxy/CDN keepalive HTML comment cadence (15 seconds).
pub const DEFAULT_KEEPALIVE_INTERVAL: Duration = Duration::from_secs(15);

/// Default bounded chunk channel capacity between the `LocalSet` producer and Hyper's `ChannelBody`.
pub const DEFAULT_CHANNEL_CAPACITY: usize = 16;

/// Default bounded pending-request queue depth per dedicated SSR worker thread.
pub const DEFAULT_QUEUE_CAPACITY_PER_WORKER: usize = 64;

/// Default maximum automatic SSR worker count when `worker_count` is not overridden.
pub const MAX_DEFAULT_WORKERS: usize = 16;

/// Response headers applied on the adaptive 0-suspense buffered Light-DOM fast path.
pub const FAST_PATH_HTTP_HEADERS: [(&str, &str); 4] = [
    ("Content-Type", "text/html; charset=utf-8"),
    ("Cache-Control", "private, no-store, no-transform"),
    ("Vary", "Cookie, Authorization"),
    ("X-Content-Type-Options", "nosniff"),
];

/// Configuration for the Tokio `LocalSet` SSR worker pool (`SsrLocalPool`, `feature = "hyper"`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SsrLocalPoolConfig {
    /// Number of dedicated OS worker threads running single-threaded Tokio `LocalSet` runtimes.
    /// Defaults to `available_parallelism().clamp(1, 16)`.
    pub worker_count: usize,
    /// Maximum queued + actively streaming renders per worker before
    /// [`crate::SsrError::PoolOverloaded`] (a render holds its slot until it completes, hits
    /// `total_deadline`, or the client disconnects).
    pub queue_capacity_per_worker: usize,
}

impl Default for SsrLocalPoolConfig {
    fn default() -> Self {
        let worker_count = std::thread::available_parallelism()
            .map_or(1, |n| n.get())
            .clamp(1, MAX_DEFAULT_WORKERS);
        Self {
            worker_count,
            queue_capacity_per_worker: DEFAULT_QUEUE_CAPACITY_PER_WORKER,
        }
    }
}

impl SsrLocalPoolConfig {
    /// Sets the number of dedicated `LocalSet` OS worker threads (clamped to `>= 1`).
    #[inline]
    pub fn with_worker_count(mut self, worker_count: usize) -> Self {
        self.worker_count = worker_count.max(1);
        self
    }

    /// Sets the maximum queued + active renders per worker before returning `PoolOverloaded`.
    #[inline]
    pub fn with_queue_capacity_per_worker(mut self, capacity: usize) -> Self {
        self.queue_capacity_per_worker = capacity.max(1);
        self
    }
}

/// Streaming timing and backpressure budget for streaming SSR renders.
///
/// # Examples
///
/// ```rust
/// use core::time::Duration;
/// use nativeview_ssr::StreamPlan;
///
/// let plan = StreamPlan::new()
///     .with_total_deadline(Duration::from_secs(3))
///     .with_keepalive_interval(Duration::from_secs(10))
///     .with_channel_capacity(8);
/// assert_eq!(plan.channel_capacity, 8);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StreamPlan {
    /// Maximum wall-clock time spent waiting for pending suspense slots after the shell flushes.
    /// When exceeded, the server emits `<template data-nv-stream-end></template>` cleanly so the
    /// client recovers remaining pending slots via `QueryClient::finish_ssr_stream()`.
    pub total_deadline: Duration,
    /// Interval between `<!-- nv-keepalive -->\n` proxy heartbeats (`Duration::ZERO` disables
    /// keepalive comments).
    pub keepalive_interval: Duration,
    /// Bounded `mpsc::channel<Bytes>` capacity feeding Hyper's `ChannelBody` (`feature = "hyper"`).
    pub channel_capacity: usize,
}

impl Default for StreamPlan {
    fn default() -> Self {
        Self {
            total_deadline: DEFAULT_TOTAL_DEADLINE,
            keepalive_interval: DEFAULT_KEEPALIVE_INTERVAL,
            channel_capacity: DEFAULT_CHANNEL_CAPACITY,
        }
    }
}

impl StreamPlan {
    /// Creates a [`StreamPlan`] initialized with default deadlines and channel capacity.
    #[inline]
    pub fn new() -> Self {
        Self::default()
    }

    /// Overrides the wall-clock streaming deadline before closing the stream cleanly.
    #[inline]
    pub fn with_total_deadline(mut self, total_deadline: Duration) -> Self {
        self.total_deadline = total_deadline;
        self
    }

    /// Overrides the proxy keepalive comment interval (`Duration::ZERO` disables keepalives).
    #[inline]
    pub fn with_keepalive_interval(mut self, keepalive_interval: Duration) -> Self {
        self.keepalive_interval = keepalive_interval;
        self
    }

    /// Overrides the bounded chunk channel capacity feeding Hyper's `ChannelBody` (clamped `>= 1`).
    #[inline]
    pub fn with_channel_capacity(mut self, channel_capacity: usize) -> Self {
        self.channel_capacity = channel_capacity.max(1);
        self
    }
}

/// Per-request HTML document, CSP nonce, asset preloading, and status options for SSR renders.
#[derive(Debug, Clone)]
pub struct SsrPageOptions {
    /// Escaped document head metadata and root attributes.
    pub head: crate::DocumentHead,
    /// Initial response edits cloned per render.
    pub response: nativeview_server::ResponseEdits,
    /// Builds the per-request [`WebBackend`] on the `LocalSet` worker (where `!Send` backends
    /// live). Register the app's `WebTableSystem` plugins here (e.g. semantic HTML, canvas) so
    /// streaming SSR emits the same tags as the client.
    pub web_backend: fn() -> WebBackend,
    /// Document `<title>` text (HTML-escaped automatically).
    pub title: String,
    /// Optional `<html lang="...">` BCP 47 language tag.
    pub lang: Option<String>,
    /// Optional `<meta name="description" content="...">` summary.
    pub description: Option<String>,
    /// Optional `<link rel="icon" ...>` URL (e.g. `"/favicon.svg"`).
    pub favicon: Option<String>,
    /// Optional raw HTML fragment injected into `<head>`.
    pub head_extra: Option<String>,
    /// External `<link rel="stylesheet" href="...">` URLs emitted in `<head>`.
    pub stylesheet_links: Vec<String>,
    /// Optional raw HTML fragment appended near the end of `<body>`.
    pub body_scripts: Option<String>,
    /// Optional per-request CSP `nonce` stamped onto every emitted `<style>` tag.
    pub style_nonce: Option<String>,
    /// Optional ES module URL preloaded via `<link rel="modulepreload" href="...">` in `<head>`.
    pub modulepreload_src: Option<String>,
    /// Additional ES module chunk URLs preloaded via `<link rel="modulepreload" href="...">` in `<head>`.
    pub extra_modulepreload_srcs: Vec<String>,
    /// Optional `.wasm` binary URL preloaded via `<link rel="preload" href="..." as="fetch" crossorigin>` in `<head>`.
    pub wasm_preload_src: Option<String>,
    /// Critical external font preloads emitted as `<link rel="preload" as="font" ... fetchpriority="high">` in `<head>`.
    pub font_preloads: Vec<FontPreload>,
    /// Optional `@font-face` CSS emitted inside `<style data-nv-fonts>` (with `style_nonce` when configured).
    pub font_face_css: Option<String>,
    /// Optional RFC 8288 `Link` header value emitted on HTTP responses (and usable for `103 Early Hints`).
    pub early_hints_link: Option<String>,
    /// Explicit caller-provided RFC 8288 `Link` entries preserved across `boot_plan` updates.
    custom_early_hints_link: Option<String>,
    /// Optional universal [`WebBootPlan`] controlling `preconnect` origins, manifest preloads,
    /// `Link` Early Hints, and `<script type="speculationrules">`.
    pub boot_plan: Option<WebBootPlan>,
    /// Optional ES module URL emitted as `<script type="module" async src="..."></script>`
    /// strictly after `seq=0` query hydration ack (or `<template data-nv-stream-end>` on fast path).
    pub async_boot_src: Option<String>,
    /// Opt-in pre-hydration inline event replay snippet (`false` by default for strict
    /// zero-inline-JS CSP). Enabling it emits an inline `<script data-nv-replay>`, which a strict
    /// CSP blocks unless `script-src` allows it (its hash or a per-request nonce, or a relaxed
    /// `'unsafe-inline'`).
    pub enable_event_replay: bool,
    /// Document hydration mode (defaults to [`WebHydrationMode::Full`]). Selecting
    /// [`WebHydrationMode::IslandsOnly`] or [`WebHydrationMode::Static`] skips parent app preloads
    /// and disables parent `#app` event replay automatically.
    pub hydration_mode: WebHydrationMode,
    /// Progressive client-side soft-navigation policy (defaults to [`SoftNavigationPolicy::Auto`]).
    pub soft_navigation: SoftNavigationPolicy,
    /// Automatic boundary partitioning mode for SSR HTML emission (defaults to [`SsrPartitionMode::Full`]).
    /// Setting [`SsrPartitionMode::Auto`] strips hydration markers from static outer subtrees and
    /// marks only minimal interactive roots; [`SsrPartitionMode::Static`] emits pure static HTML.
    pub island_mode: SsrPartitionMode,
    /// Optional server-side [`DeviceTier`] from HTTP Client Hints.
    pub device_tier: Option<DeviceTier>,
    /// Optional caller-configured [`AdaptiveBootPolicy`] preserved across `boot_plan` updates.
    adaptive_boot: Option<AdaptiveBootPolicy>,
    /// HTTP response status code (defaults to `200 OK`).
    pub status: StatusCode,
    /// Render and hydration policy for this route.
    pub delivery: crate::RouteDelivery,
    /// Prebuilt document for a static route.
    pub(crate) generated: Option<bytes::Bytes>,
}

#[inline]
fn non_empty(value: impl Into<String>) -> Option<String> {
    let s = value.into();
    (!s.is_empty()).then_some(s)
}

impl SsrPageOptions {
    /// `web_backend` is mandatory: a bare `WebBackend::new` silently drops every plugin tag
    /// (`<form>` from `HtmlForm`, semantic HTML, canvas), so streaming SSR would diverge from
    /// the client and skip `<form>` placement hygiene.
    #[inline]
    pub fn new(title: impl Into<String>, web_backend: fn() -> WebBackend) -> Self {
        Self {
            head: Default::default(),
            response: Default::default(),
            web_backend,
            title: title.into(),
            lang: None,
            description: None,
            favicon: None,
            head_extra: None,
            stylesheet_links: Vec::new(),
            body_scripts: None,
            style_nonce: None,
            modulepreload_src: None,
            extra_modulepreload_srcs: Vec::new(),
            wasm_preload_src: None,
            font_preloads: Vec::new(),
            font_face_css: None,
            early_hints_link: None,
            custom_early_hints_link: None,
            boot_plan: None,
            async_boot_src: None,
            enable_event_replay: false,
            hydration_mode: WebHydrationMode::Full,
            soft_navigation: SoftNavigationPolicy::Auto,
            island_mode: SsrPartitionMode::Full,
            device_tier: None,
            adaptive_boot: None,
            status: StatusCode::OK,
            delivery: crate::RouteDelivery::default(),
            generated: None,
        }
    }

    /// Replaces the document `<title>`.
    pub fn with_title(mut self, title: impl Into<String>) -> Self {
        self.generated = None;
        self.title = title.into();
        self
    }

    /// Sets the `<html lang="...">` attribute (empty strings clear it).
    pub fn with_lang(mut self, lang: impl Into<String>) -> Self {
        self.generated = None;
        self.lang = non_empty(lang);
        self
    }

    /// Sets the `<meta name="description">` content (empty strings clear it).
    pub fn with_description(mut self, description: impl Into<String>) -> Self {
        self.generated = None;
        self.description = non_empty(description);
        self
    }

    /// Sets an optional `<link rel="icon" ...>` URL (relative, `http(s)://`, or raster
    /// `data:image/*`). Blank, unsafe, or malformed URLs are ignored.
    pub fn with_favicon(mut self, href: impl Into<String>) -> Self {
        self.generated = None;
        let raw = href.into();
        self.favicon = is_safe_resource_url(&raw, true).then(|| raw.trim_matches(' ').to_owned());
        if let Some(ref mut plan) = self.boot_plan {
            plan.favicon = self.favicon.clone();
            self.favicon = plan.resolved_favicon_href().filter(|u| is_safe_resource_url(u, true));
        }
        self
    }

    /// Sets the document [`WebHydrationMode`] (forwarded into [`Self::boot_plan`] when configured
    /// and into SSR document rendering). Selecting [`WebHydrationMode::IslandsOnly`] or
    /// [`WebHydrationMode::Static`] clears parent manifest boot/preload URLs and disables parent
    /// `#app` event replay.
    pub fn with_hydration_mode(mut self, mode: WebHydrationMode) -> Self {
        self.generated = None;
        self.hydration_mode = mode;
        if let Some(ref mut plan) = self.boot_plan {
            plan.hydration_mode = mode;
        }
        self.sync_manifest_preloads();
        self.refresh_early_hints_link();
        self
    }

    /// Configures automatic island boundary discovery and static-stripped SSR HTML emission.
    /// Selecting [`SsrPartitionMode::Static`] also sets `hydration_mode` to [`WebHydrationMode::Static`].
    pub fn with_island_mode(mut self, mode: SsrPartitionMode) -> Self {
        self.generated = None;
        self.island_mode = mode;
        if mode == SsrPartitionMode::Static {
            return self.with_hydration_mode(WebHydrationMode::Static);
        }
        self
    }

    fn sync_manifest_preloads(&mut self) {
        let constrained = self.device_tier == Some(DeviceTier::Constrained);
        if self.hydration_mode == WebHydrationMode::Full
            && let Some(ref plan) = self.boot_plan
            && let Some(ref manifest) = plan.manifest
        {
            let entry_url = manifest.entry_url(&plan.base_path);
            self.modulepreload_src = non_empty(entry_url.clone());
            self.extra_modulepreload_srcs = if constrained {
                Vec::new()
            } else {
                manifest
                    .chunks
                    .iter()
                    .map(|chunk| resolve_asset_url(&plan.base_path, &chunk.path))
                    .collect()
            };
            self.wasm_preload_src = manifest.wasm_url(&plan.base_path).and_then(non_empty);
            self.async_boot_src = non_empty(entry_url);
        } else if self.hydration_mode != WebHydrationMode::Full {
            self.modulepreload_src = None;
            self.extra_modulepreload_srcs.clear();
            self.wasm_preload_src = None;
            self.async_boot_src = None;
        }
        if let Some(ref plan) = self.boot_plan
            && let Some(ref manifest) = plan.manifest
        {
            self.font_preloads = if constrained {
                Vec::new()
            } else {
                manifest.font_preloads(&plan.base_path)
            };
            self.font_face_css = manifest.font_face_css(&plan.base_path);
        }
    }

    /// Sets additional trusted HTML injected into `<head>`.
    pub fn with_head_extra(mut self, head_extra: impl Into<String>) -> Self {
        self.generated = None;
        self.head_extra = non_empty(head_extra);
        self
    }

    /// Appends a single external stylesheet URL emitted as `<link rel="stylesheet">`.
    pub fn with_stylesheet_link(mut self, href: impl Into<String>) -> Self {
        self.generated = None;
        let href = href.into();
        if !href.trim().is_empty() {
            self.stylesheet_links.push(href);
        }
        self
    }

    /// Appends multiple external stylesheet URLs in order.
    pub fn with_stylesheet_links(
        mut self,
        links: impl IntoIterator<Item = impl Into<String>>,
    ) -> Self {
        self.generated = None;
        for link in links {
            self = self.with_stylesheet_link(link);
        }
        self
    }

    /// Sets additional trusted HTML appended after boot scripts in `<body>`.
    pub fn with_body_scripts(mut self, body_scripts: impl Into<String>) -> Self {
        self.generated = None;
        self.body_scripts = non_empty(body_scripts);
        self
    }

    /// Sets the per-request CSP `nonce` applied to emitted `<style>` elements.
    pub fn with_style_nonce(mut self, nonce: impl Into<String>) -> Self {
        self.generated = None;
        self.style_nonce = non_empty(nonce);
        self
    }

    /// Sets the ES module URL emitted as `<link rel="modulepreload">` in `<head>`.
    pub fn with_modulepreload_src(mut self, src: impl Into<String>) -> Self {
        self.generated = None;
        self.modulepreload_src = non_empty(src);
        self
    }

    /// Sets the `.wasm` URL emitted as `<link rel="preload" as="fetch" crossorigin>` in `<head>`.
    pub fn with_wasm_preload_src(mut self, src: impl Into<String>) -> Self {
        self.generated = None;
        self.wasm_preload_src = non_empty(src);
        self
    }

    /// Sets the RFC 8288 `Link` header value emitted on HTTP responses (`103 Early Hints` / `200 OK`).
    ///
    /// Explicit custom entries are preserved and merged cleanly with any manifest or preconnect
    /// entries derived from [`WebBootPlan`].
    pub fn with_early_hints_link(mut self, link: impl Into<String>) -> Self {
        self.generated = None;
        self.custom_early_hints_link = non_empty(link);
        self.refresh_early_hints_link();
        self
    }

    /// Configures this page from a universal [`WebBootPlan`], populating preconnect origins,
    /// manifest `modulepreload` / `.wasm` `preload` / font preloads / `@font-face` CSS /
    /// `async_boot_src`, `early_hints_link`, `favicon`, `hydration_mode`, and
    /// `<script type="speculationrules">`.
    pub fn with_boot_plan(mut self, mut plan: WebBootPlan) -> Self {
        self.generated = None;
        self.hydration_mode = plan.hydration_mode;
        self.soft_navigation = plan.soft_navigation;
        if let Some(tier) = plan.device_tier {
            self.device_tier = Some(tier);
        } else if let Some(tier) = self.device_tier {
            plan.apply_device_tier(tier);
        }
        if let Some(policy) = self.adaptive_boot {
            plan.adaptive_boot = policy;
        }
        if let Some(resolved) = plan.resolved_favicon_href().filter(|u| is_safe_resource_url(u, true)) {
            self.favicon = Some(resolved);
        } else if self.favicon.is_some() {
            plan.favicon = self.favicon.clone();
            self.favicon = plan.resolved_favicon_href().filter(|u| is_safe_resource_url(u, true));
        }
        self.boot_plan = Some(plan);
        self.sync_manifest_preloads();
        self.refresh_early_hints_link();
        self
    }

    /// Parses and adds a preconnect origin from `url` (skipping relative, invalid, or same-origin
    /// URLs), emitting `<link rel="preconnect">` in `<head>` and `rel=preconnect` in `Link` Early Hints.
    pub fn with_preconnect_url(mut self, url: &str, page_origin: Option<&str>) -> Self {
        self.generated = None;
        let plan = self.boot_plan.get_or_insert_with(|| WebBootPlan::new("/"));
        plan.add_preconnect_url(url, page_origin);
        self.refresh_early_hints_link();
        self
    }

    /// Adds a [`PreconnectOrigin`] to this page's [`WebBootPlan`].
    pub fn with_preconnect_origin(mut self, origin: PreconnectOrigin) -> Self {
        self.generated = None;
        let plan = self.boot_plan.get_or_insert_with(|| WebBootPlan::new("/"));
        plan.add_preconnect_origin(origin);
        self.refresh_early_hints_link();
        self
    }

    /// Sets the [`SpeculationPolicy`] emitted as `<script type="speculationrules">` in `<head>`.
    pub fn with_speculation(mut self, speculation: SpeculationPolicy) -> Self {
        self.generated = None;
        let plan = self.boot_plan.get_or_insert_with(|| WebBootPlan::new("/"));
        plan.speculation = speculation;
        self
    }

    /// Sets the [`AdaptiveBootPolicy`] controlling `<script data-nv-device-tier>` in `<head>`.
    pub fn with_adaptive_boot(mut self, policy: AdaptiveBootPolicy) -> Self {
        self.generated = None;
        self.adaptive_boot = Some(policy);
        if let Some(ref mut plan) = self.boot_plan {
            plan.adaptive_boot = policy;
        }
        self
    }

    /// Adapts this page's [`WebBootPlan`] for a server-determined [`DeviceTier`].
    pub fn with_device_tier(mut self, tier: DeviceTier) -> Self {
        self.generated = None;
        self.device_tier = Some(tier);
        if let Some(ref mut plan) = self.boot_plan {
            plan.apply_device_tier(tier);
        }
        self.sync_manifest_preloads();
        if tier == DeviceTier::Constrained {
            self.extra_modulepreload_srcs.clear();
            self.font_preloads.clear();
        }
        self.refresh_early_hints_link();
        self
    }

    /// Adapts this page's [`WebBootPlan`] from parsed HTTP [`ClientHintsSnapshot`].
    pub fn with_client_hints(self, hints: &ClientHintsSnapshot) -> Self {
        self.with_device_tier(hints.device_tier())
    }

    /// Adds an [`EarlyFetchSpec`] emitted in `<script data-nv-early>` in `<head>` (and
    /// automatically registers its cross-origin origin in `preconnect` / `Link` Early Hints).
    pub fn with_early_fetch(mut self, spec: EarlyFetchSpec) -> Self {
        self.generated = None;
        let plan = self.boot_plan.get_or_insert_with(|| WebBootPlan::new("/"));
        plan.add_early_fetch(spec);
        self.refresh_early_hints_link();
        self
    }

    /// Adds an early `GET` fetch URL emitted in `<script data-nv-early>` in `<head>`.
    pub fn with_early_get_fetch(self, url: impl Into<String>) -> Self {
        self.with_early_fetch(EarlyFetchSpec::get(url))
    }

    /// Adds an early `GET` RPC query (`<base><prefix>/<proc_name>?q=<b64url>`) emitted in
    /// `<script data-nv-early>` in `<head>`.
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

    /// Configures an [`EarlySyncSpec`] emitted in `<script data-nv-early>` in `<head>` (and
    /// automatically registers cross-origin sync origins in `preconnect` / `Link` Early Hints).
    pub fn with_early_sync(mut self, spec: EarlySyncSpec) -> Self {
        self.generated = None;
        let plan = self.boot_plan.get_or_insert_with(|| WebBootPlan::new("/"));
        plan.set_early_sync(spec);
        self.refresh_early_hints_link();
        self
    }

    /// Populates `modulepreload_src`, chunk preloads, `wasm_preload_src`, `async_boot_src`,
    /// `early_hints_link`, and default `ModeratePrefetch` speculation rules directly from a packed
    /// [`AssetManifest`] under `base_path` (e.g. `"/"`), preserving any previously configured
    /// preconnect origins, early fetches/sync, or speculation policy.
    pub fn with_asset_manifest(mut self, manifest: &AssetManifest, base_path: &str) -> Self {
        self.generated = None;
        let mut plan = WebBootPlan::from_manifest(manifest, base_path);
        if let Some(prev) = self.boot_plan.take() {
            for origin in prev.preconnect_origins {
                plan.add_preconnect_origin(origin);
            }
            for fetch in prev.early_fetches {
                plan.add_early_fetch(fetch);
            }
            if let Some(sync) = prev.early_sync {
                plan.set_early_sync(sync);
            }
            for island in prev.islands {
                plan.add_island(island);
            }
            plan.speculation = prev.speculation;
            plan.hydration_mode = prev.hydration_mode;
            plan.soft_navigation = prev.soft_navigation;
            plan.favicon = prev.favicon;
            plan.adaptive_boot = prev.adaptive_boot;
            if let Some(tier) = prev.device_tier.or(self.device_tier) {
                plan.apply_device_tier(tier);
            }
        } else {
            plan.hydration_mode = self.hydration_mode;
            plan.soft_navigation = self.soft_navigation;
            plan.favicon = self.favicon.clone();
            if let Some(tier) = self.device_tier {
                plan.apply_device_tier(tier);
            }
        }
        self.with_boot_plan(plan)
    }

    fn refresh_early_hints_link(&mut self) {
        let plan_link = self
            .boot_plan
            .as_ref()
            .map(WebBootPlan::early_hints_link_header)
            .unwrap_or_default();
        let custom_link = self.custom_early_hints_link.as_deref().unwrap_or("");
        let mut entries: Vec<&str> = Vec::new();
        for part in split_rfc8288_link_entries(&plan_link)
            .into_iter()
            .chain(split_rfc8288_link_entries(custom_link))
        {
            if !entries.contains(&part) {
                entries.push(part);
            }
        }
        self.early_hints_link = non_empty(entries.join(", "));
    }

    /// Returns the configured RFC 8288 `Link` header value for HTTP `103 Early Hints` / response
    /// emission, if any.
    #[inline]
    pub fn early_hints_link_header(&self) -> Option<&str> {
        self.early_hints_link.as_deref()
    }

    /// Sets the ES module URL emitted as `<script type="module" async>` after `seq=0`.
    pub fn with_async_boot_src(mut self, src: impl Into<String>) -> Self {
        self.generated = None;
        self.async_boot_src = non_empty(src);
        self
    }

    /// Enables or disables the opt-in inline pre-hydration event replay snippet.
    pub fn with_enable_event_replay(mut self, enable: bool) -> Self {
        self.generated = None;
        self.enable_event_replay = enable;
        self
    }

    /// Overrides the HTTP response status code (defaults to `200 OK`).
    pub fn with_status(mut self, status: StatusCode) -> Self {
        self.generated = None;
        self.status = status;
        self
    }
}

#[cfg(test)]
#[path = "options_tests.rs"]
mod tests;
