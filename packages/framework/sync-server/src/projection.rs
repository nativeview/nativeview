//! Unified [`UiProjection`] trait and its two server-side projections over one `ReactiveSurface`:
//! - [`NvWireProjection`]: direct `NV02` `SceneKeyframe` / `CommandDelta` via `WireEncoder` (zero `mirror_store`).
//! - [`HtmlDsdProjection`]: zero-JS HTTP/2+ Declarative Shadow DOM `<slot>` streaming walking ONLY
//!   dirty `StreamBoundary { slot_role: Some(Output) }` slots with zero allocations on clean frames.

use core::sync::atomic::{AtomicBool, Ordering};
use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use nativeview_backend_web::{
    format_light_dom_slot_chunk, sanitize_stream_slot_id, scoped_slot_hiding_css,
    write_document_head, write_shared_styles, FormActionResponse, SsrStyleTracker,
    StreamingDocumentOptions, StreamingError, StreamingMode, WebBackend, DEFAULT_MAX_LIVE_UPDATES,
    NV_LIVE_SINK_IFRAME_HTML, NV_LIVE_SINK_IFRAME_NAME, NV_STREAM_END_TRAILER,
    NV_STREAM_KEEPALIVE_COMMENT,
};
use nativeview_server::validate_same_origin_redirect;
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, NodeId, NodeStore, NvTable as _};
use nativeview_web_html::{StreamBoundary, StreamSlotRole};
use nativeview_web_html_web::StreamBoundaryWebSystem;

use crate::SyncServerError;

/// Encoded output emitted by a [`UiProjection`] for delivery to its transport sink.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProjectionOutput {
    /// Complete initial snapshot (`NV02` `SceneKeyframe` or live HTML DSD shell).
    Initial(Bytes),
    /// Incremental commit delta (`NV02` `CommandDelta` or Light DOM `<div slot>` delta).
    Commit(Bytes),
    /// Targeted full resync snapshot (`NV02` `SceneKeyframe` on `KeyframeRequest`).
    Resync(Bytes),
    /// Final chunk closing the stream (HTTP/1.1 PRG fallback or `max_live_updates` compaction).
    Final(Bytes),
}

impl ProjectionOutput {
    /// Returns a reference to the encoded output payload bytes.
    #[inline]
    pub fn bytes(&self) -> &Bytes {
        match self {
            Self::Initial(b) | Self::Commit(b) | Self::Resync(b) | Self::Final(b) => b,
        }
    }

    /// Returns the encoded output payload as a byte slice.
    #[inline]
    pub fn as_bytes(&self) -> &[u8] {
        self.bytes().as_ref()
    }

    /// Consumes this output and returns its ref-counted [`Bytes`] buffer.
    #[inline]
    pub fn into_bytes(self) -> Bytes {
        self.bytes().clone()
    }
}

/// Server-side UI projection directly observing `surface.store()` and `surface.last_changes()`.
pub trait UiProjection {
    /// Error type produced when encoding or streaming fails.
    type Error: core::fmt::Display;

    /// Emits the initial frame immediately after first reconcile.
    fn emit_initial(&mut self, store: &NodeStore) -> Result<Option<ProjectionOutput>, Self::Error>;

    /// Emits an incremental delta for `changes` against `store` (`Ok(None)` when clean).
    fn emit_commit(
        &mut self,
        store: &NodeStore,
        changes: &ChangeSet,
    ) -> Result<Option<ProjectionOutput>, Self::Error>;

    /// Emits a full recovery snapshot directly from `store`.
    fn emit_resync(&mut self, store: &NodeStore) -> Result<Option<ProjectionOutput>, Self::Error>;

    /// Returns `true` when the projection has permanently closed.
    #[inline]
    fn is_closed(&self) -> bool {
        false
    }
}

// ============================================================================
// NvWireProjection (`NV02` binary wire over QUIC / WebTransport / WSS)
// ============================================================================

/// Native `NV02` wire projection wrapping [`WireEncoder`] with zero `mirror_store`.
#[derive(Debug, Default)]
pub struct NvWireProjection {
    encoder: WireEncoder,
    buf: Vec<u8>,
}

impl NvWireProjection {
    /// Creates an [`NvWireProjection`] with a pre-sized reusable `NV02` encode buffer.
    pub fn new() -> Self {
        Self {
            encoder: WireEncoder::default(),
            buf: Vec::with_capacity(4096),
        }
    }

    /// Encodes a full `NV02` keyframe directly into the projection's reusable buffer and returns
    /// its slice (useful for zero-copy benchmarking).
    pub fn encode_full_slice(&mut self, store: &NodeStore) -> &[u8] {
        self.buf.clear();
        self.encoder.encode_full(store, &mut self.buf);
        &self.buf
    }

    /// Encodes an incremental `NV02` delta directly into the projection's reusable buffer and
    /// returns its slice (`&[]` when `changes.is_empty()`).
    pub fn encode_commit_slice(&mut self, store: &NodeStore, changes: &ChangeSet) -> &[u8] {
        self.buf.clear();
        if changes.is_empty() {
            return &[];
        }
        self.encoder.encode(store, changes, &mut self.buf);
        &self.buf
    }
}

impl UiProjection for NvWireProjection {
    type Error = SyncServerError;

    fn emit_initial(&mut self, store: &NodeStore) -> Result<Option<ProjectionOutput>, Self::Error> {
        let slice = self.encode_full_slice(store);
        Ok(Some(ProjectionOutput::Initial(Bytes::copy_from_slice(
            slice,
        ))))
    }

    fn emit_commit(
        &mut self,
        store: &NodeStore,
        changes: &ChangeSet,
    ) -> Result<Option<ProjectionOutput>, Self::Error> {
        if changes.is_empty() {
            return Ok(None);
        }
        let slice = self.encode_commit_slice(store, changes);
        if slice.is_empty() {
            return Ok(None);
        }
        Ok(Some(ProjectionOutput::Commit(Bytes::copy_from_slice(
            slice,
        ))))
    }

    fn emit_resync(&mut self, store: &NodeStore) -> Result<Option<ProjectionOutput>, Self::Error> {
        let slice = self.encode_full_slice(store);
        Ok(Some(ProjectionOutput::Resync(Bytes::copy_from_slice(
            slice,
        ))))
    }
}

// ============================================================================
// HtmlDsdProjection (0-JS HTTP/2+ Declarative Shadow DOM `<slot>` streaming)
// ============================================================================

/// Configuration for [`HtmlDsdProjection`].
#[derive(Debug, Clone)]
pub struct HtmlDsdConfig {
    /// Negotiated streaming mode (`ZeroJsLiveStream` on HTTP/2+ or PRG fallback on HTTP/1.1).
    pub mode: StreamingMode,
    /// Maximum incremental Light DOM slot updates emitted before closing for compaction.
    pub max_live_updates: usize,
    compaction_redirect_url: String,
    /// HTML document head options (title, CSP nonce, and collected SSR styles).
    pub doc_opts: StreamingDocumentOptions,
    /// Interval between HTML keepalive comments (`Duration::ZERO` disables keepalives).
    pub keepalive_interval: Duration,
}

impl Default for HtmlDsdConfig {
    fn default() -> Self {
        Self {
            mode: StreamingMode::ZeroJsLiveStream,
            max_live_updates: DEFAULT_MAX_LIVE_UPDATES,
            compaction_redirect_url: "/".to_owned(),
            doc_opts: StreamingDocumentOptions::default(),
            keepalive_interval: Duration::from_secs(15),
        }
    }
}

impl HtmlDsdConfig {
    /// Negotiates live DSD vs HTTP/1.1 PRG fallback via [`StreamingMode::negotiate`].
    pub fn negotiated(is_http2_or_higher: bool, requested_live: bool) -> Self {
        Self {
            mode: StreamingMode::negotiate(is_http2_or_higher, requested_live),
            ..Default::default()
        }
    }

    /// Sets the `<title>` element emitted in the HTML shell head.
    pub fn with_title(mut self, title: impl Into<String>) -> Self {
        self.doc_opts.title = title.into();
        self
    }

    /// Sets the CSP `nonce` attribute stamped on emitted `<style>` elements.
    pub fn with_style_nonce(mut self, nonce: impl Into<String>) -> Self {
        self.doc_opts = self.doc_opts.with_style_nonce(nonce);
        self
    }

    /// Sets the maximum live slot updates before closing the stream for compaction (`>= 1`).
    pub fn with_max_live_updates(mut self, max_updates: usize) -> Self {
        self.max_live_updates = max_updates.max(1);
        self
    }

    /// Sets the same-origin PRG `303 See Other` redirect target used after compaction or HTTP/1.1
    /// degradation. Rejects non-same-origin or CRLF-unsafe URLs.
    pub fn try_with_compaction_redirect(
        mut self,
        url: impl Into<String>,
    ) -> Result<Self, SyncServerError> {
        let s = url.into();
        validate_same_origin_redirect(&s).map_err(SyncServerError::InvalidConfig)?;
        self.compaction_redirect_url = s;
        Ok(self)
    }

    /// Validated same-origin PRG `303 See Other` redirect target.
    #[inline]
    pub fn compaction_redirect_url(&self) -> &str {
        &self.compaction_redirect_url
    }

    /// Sets the interval between keepalive HTML comment chunks.
    pub fn with_keepalive_interval(mut self, interval: Duration) -> Self {
        self.keepalive_interval = interval;
        self
    }
}

/// Zero-JS Declarative Shadow DOM `<slot>` streaming projection over [`WebBackend`] and
/// [`SsrStyleTracker`].
///
/// Structural guarantees:
/// 1. HTTP/1.1 requests degrade cleanly to a closed shell + PRG `303 See Other` (`live_active = false`).
/// 2. Incremental commits walk ONLY changed nodes upward via `store.parent(id)` into reusable
///    scratch buffers (**0 heap allocations** on clean frames) and emit updates ONLY for
///    `StreamBoundary { slot_role: Some(StreamSlotRole::Output) }` nodes — **NEVER** overwriting
///    `StreamSlotRole::Input` slots!
/// 3. Crossing `max_live_updates` appends [`NV_STREAM_END_TRAILER`], marks the projection closed,
///    and flips `live_active` to `false` so the paired `FormRoute` returns `303 See Other`.
pub struct HtmlDsdProjection {
    backend: WebBackend,
    style_tracker: SsrStyleTracker,
    config: HtmlDsdConfig,
    live_active: Arc<AtomicBool>,
    known_output_slots: BTreeSet<String>,
    live_update_count: usize,
    shell_started: bool,
    compaction_required: bool,
    closed: bool,
    dirty_slot_nodes: Vec<NodeId>,
}

impl HtmlDsdProjection {
    /// Creates an [`HtmlDsdProjection`] with a freshly allocated `live_active` atomic flag.
    pub fn new(backend: WebBackend, config: HtmlDsdConfig) -> Self {
        Self::with_live_flag(backend, config, Arc::new(AtomicBool::new(false)))
    }

    /// Creates an [`HtmlDsdProjection`] sharing an externally observed `live_active` flag.
    pub fn with_live_flag(
        mut backend: WebBackend,
        config: HtmlDsdConfig,
        live_active: Arc<AtomicBool>,
    ) -> Self {
        if backend.table_registry().get(StreamBoundary::slot()).is_none() {
            backend.table_registry_mut().register(StreamBoundaryWebSystem);
        }
        live_active.store(false, Ordering::Release);
        Self {
            backend,
            style_tracker: SsrStyleTracker::new(),
            config,
            live_active,
            known_output_slots: BTreeSet::new(),
            live_update_count: 0,
            shell_started: false,
            compaction_required: false,
            closed: false,
            dirty_slot_nodes: Vec::with_capacity(16),
        }
    }

    /// Clones the shared atomic flag indicating whether the live HTML stream is currently open.
    #[inline]
    pub fn live_active_flag(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.live_active)
    }

    /// Returns `true` while this projection's HTTP/2+ live stream is actively open.
    #[inline]
    pub fn is_live_active(&self) -> bool {
        self.live_active.load(Ordering::Acquire)
    }

    /// Returns the active [`StreamingMode`].
    #[inline]
    pub const fn mode(&self) -> StreamingMode {
        self.config.mode
    }

    /// Returns the number of incremental slot updates emitted so far.
    #[inline]
    pub const fn live_update_count(&self) -> usize {
        self.live_update_count
    }

    /// Returns the configured maximum number of live updates before stream compaction.
    #[inline]
    pub const fn max_live_updates(&self) -> usize {
        self.config.max_live_updates
    }

    /// Returns `true` once the stream has reached `max_live_updates` and closed for compaction.
    #[inline]
    pub const fn needs_compaction(&self) -> bool {
        self.compaction_required
    }

    /// Returns the static HTML comment chunk used for idle stream keepalives.
    #[inline]
    pub const fn keepalive_comment(&self) -> &'static str {
        NV_STREAM_KEEPALIVE_COMMENT
    }

    /// Returns `Some("nv-sink")` while the live stream is active below `max_live_updates`, or
    /// `None` when degraded to HTTP/1.1 or after compaction.
    #[inline]
    pub fn form_target_attr(&self) -> Option<&'static str> {
        if self.config.mode == StreamingMode::ZeroJsLiveStream
            && !self.closed
            && !self.compaction_required
        {
            Some(NV_LIVE_SINK_IFRAME_NAME)
        } else {
            None
        }
    }

    /// Returns the HTTP response action a paired form POST endpoint should emit.
    pub fn form_action_response(&self) -> FormActionResponse {
        if self.form_target_attr().is_some() {
            FormActionResponse::NoContent204
        } else {
            FormActionResponse::SeeOther303 {
                location: self.config.compaction_redirect_url.clone(),
            }
        }
    }

    /// Walks ONLY nodes mutated in `changes` upward via `store.parent(id)` into reusable scratch
    /// buffers (**0 heap allocations** on clean frames or warm steady-state commits) to find dirty
    /// `StreamBoundary { slot_role: Some(StreamSlotRole::Output) }` nodes.
    ///
    /// Structurally stops at any `StreamSlotRole::Input` boundary so input slots are NEVER returned.
    pub fn scan_dirty_output_slots(&mut self, store: &NodeStore, changes: &ChangeSet) -> &[NodeId] {
        self.dirty_slot_nodes.clear();
        if changes.is_empty() {
            return &self.dirty_slot_nodes;
        }

        let mut visit = |candidate: NodeId| {
            let mut cur = Some(candidate);
            while let Some(node) = cur {
                if let Some(boundary) = store.try_row::<StreamBoundary>(node)
                    && !boundary.stream_slot().is_empty()
                {
                    if boundary.slot_role() == Some(StreamSlotRole::Output)
                        && !self.dirty_slot_nodes.contains(&node)
                    {
                        self.dirty_slot_nodes.push(node);
                    }
                    // Stop walking at the innermost `StreamBoundary` (input or output).
                    return;
                }
                cur = store.parent(node);
            }
        };

        for &id in &changes.created {
            if store.is_live(id) {
                visit(id);
            }
        }
        for &id in &changes.children {
            if store.is_live(id) {
                visit(id);
            }
        }
        for &id in &changes.touched {
            if store.is_live(id) {
                visit(id);
            }
        }
        for tbl in changes.tables() {
            for &id in &tbl.nodes {
                if store.is_live(id) {
                    visit(id);
                }
            }
            for &id in &tbl.detached {
                if store.is_live(id) {
                    visit(id);
                }
            }
        }
        self.dirty_slot_nodes.sort_unstable_by_key(|id| id.raw());
        &self.dirty_slot_nodes
    }

    /// Cleanly closes an open live stream, returning the closing HTML trailer once.
    pub fn close(&mut self) -> Option<Bytes> {
        if !self.shell_started || self.closed {
            return None;
        }
        self.closed = true;
        self.live_active.store(false, Ordering::Release);
        Some(Bytes::from_static(NV_STREAM_END_TRAILER.as_bytes()))
    }
}

impl Drop for HtmlDsdProjection {
    fn drop(&mut self) {
        self.live_active.store(false, Ordering::Release);
    }
}

impl UiProjection for HtmlDsdProjection {
    type Error = SyncServerError;

    fn emit_initial(&mut self, store: &NodeStore) -> Result<Option<ProjectionOutput>, Self::Error> {
        if self.shell_started {
            return Err(SyncServerError::Streaming(
                StreamingError::ShellAlreadyStarted,
            ));
        }
        self.shell_started = true;

        self.known_output_slots.clear();
        for id in store.live_nodes() {
            if let Some(boundary) = store.try_row::<StreamBoundary>(id)
                && boundary.slot_role() == Some(StreamSlotRole::Output)
                && let Some(clean) = sanitize_stream_slot_id(boundary.stream_slot())
            {
                self.known_output_slots.insert(clean);
            }
        }

        let shell_out = self.backend.render_ssr_streaming_shell(store)?;
        self.style_tracker = shell_out.style_tracker;
        self.config.doc_opts.base_css = shell_out.ssr.base_css;
        self.config.doc_opts.style_css = shell_out.ssr.style_css;
        self.config.doc_opts.rule_hashes = shell_out.ssr.rule_hashes;

        let live_css = if self.config.mode == StreamingMode::ZeroJsLiveStream {
            scoped_slot_hiding_css(self.known_output_slots.iter().map(String::as_str))
        } else {
            String::new()
        };

        let mut out = String::with_capacity(shell_out.ssr.html.len() + live_css.len() + 512);
        write_document_head(&self.config.doc_opts, &live_css, None, &mut out);

        if self.config.mode == StreamingMode::ZeroJsLiveStream {
            out.push_str(NV_LIVE_SINK_IFRAME_HTML);
            out.push('\n');
            out.push_str(
                "<div id=\"app\" data-nv-stream-host=\"live\">\n<div data-nv-dsd-host>\n<template shadowrootmode=\"open\">\n",
            );
            write_shared_styles(&self.config.doc_opts, &mut out);
            out.push_str(&shell_out.ssr.html);
            out.push_str("\n</template>\n");
            self.live_active.store(true, Ordering::Release);
            Ok(Some(ProjectionOutput::Initial(Bytes::from(out))))
        } else {
            out.push_str(
                "<div id=\"app\" data-nv-stream-host=\"prg-fallback\">\n<div data-nv-dsd-host>\n<template shadowrootmode=\"open\">\n",
            );
            write_shared_styles(&self.config.doc_opts, &mut out);
            out.push_str(&shell_out.ssr.html);
            out.push_str("\n</template>\n");
            out.push_str(NV_STREAM_END_TRAILER);
            self.closed = true;
            self.live_active.store(false, Ordering::Release);
            Ok(Some(ProjectionOutput::Final(Bytes::from(out))))
        }
    }

    fn emit_commit(
        &mut self,
        store: &NodeStore,
        changes: &ChangeSet,
    ) -> Result<Option<ProjectionOutput>, Self::Error> {
        if !self.shell_started {
            return Err(SyncServerError::Streaming(StreamingError::ShellNotStarted));
        }
        if self.closed || self.config.mode != StreamingMode::ZeroJsLiveStream {
            return Ok(None);
        }
        if self.scan_dirty_output_slots(store, changes).is_empty() {
            return Ok(None);
        }

        let mut out = String::with_capacity(256);
        let nonce = self.config.doc_opts.style_nonce.clone();
        let mut hit_cap = false;

        for idx in 0..self.dirty_slot_nodes.len() {
            let slot_node = self.dirty_slot_nodes[idx];
            let Some(boundary) = store.try_row::<StreamBoundary>(slot_node) else {
                continue;
            };
            if boundary.slot_role() != Some(StreamSlotRole::Output) {
                continue;
            }
            let Some(clean) = sanitize_stream_slot_id(boundary.stream_slot()) else {
                continue;
            };

            let delta =
                self.backend
                    .render_ssr_node_delta(store, slot_node, &mut self.style_tracker);
            let is_new_output = self.known_output_slots.insert(clean.clone());
            let css = (!delta.style_css.is_empty()).then_some(delta.style_css.as_str());
            let chunk = format_light_dom_slot_chunk(
                &clean,
                &delta.html,
                css,
                &delta.rule_hashes,
                nonce.as_deref(),
                is_new_output,
            );
            out.push_str(&chunk);
            self.live_update_count += 1;

            if self.live_update_count >= self.config.max_live_updates {
                self.compaction_required = true;
                self.closed = true;
                self.live_active.store(false, Ordering::Release);
                out.push_str(NV_STREAM_END_TRAILER);
                hit_cap = true;
                break;
            }
        }

        if out.is_empty() {
            return Ok(None);
        }
        if hit_cap {
            Ok(Some(ProjectionOutput::Final(Bytes::from(out))))
        } else {
            Ok(Some(ProjectionOutput::Commit(Bytes::from(out))))
        }
    }

    fn emit_resync(&mut self, store: &NodeStore) -> Result<Option<ProjectionOutput>, Self::Error> {
        if !self.shell_started {
            return Err(SyncServerError::Streaming(StreamingError::ShellNotStarted));
        }
        if self.closed || self.config.mode != StreamingMode::ZeroJsLiveStream {
            return Ok(None);
        }
        let mut out = String::with_capacity(512);
        let nonce = self.config.doc_opts.style_nonce.clone();
        let mut hit_cap = false;
        let mut output_nodes: Vec<NodeId> = store
            .live_nodes()
            .filter(|&id| {
                store.try_row::<StreamBoundary>(id).is_some_and(|b| {
                    !b.stream_slot().is_empty() && b.slot_role() == Some(StreamSlotRole::Output)
                })
            })
            .collect();
        output_nodes.sort_unstable_by_key(|id| id.raw());

        for slot_node in output_nodes {
            let Some(boundary) = store.try_row::<StreamBoundary>(slot_node) else {
                continue;
            };
            let Some(clean) = sanitize_stream_slot_id(boundary.stream_slot()) else {
                continue;
            };
            let delta =
                self.backend
                    .render_ssr_node_delta(store, slot_node, &mut self.style_tracker);
            let is_new_output = self.known_output_slots.insert(clean.clone());
            let css = (!delta.style_css.is_empty()).then_some(delta.style_css.as_str());
            out.push_str(&format_light_dom_slot_chunk(
                &clean,
                &delta.html,
                css,
                &delta.rule_hashes,
                nonce.as_deref(),
                is_new_output,
            ));
            self.live_update_count += 1;
            if self.live_update_count >= self.config.max_live_updates {
                self.compaction_required = true;
                self.closed = true;
                self.live_active.store(false, Ordering::Release);
                out.push_str(NV_STREAM_END_TRAILER);
                hit_cap = true;
                break;
            }
        }
        if out.is_empty() {
            return Ok(None);
        }
        if hit_cap {
            Ok(Some(ProjectionOutput::Final(Bytes::from(out))))
        } else {
            Ok(Some(ProjectionOutput::Resync(Bytes::from(out))))
        }
    }

    #[inline]
    fn is_closed(&self) -> bool {
        self.closed
    }
}
