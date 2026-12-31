//! 2-Stage Zero-JS Declarative Shadow DOM `<slot>` Streaming & Zero-Reload Live Updates:
//!
//! - **Stage 1 ([`StreamingSsrSession`])**: Out-of-order async SSR streaming using an inner
//!   ephemeral `<div data-nv-dsd-host>` carrying `<template shadowrootmode="open">` +
//!   `<slot name="nv-slot-{id}">{fallback}</slot>` inside `<div id="app">`.
//!   Resolved Light DOM `<div slot="nv-slot-{id}" data-nv-slot="{id}" class="nv-slot">...</div>`
//!   chunks stream in any completion order, optionally interleaved with Option B mid-stream query
//!   payloads (`<script type="application/x-nv-query">`) and async module boot scripts, then the
//!   document closes cleanly (`<template data-nv-stream-end></template></div></div></body></html>`).
//! - **Stage 2 (`nativeview-sync-server::HtmlDsdProjection`)**: Opt-in zero-JS interactive live mode
//!   over HTTP/2+ chunked DSD using a hidden `<iframe name="nv-sink">` (`204 No Content` form
//!   actions), strictly per-slot scoped
//!   `[data-nv-slot="X"]:has(~ [data-nv-slot="X"]){display:none!important}`, enforced
//!   input/output slot separation, hard compaction cap (`DEFAULT_MAX_LIVE_UPDATES = 150`), and
//!   automatic HTTP/1.1 degradation to Stage-1 SSR + PRG `303 See Other`.

use core::fmt::{self, Write as _};
use std::collections::BTreeSet;

use nativeview_abi::document_head::DOCUMENT_HEAD_META;

use crate::WebBackend;
use crate::css::NV_BASE_RESET_CSS;
use crate::html::{
    push_async_boot_script, push_attr_escaped, push_query_payload_tag, push_style_css_escaped,
    push_stylesheet_links, push_text_escaped, write_style_nonce_attr,
};
use crate::ssr::{
    NV_VIEW_TRANSITION_CSS, push_favicon_link_tag, push_hashes_csv, sanitize_favicon_href,
};
use crate::ssr_stream::{SsrDeltaChunk, StreamingShellOutput};

/// Closing trailer ending an open Declarative Shadow DOM host and HTML document cleanly.
pub const NV_STREAM_END_TRAILER: &str =
    "<template data-nv-stream-end></template></div></div>\n</body>\n</html>\n";

/// HTTP response action a server should send for a zero-JS form POST.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FormActionResponse {
    /// Live stream is active below compaction cap: respond `204 No Content` to `target="nv-sink"`.
    NoContent204,
    /// HTTP/1.1 fallback or compaction cap reached: respond `303 See Other` PRG reload.
    SeeOther303 {
        /// Redirect target URL placed in the `Location` response header.
        location: String,
    },
}

/// Prefix applied to Declarative Shadow DOM `<slot name="nv-slot-{id}">` markers.
pub const NV_STREAM_SLOT_PREFIX: &str = "nv-slot-";

/// Target browsing context name for Stage-2 zero-JS `204 No Content` form submissions.
pub const NV_LIVE_SINK_IFRAME_NAME: &str = "nv-sink";

/// Hidden zero-size iframe capturing Stage-2 zero-JS form action responses (`204 No Content`).
pub const NV_LIVE_SINK_IFRAME_HTML: &str = "<iframe name=\"nv-sink\" hidden style=\"display:none;width:0;height:0;border:0\" aria-hidden=\"true\" tabindex=\"-1\"></iframe>";

/// Lightweight HTML comment flushed periodically to keep reverse proxies and CDNs alive.
pub const NV_STREAM_KEEPALIVE_COMMENT: &str = "<!-- nv-keepalive -->\n";

/// Default hard cap on live slot updates before cleanly closing the stream and flipping form
/// targets off `nv-sink` for a single PRG `303 See Other` DOM compaction reload.
pub const DEFAULT_MAX_LIVE_UPDATES: usize = 150;

/// Negotiated streaming delivery strategy for an incoming HTTP request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StreamingMode {
    /// Stage 1: Out-of-order async SSR streaming closing cleanly at `</html>`, paired with
    /// standard PRG `303 See Other` form submissions when JS/WASM is absent.
    AsyncSsrWithPrgFallback,
    /// Stage 2: Opt-in HTTP/2+ zero-JS live mode keeping the DSD host open with hidden
    /// `<iframe name="nv-sink">` `204 No Content` form actions and bounded compaction cap.
    ZeroJsLiveStream,
}

impl StreamingMode {
    /// Negotiates the safe streaming mode from protocol version and request opt-in.
    ///
    /// HTTP/1.1 requests ALWAYS degrade cleanly to [`Self::AsyncSsrWithPrgFallback`] to prevent
    /// the browser 6-connection-per-origin deadlock on long-lived streaming responses.
    #[inline]
    pub const fn negotiate(is_http2_or_higher: bool, requested_live: bool) -> Self {
        if is_http2_or_higher && requested_live {
            Self::ZeroJsLiveStream
        } else {
            Self::AsyncSsrWithPrgFallback
        }
    }
}

/// Required response headers for streaming Declarative Shadow DOM responses.
///
/// Leaves wire framing (`Transfer-Encoding: chunked` on HTTP/1.1, `DATA` frames on HTTP/2+)
/// entirely to Hyper while disabling shared caching, transform/buffering proxies, and MIME sniffing.
#[inline]
pub const fn streaming_http_headers() -> [(&'static str, &'static str); 5] {
    [
        ("Content-Type", "text/html; charset=utf-8"),
        ("Cache-Control", "private, no-store, no-transform"),
        ("Vary", "Cookie, Authorization"),
        ("X-Content-Type-Options", "nosniff"),
        ("X-Accel-Buffering", "no"),
    ]
}

/// Errors produced by [`StreamingSsrSession`] and [`WebBackend::render_ssr_streaming_shell`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StreamingError {
    /// Attempted to emit chunks or finish before [`StreamingSsrSession::begin_shell`].
    ShellNotStarted,
    /// Attempted to emit the initial streaming shell more than once.
    ShellAlreadyStarted,
    /// Attempted to write chunks after [`StreamingSsrSession::finish`].
    StreamClosed,
    /// Slot identifier contained no valid ASCII `[A-Za-z0-9_-]` characters.
    InvalidSlotId(String),
    /// Attempted to overwrite a designated immutable input slot in Stage-2 live mode.
    ImmutableInputSlot(String),
    /// Declarative Shadow DOM slot violated HTML5 parser placement hygiene rules.
    InvalidSlotPlacement(String),
}

impl fmt::Display for StreamingError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ShellNotStarted => write!(f, "streaming shell has not been started yet"),
            Self::ShellAlreadyStarted => write!(f, "streaming shell was already emitted"),
            Self::StreamClosed => write!(f, "streaming session is already closed"),
            Self::InvalidSlotId(id) => write!(f, "invalid streaming slot id: {id:?}"),
            Self::ImmutableInputSlot(id) => {
                write!(f, "refused to overwrite immutable input slot {id:?}")
            }
            Self::InvalidSlotPlacement(reason) => {
                write!(f, "invalid streaming slot placement: {reason}")
            }
        }
    }
}

impl std::error::Error for StreamingError {}

/// Sanitizes a slot identifier to safe ASCII `[A-Za-z0-9_-]` characters for CSS selectors & attrs.
pub fn sanitize_stream_slot_id(raw: &str) -> Option<String> {
    let clean: String = raw
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        .collect();
    if clean.is_empty() { None } else { Some(clean) }
}

/// Formats the canonical Shadow DOM slot name (`nv-slot-{id}`).
pub fn stream_slot_name(slot_id: &str) -> Option<String> {
    sanitize_stream_slot_id(slot_id).map(|clean| format!("{NV_STREAM_SLOT_PREFIX}{clean}"))
}

/// Emits a Declarative Shadow DOM `<slot name="nv-slot-{id}">{fallback_html}</slot>` placeholder.
pub fn slot_placeholder_html(slot_id: &str, fallback_html: &str) -> Result<String, StreamingError> {
    let slot_name = stream_slot_name(slot_id)
        .ok_or_else(|| StreamingError::InvalidSlotId(slot_id.to_owned()))?;
    Ok(format!("<slot name=\"{slot_name}\">{fallback_html}</slot>"))
}

/// Emits strictly per-slot scoped CSS hiding earlier updates of each slot ID WITHOUT affecting
/// sibling slots or the latest update of any slot:
/// `[data-nv-slot="X"]:has(~ [data-nv-slot="X"]){display:none!important}`.
pub fn scoped_slot_hiding_css<'a>(slot_ids: impl IntoIterator<Item = &'a str>) -> String {
    let mut seen = BTreeSet::new();
    let mut css = String::new();
    for raw in slot_ids {
        if let Some(clean) = sanitize_stream_slot_id(raw)
            && seen.insert(clean.clone())
        {
            let _ = write!(
                &mut css,
                "[data-nv-slot=\"{clean}\"]:has(~ [data-nv-slot=\"{clean}\"]){{display:none!important}}"
            );
        }
    }
    css
}

/// Document head & stylesheet configuration shared by Stage-1 and Stage-2 streaming sessions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamingDocumentOptions {
    /// Typed metadata, root attributes and pre-paint appearance.
    pub head: crate::ssr::DocumentHead,
    /// HTML `<title>` text.
    pub title: String,
    /// Optional `<html lang="...">` tag (defaults to `"en"`).
    pub lang: Option<String>,
    /// Optional `<meta name="description">` content.
    pub description: Option<String>,
    /// Optional `<link rel="icon" ...>` URL (e.g. `"/favicon.svg"`).
    pub favicon: Option<String>,
    /// Base reset CSS emitted into `<style data-nv-base>`.
    pub base_css: &'static str,
    /// Initial shell structural/state/media CSS emitted into `<style data-nv-ssr>`.
    pub style_css: String,
    /// Initial CSS rule hashes stamped onto `data-nv-hashes`.
    pub rule_hashes: Vec<String>,
    /// External `<link rel="stylesheet" href="...">` URLs included in `<head>` and shadow root.
    pub stylesheet_links: Vec<String>,
    /// Optional raw HTML appended inside `<head>`.
    pub head_extra: Option<String>,
    /// Optional raw HTML `<script>` tags appended before `</body>`.
    pub body_scripts: Option<String>,
    /// Optional per-request CSP `nonce` stamped onto every emitted `<style>` tag.
    pub style_nonce: Option<String>,
    /// When `true`, omits cross-document `@view-transition` rules from `<style data-nv-base>`.
    pub disable_view_transitions: bool,
}

impl Default for StreamingDocumentOptions {
    fn default() -> Self {
        Self {
            title: String::new(),
            head: Default::default(),
            lang: None,
            description: None,
            favicon: None,
            base_css: NV_BASE_RESET_CSS,
            style_css: String::new(),
            rule_hashes: Vec::new(),
            stylesheet_links: Vec::new(),
            head_extra: None,
            body_scripts: None,
            style_nonce: None,
            disable_view_transitions: false,
        }
    }
}

impl StreamingDocumentOptions {
    /// Install escaped metadata and document attributes.
    pub fn with_head(mut self, head: crate::ssr::DocumentHead) -> Self {
        self.head = head;
        self
    }
    /// Links a trusted app stylesheet before `head_extra`. Blank URLs are ignored.
    /// The renderer escapes each URL as an HTML attribute and preserves call order.
    pub fn with_stylesheet_link(mut self, href: impl Into<String>) -> Self {
        super::add_stylesheet_link(&mut self.stylesheet_links, href);
        self
    }

    /// Populates `base_css`, `style_css`, and `rule_hashes` from a rendered [`WebBackend`].
    pub fn from_backend(
        title: impl Into<String>,
        backend: &WebBackend,
        store: &nativeview_store::NodeStore,
    ) -> Self {
        let ssr = backend.render_ssr(store);
        Self {
            title: title.into(),
            base_css: ssr.base_css,
            style_css: ssr.style_css,
            rule_hashes: ssr.rule_hashes,
            ..Default::default()
        }
    }

    /// Populates `base_css`, `style_css`, and `rule_hashes` from a [`StreamingShellOutput`].
    pub fn from_streaming_shell(title: impl Into<String>, shell: &StreamingShellOutput) -> Self {
        Self {
            title: title.into(),
            base_css: shell.ssr.base_css,
            style_css: shell.ssr.style_css.clone(),
            rule_hashes: shell.ssr.rule_hashes.clone(),
            ..Default::default()
        }
    }

    /// Sets an optional `<link rel="icon" ...>` URL (relative, `http(s)://`, or raster
    /// `data:image/*`). Blank, unsafe, or malformed URLs are ignored.
    pub fn with_favicon(mut self, href: impl Into<String>) -> Self {
        self.favicon = sanitize_favicon_href(href);
        self
    }

    /// Sets an opt-in per-request CSP `nonce` stamped onto every emitted `<style>` element.
    pub fn with_style_nonce(mut self, nonce: impl Into<String>) -> Self {
        self.style_nonce = super::non_empty_string(nonce);
        self
    }

    /// Sets extra raw HTML appended inside `<head>` (e.g. `<link rel="modulepreload" ...>`).
    pub fn with_head_extra(mut self, extra: impl Into<String>) -> Self {
        self.head_extra = super::non_empty_string(extra);
        self
    }
}

/// Appends `<style data-nv-base>`, `<style data-nv-ssr>`, and `<link rel="stylesheet">` tags into `out`.
pub fn write_shared_styles(opts: &StreamingDocumentOptions, out: &mut String) {
    let nonce = opts.style_nonce.as_deref();
    out.push_str("<style data-nv-base");
    write_style_nonce_attr(nonce, out);
    out.push('>');
    if !opts.disable_view_transitions {
        out.push_str(NV_VIEW_TRANSITION_CSS);
    }
    push_style_css_escaped(opts.base_css, out);
    out.push_str("</style>\n<style data-nv-ssr");
    write_style_nonce_attr(nonce, out);
    out.push_str(" data-nv-hashes=\"");
    push_hashes_csv(&opts.rule_hashes, out);
    out.push_str("\">");
    push_style_css_escaped(&opts.style_css, out);
    out.push_str("</style>\n");
    push_stylesheet_links(&opts.stylesheet_links, out);
}

/// Writes the complete `<!doctype html><html><head>...</head><body>` streaming document preamble into `out`.
pub fn write_document_head(
    opts: &StreamingDocumentOptions,
    live_slot_css: &str,
    head_scripts: Option<&str>,
    out: &mut String,
) {
    let lang = opts
        .lang
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("en");
    let nonce = opts.style_nonce.as_deref();
    out.push_str("<!doctype html>\n<html lang=\"");
    push_attr_escaped(lang, out);
    out.push('"');
    opts.head.write_attributes(out);
    out.push_str(">\n<head>\n<meta charset=\"UTF-8\">\n");
    out.push_str(DOCUMENT_HEAD_META);
    opts.head.write(out);
    out.push_str("\n<title>");
    push_text_escaped(&opts.title, out);
    out.push_str("</title>\n");
    if let Some(desc) = opts.description.as_deref().filter(|s| !s.is_empty()) {
        out.push_str("<meta name=\"description\" content=\"");
        push_attr_escaped(desc, out);
        out.push_str("\">\n");
    }
    if push_favicon_link_tag(opts.favicon.as_deref(), out) {
        out.push('\n');
    }
    write_shared_styles(opts, out);
    if !live_slot_css.is_empty() {
        out.push_str("<style data-nv-live-slots");
        write_style_nonce_attr(nonce, out);
        out.push('>');
        push_style_css_escaped(live_slot_css, out);
        out.push_str("</style>\n");
    }
    if let Some(extra) = opts.head_extra.as_deref().filter(|s| !s.is_empty()) {
        out.push_str(extra);
        if !extra.ends_with('\n') {
            out.push('\n');
        }
    }
    if let Some(scripts) = head_scripts.filter(|s| !s.is_empty()) {
        out.push_str(scripts);
        if !scripts.ends_with('\n') {
            out.push('\n');
        }
    }
    out.push_str("</head>\n<body>\n");
}

/// Formats a Light-DOM `<div slot="nv-slot-{clean_id}">` chunk with optional CSS delta, live hiding rule, and parser-completion ack.
pub fn format_light_dom_slot_chunk(
    clean_id: &str,
    resolved_html: &str,
    extra_style_css: Option<&str>,
    rule_hashes: &[String],
    style_nonce: Option<&str>,
    extra_live_rule: bool,
) -> String {
    let mut out = String::with_capacity(resolved_html.len() + 160);
    if extra_live_rule {
        out.push_str("<style data-nv-live-slot=\"");
        out.push_str(clean_id);
        out.push('"');
        write_style_nonce_attr(style_nonce, &mut out);
        let _ = write!(
            &mut out,
            ">[data-nv-slot=\"{clean_id}\"]:has(~ [data-nv-slot=\"{clean_id}\"]){{display:none!important}}</style>"
        );
    }
    if let Some(css) = extra_style_css.filter(|s| !s.trim().is_empty()) {
        out.push_str("<style data-nv-ssr-chunk=\"");
        out.push_str(clean_id);
        out.push('"');
        write_style_nonce_attr(style_nonce, &mut out);
        out.push_str(" data-nv-hashes=\"");
        push_hashes_csv(rule_hashes, &mut out);
        out.push_str("\">");
        push_style_css_escaped(css, &mut out);
        out.push_str("</style>");
    }
    // The trailing `data-nv-slot-ack` sibling marks the slot `<div>` as parser-complete, so a
    // TCP split right after `</div>` can never make an unfinished slot look complete.
    let _ = writeln!(
        &mut out,
        "<div slot=\"{NV_STREAM_SLOT_PREFIX}{clean_id}\" data-nv-slot=\"{clean_id}\" class=\"nv-slot\">{resolved_html}</div><template data-nv-slot-ack=\"{clean_id}\"></template>"
    );
    out
}

/// Stage 1: Default Zero-JS Out-of-Order Async SSR Streaming session over Declarative Shadow DOM.
pub struct StreamingSsrSession {
    opts: StreamingDocumentOptions,
    pending_slots: BTreeSet<String>,
    resolved_order: Vec<String>,
    shell_started: bool,
    closed: bool,
}

impl StreamingSsrSession {
    /// Creates a new Stage-1 streaming SSR session expecting the given `expected_slots` IDs.
    pub fn new(
        opts: StreamingDocumentOptions,
        expected_slots: impl IntoIterator<Item = impl Into<String>>,
    ) -> Self {
        let mut pending_slots = BTreeSet::new();
        for s in expected_slots {
            if let Some(clean) = sanitize_stream_slot_id(&s.into()) {
                pending_slots.insert(clean);
            }
        }
        Self {
            opts,
            pending_slots,
            resolved_order: Vec::new(),
            shell_started: false,
            closed: false,
        }
    }

    fn ensure_open(&self) -> Result<(), StreamingError> {
        if !self.shell_started {
            return Err(StreamingError::ShellNotStarted);
        }
        if self.closed {
            return Err(StreamingError::StreamClosed);
        }
        Ok(())
    }

    /// Emits the immediate TTFB HTML shell with an ephemeral `<div data-nv-dsd-host>` inside
    /// Light-DOM `<div id="app">`, keeping `#app` permanently Light DOM.
    pub fn begin_shell(&mut self, shadow_shell_html: &str) -> Result<String, StreamingError> {
        self.begin_shell_with_head_scripts(shadow_shell_html, "")
    }

    /// Emits the immediate TTFB HTML shell with additional `<head>` tags (`<link rel="modulepreload">`,
    /// etc.) right before `</head>`, and opens `<div id="app"><div data-nv-dsd-host><template shadowrootmode="open">`.
    pub fn begin_shell_with_head_scripts(
        &mut self,
        shadow_shell_html: &str,
        head_scripts: &str,
    ) -> Result<String, StreamingError> {
        if self.shell_started {
            return Err(StreamingError::ShellAlreadyStarted);
        }
        self.shell_started = true;
        let mut out = String::with_capacity(
            shadow_shell_html.len() + self.opts.style_css.len() + head_scripts.len() + 512,
        );
        write_document_head(&self.opts, "", Some(head_scripts), &mut out);
        out.push_str(
            "<div id=\"app\" data-nv-stream-host=\"ssr\">\n<div data-nv-dsd-host>\n<template shadowrootmode=\"open\">\n",
        );
        write_shared_styles(&self.opts, &mut out);
        out.push_str(shadow_shell_html);
        out.push_str("\n</template>\n");
        Ok(out)
    }

    /// Flushes a resolved slot chunk into Light DOM in any completion order (e.g. slot 2 before slot 1).
    pub fn resolve_slot(
        &mut self,
        slot_id: &str,
        resolved_html: &str,
        extra_style_css: Option<&str>,
    ) -> Result<String, StreamingError> {
        self.resolve_slot_with_hashes(slot_id, resolved_html, extra_style_css, &[])
    }

    /// Flushes a resolved slot chunk carrying explicit Option 5 Hybrid CSS `rule_hashes` for
    /// zero-duplicate hydration seeding.
    pub fn resolve_slot_with_hashes(
        &mut self,
        slot_id: &str,
        resolved_html: &str,
        extra_style_css: Option<&str>,
        rule_hashes: &[String],
    ) -> Result<String, StreamingError> {
        self.ensure_open()?;
        let clean = sanitize_stream_slot_id(slot_id)
            .ok_or_else(|| StreamingError::InvalidSlotId(slot_id.to_owned()))?;
        self.pending_slots.remove(&clean);
        self.resolved_order.push(clean.clone());
        Ok(format_light_dom_slot_chunk(
            &clean,
            resolved_html,
            extra_style_css,
            rule_hashes,
            self.opts.style_nonce.as_deref(),
            false,
        ))
    }

    /// Flushes a resolved [`SsrDeltaChunk`] produced by [`WebBackend::render_ssr_subtree_delta`]
    /// as one atomic chunk: the optional `(seq, base64 NV0Q)` payload (bound to this slot via
    /// `data-nv-slot-for`) strictly before the chunk CSS, `<div slot>`, and `data-nv-slot-ack`.
    pub fn resolve_slot_delta(
        &mut self,
        slot_id: &str,
        delta: &SsrDeltaChunk,
        query_payload: Option<(u64, &str)>,
    ) -> Result<String, StreamingError> {
        self.ensure_open()?;
        let clean = sanitize_stream_slot_id(slot_id)
            .ok_or_else(|| StreamingError::InvalidSlotId(slot_id.to_owned()))?;
        let mut out = String::new();
        if let Some((seq, b64)) = query_payload {
            push_query_payload_tag(seq, Some(&clean), b64, &mut out);
        }
        let css = (!delta.style_css.is_empty()).then_some(delta.style_css.as_str());
        out.push_str(&self.resolve_slot_with_hashes(
            &clean,
            &delta.html,
            css,
            &delta.rule_hashes,
        )?);
        Ok(out)
    }

    /// Renders a resolved `WebBackend` fragment and flushes it as a Light DOM slot chunk.
    pub fn resolve_slot_from_backend(
        &mut self,
        slot_id: &str,
        backend: &WebBackend,
        store: &nativeview_store::NodeStore,
    ) -> Result<String, StreamingError> {
        let ssr = backend.render_ssr(store);
        let css = (!ssr.style_css.is_empty()).then_some(ssr.style_css.as_str());
        self.resolve_slot_with_hashes(slot_id, &ssr.html, css, &ssr.rule_hashes)
    }

    /// Emits an Option B mid-stream inert query payload chunk (`<script type="application/x-nv-query"
    /// data-nv-seq="{seq}">{b64}</script><template data-nv-q-ack="{seq}"></template>\n`).
    pub fn emit_query_payload(
        &mut self,
        seq: u64,
        base64_nv0q: &str,
    ) -> Result<String, StreamingError> {
        self.ensure_open()?;
        let mut out = String::with_capacity(base64_nv0q.len() + 112);
        push_query_payload_tag(seq, None, base64_nv0q, &mut out);
        Ok(out)
    }

    /// Emits an Option B async ES module boot script (`<script type="module" async src="..."></script>\n`)
    /// so WASM can boot and hydrate mid-stream while slower slots continue resolving.
    pub fn emit_async_boot_script(&mut self, src: &str) -> Result<String, StreamingError> {
        self.ensure_open()?;
        let mut out = String::with_capacity(src.len() + 48);
        push_async_boot_script(Some(src), &mut out);
        Ok(out)
    }

    /// Returns the proxy keepalive HTML comment (`<!-- nv-keepalive -->\n`).
    #[inline]
    pub fn keepalive_comment(&self) -> &'static str {
        NV_STREAM_KEEPALIVE_COMMENT
    }

    /// Returns the set of expected slot IDs that have not yet been resolved.
    #[inline]
    pub fn pending_slots(&self) -> &BTreeSet<String> {
        &self.pending_slots
    }

    /// Returns the sanitized slot IDs in the exact order they were flushed.
    #[inline]
    pub fn resolved_order(&self) -> &[String] {
        &self.resolved_order
    }

    /// Returns `true` once every expected slot has been resolved.
    #[inline]
    pub fn all_slots_resolved(&self) -> bool {
        self.pending_slots.is_empty()
    }

    /// Returns `true` once [`Self::finish`] has closed the streaming HTML document.
    #[inline]
    pub fn is_closed(&self) -> bool {
        self.closed
    }

    /// Closes the ephemeral DSD host, `#app` container, and HTML document cleanly
    /// (`<template data-nv-stream-end></template></div></div>\n</body>\n</html>\n`) so
    /// `DOMContentLoaded` fires with zero infinite spinner and WASM detects stream completion.
    pub fn finish(&mut self) -> Result<String, StreamingError> {
        self.ensure_open()?;
        self.closed = true;
        let mut out = String::with_capacity(96);
        out.push_str("<template data-nv-stream-end></template></div></div>\n");
        if let Some(scripts) = self.opts.body_scripts.as_deref().filter(|s| !s.is_empty()) {
            out.push_str(scripts);
            if !scripts.ends_with('\n') {
                out.push('\n');
            }
        }
        out.push_str("</body>\n</html>\n");
        Ok(out)
    }
}
