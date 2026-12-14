//! Configuration types (`SsrLocalPoolConfig`, `StreamPlan`, `SsrPageOptions`).

use core::time::Duration;

use http::StatusCode;
use nativeview_backend_web::WebBackend;
use nativeview_web_pack::font::FontPreload;
use nativeview_web_pack::manifest::{AssetManifest, resolve_asset_url};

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
    /// Optional ES module URL emitted as `<script type="module" async src="..."></script>`
    /// strictly after `seq=0` query hydration ack (or `<template data-nv-stream-end>` on fast path).
    pub async_boot_src: Option<String>,
    /// Opt-in pre-hydration inline event replay snippet (`false` by default for strict
    /// zero-inline-JS CSP). Enabling it emits an inline `<script data-nv-replay>`, which a strict
    /// CSP blocks unless `script-src` allows it (its hash or a per-request nonce, or a relaxed
    /// `'unsafe-inline'`).
    pub enable_event_replay: bool,
    /// HTTP response status code (defaults to `200 OK`).
    pub status: StatusCode,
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
            web_backend,
            title: title.into(),
            lang: None,
            description: None,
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
            async_boot_src: None,
            enable_event_replay: false,
            status: StatusCode::OK,
        }
    }

    /// Replaces the document `<title>`.
    #[inline]
    pub fn with_title(mut self, title: impl Into<String>) -> Self {
        self.title = title.into();
        self
    }

    /// Sets the `<html lang="...">` attribute (empty strings clear it).
    #[inline]
    pub fn with_lang(mut self, lang: impl Into<String>) -> Self {
        self.lang = non_empty(lang);
        self
    }

    /// Sets the `<meta name="description">` content (empty strings clear it).
    #[inline]
    pub fn with_description(mut self, description: impl Into<String>) -> Self {
        self.description = non_empty(description);
        self
    }

    /// Sets additional trusted HTML injected into `<head>`.
    #[inline]
    pub fn with_head_extra(mut self, head_extra: impl Into<String>) -> Self {
        self.head_extra = non_empty(head_extra);
        self
    }

    /// Appends a single external stylesheet URL emitted as `<link rel="stylesheet">`.
    #[inline]
    pub fn with_stylesheet_link(mut self, href: impl Into<String>) -> Self {
        let href = href.into();
        if !href.trim().is_empty() {
            self.stylesheet_links.push(href);
        }
        self
    }

    /// Appends multiple external stylesheet URLs in order.
    #[inline]
    pub fn with_stylesheet_links(
        mut self,
        links: impl IntoIterator<Item = impl Into<String>>,
    ) -> Self {
        for link in links {
            self = self.with_stylesheet_link(link);
        }
        self
    }

    /// Sets additional trusted HTML appended after boot scripts in `<body>`.
    #[inline]
    pub fn with_body_scripts(mut self, body_scripts: impl Into<String>) -> Self {
        self.body_scripts = non_empty(body_scripts);
        self
    }

    /// Sets the per-request CSP `nonce` applied to emitted `<style>` elements.
    #[inline]
    pub fn with_style_nonce(mut self, nonce: impl Into<String>) -> Self {
        self.style_nonce = non_empty(nonce);
        self
    }

    /// Sets the ES module URL emitted as `<link rel="modulepreload">` in `<head>`.
    #[inline]
    pub fn with_modulepreload_src(mut self, src: impl Into<String>) -> Self {
        self.modulepreload_src = non_empty(src);
        self
    }

    /// Sets the `.wasm` URL emitted as `<link rel="preload" as="fetch" crossorigin>` in `<head>`.
    #[inline]
    pub fn with_wasm_preload_src(mut self, src: impl Into<String>) -> Self {
        self.wasm_preload_src = non_empty(src);
        self
    }

    /// Sets the RFC 8288 `Link` header value emitted on HTTP responses (`103 Early Hints` / `200 OK`).
    #[inline]
    pub fn with_early_hints_link(mut self, link: impl Into<String>) -> Self {
        self.early_hints_link = non_empty(link);
        self
    }

    /// Populates `modulepreload_src`, chunk preloads, `wasm_preload_src`, `async_boot_src`, and
    /// `early_hints_link` directly from a packed [`AssetManifest`] under `base_path` (e.g. `"/"`).
    pub fn with_asset_manifest(mut self, manifest: &AssetManifest, base_path: &str) -> Self {
        let entry_url = manifest.entry_url(base_path);
        self.modulepreload_src = non_empty(entry_url.clone());
        self.extra_modulepreload_srcs = manifest
            .chunks
            .iter()
            .map(|chunk| resolve_asset_url(base_path, &chunk.path))
            .collect();
        self.wasm_preload_src = manifest.wasm_url(base_path).and_then(non_empty);
        self.font_preloads = manifest.font_preloads(base_path);
        self.font_face_css = manifest.font_face_css(base_path);
        self.async_boot_src = non_empty(entry_url);
        self.early_hints_link = non_empty(manifest.early_hints_link_header(base_path));
        self
    }

    /// Returns the configured RFC 8288 `Link` header value for HTTP `103 Early Hints` / response
    /// emission, if any.
    #[inline]
    pub fn early_hints_link_header(&self) -> Option<&str> {
        self.early_hints_link.as_deref()
    }

    /// Sets the ES module URL emitted as `<script type="module" async>` after `seq=0`.
    #[inline]
    pub fn with_async_boot_src(mut self, src: impl Into<String>) -> Self {
        self.async_boot_src = non_empty(src);
        self
    }

    /// Enables or disables the opt-in inline pre-hydration event replay snippet.
    #[inline]
    pub fn with_enable_event_replay(mut self, enable: bool) -> Self {
        self.enable_event_replay = enable;
        self
    }

    /// Overrides the HTTP response status code (defaults to `200 OK`).
    #[inline]
    pub fn with_status(mut self, status: StatusCode) -> Self {
        self.status = status;
        self
    }
}
