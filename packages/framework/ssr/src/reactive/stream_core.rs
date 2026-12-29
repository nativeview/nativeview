//! Runtime-agnostic sans-I/O streaming SSR state machine shared by the Tokio/Hyper
//! `SsrLocalPool` driver (`feature = "hyper"`) and the WASI Preview 2 edge driver
//! (`feature = "wasip2"`).

use core::time::Duration;

use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use base64::Engine as _;
use bytes::Bytes;
use http::Response;
use nativeview_abi::FrameId;
use nativeview_backend_web::{
    push_attr_escaped,
    push_modulepreload_link, push_query_payload_tag, PendingStreamSlot,
    SsrDocumentOptions, SsrHydrationMode, StreamSlotState, StreamingDocumentOptions,
    StreamingError, StreamingShellOutput, StreamingSsrSession, WebBackend,
};
use nativeview_interop::traits::reactive::provide_root_host_traits;
use nativeview_interop::traits::PlatformOs;
use nativeview_query::{nv0q_entry_count, DehydrateCursor};
use nativeview_query_view::{ErasedQueryClient, SsrBoundaryRegistry};
use nativeview_reactive::{provide_context_in_scope, ScopeId, SuspenseRegistry, WaitForWork};
use nativeview_store::NodeStore;
use nativeview_view::{MountBudget, ReactiveSurface};
use nativeview_web_html::register_web_html_tables;
use nativeview_web_delivery::boot_plan::WebHydrationMode;
use nativeview_web_delivery::font::format_font_style_tag;

use crate::options::SsrPageOptions;
use crate::reactive::snapshot::{has_state_slots, push_state_snapshot_tag};
use crate::reactive::ReactiveSsrBoundaryTracker;
use crate::SsrError;

pub(crate) const FINAL_TRAILER_GRACE: Duration = Duration::from_millis(50);
pub(crate) const MAX_SSR_SYNC_FOLLOWUP_PASSES: usize = 16;

pub(crate) fn flush_reactive_until_quiescent(
    surface: &mut ReactiveSurface,
    backend: &mut WebBackend,
    frame_id: &mut u64,
) -> Result<(), SsrError> {
    // Platform defaults (list lifecycles, scroll compression) are the hydrating browser's.
    let _platform = nativeview_style::scoped_runtime_platform_kind(nativeview_style::PlatformKind::Web);
    if !surface.is_mounted() {
        {
            let _enter = surface.runtime().enter();
            provide_context_in_scope(ScopeId::ROOT, MountBudget::EAGER);
            // Render for the browser that hydrates this page: the same toolkit and realized
            // tables `WebAppSession` reports before its first frame.
            provide_root_host_traits(PlatformOs::Web, &backend.host_environment_batch());
        }
        surface
            .commit_to(FrameId(*frame_id), backend)
            .map_err(|err| SsrError::Render(err.to_string()))?;
    }
    let noop = core::task::Waker::noop();
    for _ in 0..MAX_SSR_SYNC_FOLLOWUP_PASSES {
        if !surface.poll_work(noop) {
            break;
        }
        *frame_id = frame_id.saturating_add(1);
        surface
            .commit_to(FrameId(*frame_id), backend)
            .map_err(|err| SsrError::Render(err.to_string()))?;
    }
    Ok(())
}

fn push_page_preloads(page: &SsrPageOptions, out: &mut String) {
    if let Some(ref plan) = page.boot_plan {
        for origin in &plan.preconnect_origins {
            if let Some(tag) = origin.head_link_tag() {
                out.push_str(&tag);
                out.push('\n');
            }
        }
    }
    push_modulepreload_link(page.modulepreload_src.as_deref(), out);
    for chunk in &page.extra_modulepreload_srcs {
        push_modulepreload_link(Some(chunk.as_str()), out);
    }
    if let Some(wasm) = page.wasm_preload_src.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        out.push_str("<link rel=\"preload\" href=\"");
        push_attr_escaped(wasm, out);
        out.push_str("\" as=\"fetch\" crossorigin>\n");
    }
    if let Some(ref plan) = page.boot_plan {
        for (href, _, tag) in plan.island_head_link_entries() {
            let dup_parent = page.modulepreload_src.as_deref() == Some(href.as_str())
                || page.wasm_preload_src.as_deref() == Some(href.as_str())
                || page.extra_modulepreload_srcs.iter().any(|c| c == &href);
            if !dup_parent {
                out.push_str(&tag);
                out.push('\n');
            }
        }
    }
    for font in &page.font_preloads {
        out.push_str(&font.to_link_tag());
        out.push('\n');
    }
    if let Some(css) = page.font_face_css.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        out.push_str(&format_font_style_tag(css, page.style_nonce.as_deref()));
        out.push('\n');
    }
    if let Some(early) = page
        .boot_plan
        .as_ref()
        .and_then(nativeview_web_delivery::boot_plan::WebBootPlan::early_start_script_tag)
    {
        out.push_str(&early);
        out.push('\n');
    }
    if let Some(spec) = page
        .boot_plan
        .as_ref()
        .and_then(|plan| plan.speculation_script_tag())
    {
        out.push_str(&spec);
        out.push('\n');
    }
    if let Some(adaptive) = page
        .boot_plan
        .as_ref()
        .and_then(|plan| plan.adaptive_boot_script_tag(page.style_nonce.as_deref()))
    {
        out.push_str(&adaptive);
        out.push('\n');
    }
}

pub(crate) fn render_fast_path_html(
    page: &SsrPageOptions,
    backend: &WebBackend,
    store: &NodeStore,
    dehydrated_nv0q: Option<&[u8]>,
    state_snapshot: &[u8],
) -> String {
    let mut head_extra = String::new();
    if let Some(extra) = page.head_extra.as_deref().filter(|s| !s.is_empty()) {
        head_extra.push_str(extra);
        if !extra.ends_with('\n') {
            head_extra.push('\n');
        }
    }
    push_page_preloads(page, &mut head_extra);

    let nv0q_cap = dehydrated_nv0q.map_or(0, |b| b.len().saturating_mul(2));
    let mut body_scripts =
        String::with_capacity(nv0q_cap + state_snapshot.len().saturating_mul(2) + 192);
    page.replay(&mut body_scripts);
    if let Some(dehydrated) = dehydrated_nv0q
        && nv0q_entry_count(dehydrated).unwrap_or(0) > 0
    {
        let b64 = BASE64_STANDARD.encode(dehydrated);
        push_query_payload_tag(0, None, &b64, &mut body_scripts);
    }
    if has_state_slots(state_snapshot) {
        let b64 = BASE64_STANDARD.encode(state_snapshot);
        push_state_snapshot_tag(&b64, &mut body_scripts);
    }
    body_scripts.push_str("<template data-nv-stream-end></template>\n");
    page.boot(&mut body_scripts);
    if let Some(extra) = page.body_scripts.as_deref().filter(|s| !s.is_empty()) {
        body_scripts.push_str(extra);
        if !extra.ends_with('\n') {
            body_scripts.push('\n');
        }
    }

    let doc_opts = SsrDocumentOptions {
        head: page.head.clone(),
        title: page.title.clone(),
        description: page.description.clone(),
        favicon: page.favicon.clone(),
        lang: page.lang.clone(),
        stylesheet_links: page.stylesheet_links.clone(),
        head_extra: (!head_extra.is_empty()).then_some(head_extra),
        body_scripts: Some(body_scripts),
        enable_event_replay: false,
        hydration_mode: match page.hydration_mode {
            WebHydrationMode::Full => SsrHydrationMode::Full,
            WebHydrationMode::IslandsOnly => SsrHydrationMode::IslandsOnly,
            WebHydrationMode::Static => SsrHydrationMode::Static,
        },
        style_nonce: page.style_nonce.clone(),
        soft_navigation: page.ssr_soft_navigation(),
        disable_speculation_rules: page.disable_speculation_rules(),
        ..SsrDocumentOptions::default()
    };

    backend.render_ssr_document(store, &doc_opts)
}

fn prepare_streaming_session(
    page: &SsrPageOptions,
    shell_out: &StreamingShellOutput,
    seq0_b64: Option<&str>,
    initial_state_snapshot: &[u8],
) -> Result<(StreamingSsrSession, Bytes), SsrError> {
    let mut doc_opts = StreamingDocumentOptions::from_streaming_shell(&page.title, shell_out);
    doc_opts.head = page.head.clone();
    doc_opts.lang = page.lang.clone();
    doc_opts.description = page.description.clone();
    doc_opts.favicon = page.favicon.clone();
    doc_opts.stylesheet_links = page.stylesheet_links.clone();
    doc_opts.head_extra = page.head_extra.clone();
    doc_opts.body_scripts = page.body_scripts.clone();
    doc_opts.style_nonce = page.style_nonce.clone();

    let mut head_scripts = String::new();
    push_page_preloads(page, &mut head_scripts);

    let expected_slots: Vec<String> = shell_out
        .pending_slots
        .iter()
        .map(|s| s.slot_id.clone())
        .collect();
    let mut session = StreamingSsrSession::new(doc_opts, expected_slots);

    let mut initial = session.begin_shell_with_head_scripts(&shell_out.ssr.html, &head_scripts)?;
    page.replay(&mut initial);

    if let Some(b64) = seq0_b64 {
        initial.push_str(&session.emit_query_payload(0, b64)?);
    }

    if has_state_slots(initial_state_snapshot) {
        let b64 = BASE64_STANDARD.encode(initial_state_snapshot);
        push_state_snapshot_tag(&b64, &mut initial);
    }

    page.boot(&mut initial);

    Ok((session, Bytes::from(initial)))
}

fn prepend_snapshot_if_changed(
    current_snapshot: Vec<u8>,
    last_emitted_snapshot: &[u8],
    payload: String,
) -> (Bytes, Option<Vec<u8>>) {
    if current_snapshot != last_emitted_snapshot {
        let mut combined =
            String::with_capacity(current_snapshot.len().saturating_mul(2) + payload.len() + 128);
        push_state_snapshot_tag(&BASE64_STANDARD.encode(&current_snapshot), &mut combined);
        combined.push_str(&payload);
        (Bytes::from(combined), Some(current_snapshot))
    } else {
        (Bytes::from(payload), None)
    }
}

struct QueryStreamContext {
    client: ErasedQueryClient,
    registry: SsrBoundaryRegistry,
    cursor: DehydrateCursor,
    next_seq: u64,
}

/// One resolved slot chunk ready to stream, paired with the updated `StateSlab` snapshot (when
/// changed) to commit via [`SsrStreamState::ack_chunk`] once the sink accepts the bytes.
pub(crate) struct ReadySlotChunk {
    pub(crate) bytes: Bytes,
    pub(crate) snapshot: Option<Vec<u8>>,
}

/// Outcome of the pre-headers Frame-1 SSR pass: either a complete Light-DOM document or a live
/// streaming session with suspended Declarative Shadow DOM slots.
pub(crate) enum PreparedSsr {
    FastPath { response: Response<()>, body: Bytes },
    Streaming(Box<SsrStreamState>),
}

/// Live runtime-agnostic streaming SSR session driving a `!Send` [`ReactiveSurface`] and optional
/// [`ErasedQueryClient`] `<QuerySuspense>` hydration stream.
pub(crate) struct SsrStreamState {
    pub(crate) response: Response<()>,
    surface: ReactiveSurface,
    backend: WebBackend,
    frame_id: u64,
    shell_out: StreamingShellOutput,
    session: StreamingSsrSession,
    pending_slots: Vec<PendingStreamSlot>,
    scan_cursor: usize,
    last_emitted_snapshot: Vec<u8>,
    initial_bytes: Option<Bytes>,
    query: Option<QueryStreamContext>,
}

impl PreparedSsr {
    /// Runs Frame 1, validates DSD slot hygiene, and returns either the buffered Light-DOM fast
    /// path or a streaming [`SsrStreamState`].
    pub(crate) fn prepare_reactive<F>(
        page: &SsrPageOptions,
        build_surface: F,
    ) -> Result<Self, SsrError>
    where
        F: FnOnce() -> ReactiveSurface,
    {
        if let Some(body) = page.shell()? {
            let control = crate::ResponseControl::new(page.response.clone());
            let response = page.commit_response(&control, false)?;
            let body = if crate::response::bodyless(response.status()) { Bytes::new() } else { body };
            return Ok(Self::FastPath { response, body });
        }
        register_web_html_tables();
        let mut surface = build_surface();
        let suspense_registry = SuspenseRegistry::new();
        let boundary_tracker = ReactiveSsrBoundaryTracker::new();
        surface.in_root_scope(|| {
            provide_context_in_scope(ScopeId::ROOT, suspense_registry.clone());
            provide_context_in_scope(ScopeId::ROOT, boundary_tracker.clone());
        });

        let control = page.install_response(&surface);
        let mut backend = (page.web_backend)();
        let mut frame_id: u64 = 1;
        flush_reactive_until_quiescent(&mut surface, &mut backend, &mut frame_id)?;

        if let Some(err) = boundary_tracker.take_error() {
            return Err(SsrError::Streaming(err));
        }

        let mut shell_out = backend.render_ssr_streaming_shell(surface.store())?;
        let has_unresolved_boundary = surface.run_in_runtime(|| suspense_registry.has_pending());
        let response = page.commit_response(&control, !shell_out.pending_slots.is_empty())?;
        if crate::response::bodyless(response.status()) {
            return Ok(Self::FastPath { response, body: Bytes::new() });
        }
        if shell_out.pending_slots.is_empty() {
            if has_unresolved_boundary {
                return Err(SsrError::Streaming(StreamingError::InvalidSlotPlacement(
                    "suspended SuspenseBoundary without an enclosing StreamingSuspense cannot stream"
                        .into(),
                )));
            }
            let state_snapshot = surface.dump_all_state();
            let html =
                render_fast_path_html(page, &backend, surface.store(), None, &state_snapshot);
            return Ok(Self::FastPath {
                response,
                body: Bytes::from(html),
            });
        }

        let initial_snapshot = surface.dump_all_state();
        let (session, initial_bytes) =
            prepare_streaming_session(page, &shell_out, None, &initial_snapshot)?;
        let pending_slots = core::mem::take(&mut shell_out.pending_slots);

        Ok(Self::Streaming(Box::new(SsrStreamState {
            response,
            surface,
            backend,
            frame_id,
            shell_out,
            session,
            pending_slots,
            scan_cursor: 0,
            last_emitted_snapshot: initial_snapshot,
            initial_bytes: Some(initial_bytes),
            query: None,
        })))
    }

    /// Runs Frame 1 with a bound [`ErasedQueryClient`] + [`SsrBoundaryRegistry`], dehydrating
    /// either the Light-DOM fast path or the streaming `seq=0` `NV0Q` v2 shell.
    pub(crate) fn prepare_reactive_query<F>(
        page: &SsrPageOptions,
        client: ErasedQueryClient,
        build_surface: F,
    ) -> Result<Self, SsrError>
    where
        F: FnOnce(ErasedQueryClient) -> ReactiveSurface,
    {
        if let Some(body) = page.shell()? {
            let control = crate::ResponseControl::new(page.response.clone());
            let response = page.commit_response(&control, false)?;
            let body = if crate::response::bodyless(response.status()) { Bytes::new() } else { body };
            return Ok(Self::FastPath { response, body });
        }
        register_web_html_tables();
        let registry = SsrBoundaryRegistry::new();
        let mut surface = build_surface(client.clone());
        surface.in_root_scope(|| {
            provide_context_in_scope(ScopeId::ROOT, registry.clone());
        });

        let control = page.install_response(&surface);
        let mut backend = (page.web_backend)();
        let mut frame_id: u64 = 1;
        flush_reactive_until_quiescent(&mut surface, &mut backend, &mut frame_id)?;

        let mut shell_out = backend.render_ssr_streaming_shell(surface.store())?;
        let has_unresolved_boundary = registry.boundaries().iter().any(|e| e.is_pending());
        let streaming = !shell_out.pending_slots.is_empty() || has_unresolved_boundary;
        let response = page.commit_response(&control, streaming)?;
        if crate::response::bodyless(response.status()) {
            return Ok(Self::FastPath { response, body: Bytes::new() });
        }
        if !streaming {
            let dehydrated = client.dehydrate_bytes()?;
            let state_snapshot = surface.dump_all_state();
            let html = render_fast_path_html(
                page,
                &backend,
                surface.store(),
                Some(&dehydrated),
                &state_snapshot,
            );
            return Ok(Self::FastPath {
                response,
                body: Bytes::from(html),
            });
        }

        let pending_slot_ids: Vec<&str> = shell_out
            .pending_slots
            .iter()
            .map(|s| s.slot_id.as_str())
            .collect();
        let mut pending_handles = registry.begin_streaming_for_slots(&pending_slot_ids);
        for slot in &shell_out.pending_slots {
            if let Some(entry) = registry.entry(&slot.slot_id) {
                for handle in entry.suspended_query_handles() {
                    if !pending_handles.contains(&handle) {
                        pending_handles.push(handle);
                    }
                }
            }
        }

        let initial_snapshot = surface.dump_all_state();
        let mut cursor = DehydrateCursor::new();
        let seq0 = client.dehydrate_initial_stream_chunk(&pending_handles, &mut cursor)?;
        let seq0_b64 = BASE64_STANDARD.encode(&seq0);
        let (session, initial_bytes) =
            prepare_streaming_session(page, &shell_out, Some(&seq0_b64), &initial_snapshot)?;
        let pending_slots = core::mem::take(&mut shell_out.pending_slots);

        Ok(Self::Streaming(Box::new(SsrStreamState {
            response,
            surface,
            backend,
            frame_id,
            shell_out,
            session,
            pending_slots,
            scan_cursor: 0,
            last_emitted_snapshot: initial_snapshot,
            initial_bytes: Some(initial_bytes),
            query: Some(QueryStreamContext {
                client,
                registry,
                cursor,
                next_seq: 1,
            }),
        })))
    }
}

impl SsrStreamState {
    #[inline]
    pub(crate) fn take_initial_bytes(&mut self) -> Bytes {
        self.initial_bytes.take().unwrap_or_default()
    }

    #[inline]
    pub(crate) fn is_done(&self) -> bool {
        self.pending_slots.is_empty()
    }

    #[inline]
    pub(crate) fn wait_for_work(&self) -> WaitForWork {
        self.surface.wait_for_work()
    }

    /// Reconciles newly ready reactive work and resets the pending-slot scan cursor.
    pub(crate) fn flush_quiescent(&mut self) -> Result<(), SsrError> {
        self.scan_cursor = 0;
        flush_reactive_until_quiescent(&mut self.surface, &mut self.backend, &mut self.frame_id)
    }

    /// Produces the next resolved slot chunk (atomic `NV0Q` delta + `StateSlab` diff + `<div slot>`)
    /// from the current scan pass, or `Ok(None)` when all remaining slots are still pending.
    pub(crate) fn next_ready_chunk(&mut self) -> Result<Option<ReadySlotChunk>, SsrError> {
        while self.scan_cursor < self.pending_slots.len() {
            let slot = &self.pending_slots[self.scan_cursor];
            match self.backend.stream_slot_state(
                self.surface.store(),
                slot.parent_node_id,
                &slot.slot_id,
            ) {
                StreamSlotState::Unmounted => {
                    self.pending_slots.remove(self.scan_cursor);
                    continue;
                }
                StreamSlotState::Pending => {
                    self.scan_cursor += 1;
                    continue;
                }
                StreamSlotState::Resolved => {}
            }

            if let Some(q) = self.query.as_ref() {
                let reg_ready = q
                    .registry
                    .entry(&slot.slot_id)
                    .is_none_or(|entry| entry.is_ready_to_flush());
                if !reg_ready {
                    self.scan_cursor += 1;
                    continue;
                }
            }

            let slot = self.pending_slots.remove(self.scan_cursor);
            let slot_chunk = if let Some(q) = self.query.as_mut() {
                let handles = q
                    .registry
                    .entry(&slot.slot_id)
                    .map(|entry| entry.query_handles())
                    .unwrap_or_default();
                q.registry.mark_flushed(&slot.slot_id);
                let delta_nv0q = q.client.dehydrate_handles_delta(&handles, &mut q.cursor)?;
                let delta_dom = self.backend.render_ssr_subtree_delta(
                    self.surface.store(),
                    slot.parent_node_id,
                    &mut self.shell_out.style_tracker,
                );
                let b64 = (nv0q_entry_count(&delta_nv0q).unwrap_or(0) > 0)
                    .then(|| BASE64_STANDARD.encode(&delta_nv0q));
                let payload = b64.as_deref().map(|b| (q.next_seq, b));
                let chunk = self
                    .session
                    .resolve_slot_delta(&slot.slot_id, &delta_dom, payload)?;
                if payload.is_some() {
                    q.next_seq = q.next_seq.saturating_add(1);
                }
                chunk
            } else {
                let delta_dom = self.backend.render_ssr_subtree_delta(
                    self.surface.store(),
                    slot.parent_node_id,
                    &mut self.shell_out.style_tracker,
                );
                self.session
                    .resolve_slot_delta(&slot.slot_id, &delta_dom, None)?
            };

            let current_snapshot = self.surface.dump_all_state();
            let (bytes, snapshot) = prepend_snapshot_if_changed(
                current_snapshot,
                &self.last_emitted_snapshot,
                slot_chunk,
            );
            return Ok(Some(ReadySlotChunk { bytes, snapshot }));
        }
        Ok(None)
    }

    /// Records that a [`ReadySlotChunk`]'s `StateSlab` snapshot was accepted by the output sink.
    #[inline]
    pub(crate) fn ack_chunk(&mut self, snapshot: Option<Vec<u8>>) {
        if let Some(snap) = snapshot {
            self.last_emitted_snapshot = snap;
        }
    }

    /// Finalizes the streaming session (`<template data-nv-stream-end></template></body></html>`),
    /// prepending any un-emitted `StateSlab` diff atomically.
    pub(crate) fn finish_trailer(&mut self) -> Option<Bytes> {
        let trailer = self.session.finish().ok()?;
        let final_snapshot = self.surface.dump_all_state();
        let (bytes, _) = prepend_snapshot_if_changed(
            final_snapshot,
            &self.last_emitted_snapshot,
            trailer,
        );
        Some(bytes)
    }
}
