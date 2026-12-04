//! `nativeview-view` / `nativeview-reactive` Server-Side Rendering ([`ReactiveSsr`]) with
//! `StateSlab` hydration snapshot embedding, adaptive Light-DOM fast path, Declarative Shadow DOM
//! `<slot>` streaming ([`StreamingSuspense`]), and immediate `< 250ms` client-disconnect
//! cancellation on [`SsrLocalPool`].

use core::marker::PhantomData;

use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use base64::Engine as _;
use bytes::Bytes;
use http::Response;
use nativeview_abi::{FrameId, SurfaceId};
use nativeview_backend_web::{
    pre_hydration_replay_script_tag, push_async_boot_script, push_modulepreload_link,
    push_stylesheet_links, streaming_http_headers, PendingStreamSlot, ReplayScope,
    SsrDocumentOptions, StreamSlotState, StreamingDocumentOptions, StreamingShellOutput,
    StreamingSsrSession, WebBackend, NV_STREAM_KEEPALIVE_COMMENT, PAGE_MOUNT_ID,
};
use nativeview_http_hyper::HttpBody;
use nativeview_reactive::SNAPSHOT_HEADER_BYTES;
use nativeview_store::NodeStore;
use nativeview_view::{table_fn, ChildTarget, MountCx, Node, ReactiveSurface, SuspenseBoundary, View};
use nativeview_web_html::{register_web_html_tables, StreamBoundary, StreamSlotRole};
use tokio::sync::{mpsc, oneshot, OwnedSemaphorePermit};

use crate::options::{SsrPageOptions, StreamPlan, FAST_PATH_HTTP_HEADERS};
use crate::render::{
    build_http_response, send_chunk_until_deadline, FINAL_TRAILER_GRACE,
    MAX_SSR_SYNC_FOLLOWUP_PASSES,
};
use crate::{SsrError, SsrLocalPool};

/// Inert script MIME type used to embed Base64 `StateSlab` snapshots with strict zero-inline-JS CSP.
pub const STATE_SNAPSHOT_SCRIPT_TYPE: &str = "application/x-nv-state";

const STATE_SNAPSHOT_OPEN: &str =
    "<script type=\"application/x-nv-state\" data-nv-state=\"snapshot\">";
const STATE_SNAPSHOT_CLOSE: &str = "</script><template data-nv-state-ack></template>";

/// Appends an inert `StateSlab` hydration snapshot payload with its parser-completion ack:
/// `<script type="application/x-nv-state" data-nv-state="snapshot">{b64}</script><template data-nv-state-ack></template>\n`.
pub fn push_state_snapshot_tag(base64_state: &str, out: &mut String) {
    out.push_str(STATE_SNAPSHOT_OPEN);
    out.push_str(base64_state);
    out.push_str(STATE_SNAPSHOT_CLOSE);
    out.push('\n');
}

/// Extracts and Base64-decodes the latest complete `StateSlab` hydration snapshot tag embedded in
/// SSR HTML (`Ok(None)` when no snapshot tag is present).
pub fn extract_state_snapshot(html: &str) -> Result<Option<Vec<u8>>, SsrError> {
    let mut rest = html;
    let mut latest_b64: Option<&str> = None;

    while let Some(pos) = rest.find(STATE_SNAPSHOT_OPEN) {
        let after_open = &rest[pos + STATE_SNAPSHOT_OPEN.len()..];
        let Some(close_pos) = after_open.find(STATE_SNAPSHOT_CLOSE) else {
            return Err(SsrError::Render(
                "unterminated application/x-nv-state snapshot tag".into(),
            ));
        };
        latest_b64 = Some(&after_open[..close_pos]);
        rest = &after_open[close_pos + STATE_SNAPSHOT_CLOSE.len()..];
    }

    let Some(b64) = latest_b64 else {
        return Ok(None);
    };
    let decoded = BASE64_STANDARD
        .decode(b64.trim())
        .map_err(|err| SsrError::Render(format!("invalid base64 StateSlab snapshot: {err}")))?;
    Ok(Some(decoded))
}

#[inline]
fn has_state_slots(snapshot: &[u8]) -> bool {
    snapshot.len() > SNAPSHOT_HEADER_BYTES
}

/// Output produced by [`ReactiveSsr::render_to_string_with_snapshot`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReactiveSsrOutput {
    /// Complete HTML5 document (including any embedded `StateSlab` hydration snapshot tag).
    pub html: String,
    /// Raw `StateSlab` binary snapshot bytes from `ReactiveSurface::dump_all_state()`.
    pub state_snapshot: Vec<u8>,
}

/// Declarative Shadow DOM streaming suspense boundary for `nativeview-view`.
///
/// Wraps [`SuspenseBoundary`] in a `StreamBoundary { suspense: slot_id }` container and stamps
/// `StreamBoundary { stream_slot: slot_id, slot_role: Some(Output) }` on its fallback branch so
/// [`WebBackend::render_ssr_streaming_shell`] emits `<slot name="nv-slot-{slot_id}">` while
/// suspended and streams `<div slot="nv-slot-{slot_id}">` out-of-order once descendant
/// [`nativeview_reactive::SuspendGuard`]s resolve.
pub struct StreamingSuspense<V, FB, FV> {
    slot_id: String,
    content: V,
    fallback: FB,
    _marker: PhantomData<fn() -> FV>,
}

impl<V: View + 'static, FV: View + 'static, FB: Fn() -> FV + 'static>
    StreamingSuspense<V, FB, FV>
{
    #[inline]
    pub fn new(slot_id: impl Into<String>, content: V, fallback: FB) -> Self {
        Self {
            slot_id: slot_id.into(),
            content,
            fallback,
            _marker: PhantomData,
        }
    }
}

impl<V: View + 'static, FV: View + 'static, FB: Fn() -> FV + 'static> View
    for StreamingSuspense<V, FB, FV>
{
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        register_web_html_tables();
        let outer_id = self.slot_id.clone();
        let slot_id = self.slot_id;
        let fallback_fn = self.fallback;

        Node::new()
            .with(table_fn(move |tx, node| {
                tx.edit::<StreamBoundary>(node).suspense(&outer_id);
            }))
            .child(SuspenseBoundary::new(self.content, move || {
                let id = slot_id.clone();
                Node::new()
                    .with(table_fn(move |tx, node| {
                        tx.edit::<StreamBoundary>(node)
                            .stream_slot(&id)
                            .slot_role(Some(StreamSlotRole::Output));
                    }))
                    .child((fallback_fn)())
            }))
            .mount(cx, target);
    }
}

/// Namespace for `nativeview-view` / `nativeview-reactive` SSR helpers.
pub struct ReactiveSsr;

impl ReactiveSsr {
    /// Synchronously renders a `nativeview-view` root into a complete Light-DOM HTML5 document,
    /// embedding any populated `StateSlab` snapshot for client hydration.
    pub fn render_to_string<V: View + 'static>(
        page: &SsrPageOptions,
        root: impl FnOnce() -> V + 'static,
    ) -> Result<String, SsrError> {
        Ok(Self::render_to_string_with_snapshot(page, root)?.html)
    }

    /// Synchronously renders a `nativeview-view` root, returning both the HTML5 document and the
    /// raw `StateSlab` snapshot bytes.
    pub fn render_to_string_with_snapshot<V: View + 'static>(
        page: &SsrPageOptions,
        root: impl FnOnce() -> V + 'static,
    ) -> Result<ReactiveSsrOutput, SsrError> {
        register_web_html_tables();
        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, root);
        let mut backend = (page.web_backend)();
        let mut frame_id = 1u64;
        flush_reactive_until_quiescent(&mut surface, &mut backend, &mut frame_id)?;

        let state_snapshot = surface.dump_all_state();
        let html = render_reactive_fast_path_html(page, &backend, surface.store(), &state_snapshot);
        Ok(ReactiveSsrOutput {
            html,
            state_snapshot,
        })
    }

    /// Renders a [`ReactiveSurface`] on `pool`'s dedicated `LocalSet` workers with adaptive
    /// Light-DOM fast path, out-of-order Declarative Shadow DOM streaming, `StateSlab` hydration
    /// snapshot embedding, and `< 250ms` client-disconnect cancellation.
    pub async fn render_stream<F>(
        pool: &SsrLocalPool,
        page: SsrPageOptions,
        plan: StreamPlan,
        build_surface: F,
    ) -> Result<Response<HttpBody>, SsrError>
    where
        F: FnOnce() -> ReactiveSurface + Send + 'static,
    {
        pool.render_reactive_streaming(page, plan, build_surface).await
    }
}

/// Synchronously renders a `nativeview-view` root into a complete HTML5 document (embedding any
/// populated `StateSlab` snapshot for hydration).
pub fn render_reactive_to_string<V: View + 'static>(
    page: &SsrPageOptions,
    root: impl FnOnce() -> V + 'static,
) -> Result<String, SsrError> {
    ReactiveSsr::render_to_string(page, root)
}

/// Renders a [`ReactiveSurface`] on `pool`'s dedicated `LocalSet` workers, streaming out-of-order
/// Declarative Shadow DOM slots when suspended or taking the buffered Light-DOM fast path when
/// zero slots suspend.
pub async fn render_reactive_stream<F>(
    pool: &SsrLocalPool,
    page: SsrPageOptions,
    plan: StreamPlan,
    build_surface: F,
) -> Result<Response<HttpBody>, SsrError>
where
    F: FnOnce() -> ReactiveSurface + Send + 'static,
{
    ReactiveSsr::render_stream(pool, page, plan, build_surface).await
}

fn flush_reactive_until_quiescent(
    surface: &mut ReactiveSurface,
    backend: &mut WebBackend,
    frame_id: &mut u64,
) -> Result<(), SsrError> {
    if !surface.is_mounted() {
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

fn render_reactive_fast_path_html(
    page: &SsrPageOptions,
    backend: &WebBackend,
    store: &NodeStore,
    state_snapshot: &[u8],
) -> String {
    let mut head_extra = String::new();
    push_stylesheet_links(&page.stylesheet_links, &mut head_extra);
    if let Some(extra) = page.head_extra.as_deref().filter(|s| !s.is_empty()) {
        head_extra.push_str(extra);
        if !extra.ends_with('\n') {
            head_extra.push('\n');
        }
    }
    push_modulepreload_link(page.modulepreload_src.as_deref(), &mut head_extra);

    let mut body_scripts = String::with_capacity(state_snapshot.len().saturating_mul(2) + 160);
    if has_state_slots(state_snapshot) {
        let b64 = BASE64_STANDARD.encode(state_snapshot);
        push_state_snapshot_tag(&b64, &mut body_scripts);
    }
    body_scripts.push_str("<template data-nv-stream-end></template>\n");
    push_async_boot_script(page.async_boot_src.as_deref(), &mut body_scripts);
    if let Some(extra) = page.body_scripts.as_deref().filter(|s| !s.is_empty()) {
        body_scripts.push_str(extra);
        if !extra.ends_with('\n') {
            body_scripts.push('\n');
        }
    }

    let doc_opts = SsrDocumentOptions {
        title: page.title.clone(),
        description: page.description.clone(),
        lang: page.lang.clone(),
        head_extra: (!head_extra.is_empty()).then_some(head_extra),
        body_scripts: Some(body_scripts),
        enable_event_replay: page.enable_event_replay,
        style_nonce: page.style_nonce.clone(),
        ..SsrDocumentOptions::default()
    };

    backend.render_ssr_document(store, &doc_opts)
}

fn prepare_reactive_streaming_session(
    page: &SsrPageOptions,
    shell_out: &StreamingShellOutput,
    initial_state_snapshot: &[u8],
) -> Result<(StreamingSsrSession, Bytes), SsrError> {
    let mut doc_opts = StreamingDocumentOptions::from_streaming_shell(&page.title, shell_out);
    doc_opts.lang = page.lang.clone();
    doc_opts.description = page.description.clone();
    doc_opts.stylesheet_links = page.stylesheet_links.clone();
    doc_opts.head_extra = page.head_extra.clone();
    doc_opts.body_scripts = page.body_scripts.clone();
    doc_opts.style_nonce = page.style_nonce.clone();

    let mut head_scripts = String::new();
    push_modulepreload_link(page.modulepreload_src.as_deref(), &mut head_scripts);

    let expected_slots: Vec<String> = shell_out
        .pending_slots
        .iter()
        .map(|s| s.slot_id.clone())
        .collect();
    let mut session = StreamingSsrSession::new(doc_opts, expected_slots);

    let mut initial = session.begin_shell_with_head_scripts(&shell_out.ssr.html, &head_scripts)?;
    if page.enable_event_replay {
        initial.push_str(&pre_hydration_replay_script_tag(
            PAGE_MOUNT_ID,
            ReplayScope::Page,
        ));
        initial.push('\n');
    }

    if has_state_slots(initial_state_snapshot) {
        let b64 = BASE64_STANDARD.encode(initial_state_snapshot);
        push_state_snapshot_tag(&b64, &mut initial);
    }

    if let Some(src) = page.async_boot_src.as_deref() {
        initial.push_str(&session.emit_async_boot_script(src)?);
    }

    Ok((session, Bytes::from(initial)))
}

/// Executes one reactive streaming SSR render on its dedicated `LocalSet` worker, holding
/// `_render_slot` until completion, `plan.total_deadline`, or client disconnect.
pub(crate) async fn execute_reactive_render_streaming<F>(
    page: SsrPageOptions,
    plan: StreamPlan,
    build_surface: F,
    headers_tx: oneshot::Sender<Result<Response<HttpBody>, SsrError>>,
    _render_slot: OwnedSemaphorePermit,
) where
    F: FnOnce() -> ReactiveSurface + Send + 'static,
{
    register_web_html_tables();
    let mut surface = build_surface();
    let mut backend = (page.web_backend)();
    let mut frame_id: u64 = 1;

    if let Err(err) = flush_reactive_until_quiescent(&mut surface, &mut backend, &mut frame_id) {
        let _ = headers_tx.send(Err(err));
        return;
    }

    let mut shell_out = match backend.render_ssr_streaming_shell(surface.store()) {
        Ok(out) => out,
        Err(err) => {
            let _ = headers_tx.send(Err(SsrError::Streaming(err)));
            return;
        }
    };

    // Adaptive Fast Path: zero pending streaming slots -> plain Light-DOM `HttpBody::Full`.
    if shell_out.pending_slots.is_empty() {
        let state_snapshot = surface.dump_all_state();
        let html = render_reactive_fast_path_html(&page, &backend, surface.store(), &state_snapshot);
        let resp = build_http_response(
            page.status,
            &FAST_PATH_HTTP_HEADERS,
            HttpBody::full(Bytes::from(html)),
        );
        let _ = headers_tx.send(resp);
        return;
    }

    // Streaming Path: build initial DSD shell + optional initial StateSlab snapshot pre-headers.
    let initial_snapshot = surface.dump_all_state();
    let (mut session, initial_bytes) =
        match prepare_reactive_streaming_session(&page, &shell_out, &initial_snapshot) {
            Ok(parts) => parts,
            Err(err) => {
                let _ = headers_tx.send(Err(err));
                return;
            }
        };

    let (tx, rx) = mpsc::channel::<Bytes>(plan.channel_capacity.max(1));
    if tx.try_send(initial_bytes).is_err() {
        let _ = headers_tx.send(Err(SsrError::PoolClosed));
        return;
    }

    let stream_headers = streaming_http_headers();
    let resp = match build_http_response(page.status, &stream_headers, HttpBody::stream(rx)) {
        Ok(r) => r,
        Err(err) => {
            let _ = headers_tx.send(Err(err));
            return;
        }
    };

    if headers_tx.send(Ok(resp)).is_err() {
        return;
    }

    let mut pending_slots: Vec<PendingStreamSlot> = core::mem::take(&mut shell_out.pending_slots);

    let deadline = tokio::time::sleep(plan.total_deadline);
    tokio::pin!(deadline);

    let mut keepalive = (!plan.keepalive_interval.is_zero()).then(|| {
        let mut iv = tokio::time::interval_at(
            tokio::time::Instant::now() + plan.keepalive_interval,
            plan.keepalive_interval,
        );
        iv.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        iv
    });

    while !pending_slots.is_empty() {
        tokio::select! {
            biased;
            _ = tx.closed() => return,
            _ = &mut deadline => break,
            _ = async {
                match keepalive.as_mut() {
                    Some(iv) => {
                        iv.tick().await;
                    }
                    None => core::future::pending::<()>().await,
                }
            } => {
                if !send_chunk_until_deadline(
                    &tx,
                    &mut deadline,
                    Bytes::from_static(NV_STREAM_KEEPALIVE_COMMENT.as_bytes()),
                )
                .await
                {
                    if tx.is_closed() {
                        return;
                    }
                    break;
                }
            }
            _ = surface.wait_for_work() => {
                if flush_reactive_until_quiescent(&mut surface, &mut backend, &mut frame_id).is_err() {
                    break;
                }

                let mut still_pending = Vec::with_capacity(pending_slots.len());
                let mut stream_aborted = false;
                let mut should_break = false;

                for slot in pending_slots.drain(..) {
                    if stream_aborted || should_break {
                        still_pending.push(slot);
                        continue;
                    }
                    match backend.stream_slot_state(surface.store(), slot.parent_node_id, &slot.slot_id) {
                        StreamSlotState::Unmounted => continue,
                        StreamSlotState::Pending => {
                            still_pending.push(slot);
                            continue;
                        }
                        StreamSlotState::Resolved => {}
                    }

                    let delta_dom = backend.render_ssr_subtree_delta(
                        surface.store(),
                        slot.parent_node_id,
                        &mut shell_out.style_tracker,
                    );
                    let chunk = match session.resolve_slot_delta(&slot.slot_id, &delta_dom, None) {
                        Ok(chunk) => chunk,
                        Err(_) => {
                            should_break = true;
                            continue;
                        }
                    };

                    if !send_chunk_until_deadline(&tx, &mut deadline, Bytes::from(chunk)).await {
                        if tx.is_closed() {
                            stream_aborted = true;
                        } else {
                            should_break = true;
                        }
                    }
                }

                if stream_aborted {
                    return;
                }
                pending_slots = still_pending;
                if should_break {
                    break;
                }
            }
        }
    }

    if tx.is_closed() {
        return;
    }

    // Emit finalized post-stream StateSlab snapshot if state mutated since initial shell.
    let final_snapshot = surface.dump_all_state();
    if has_state_slots(&final_snapshot) && final_snapshot != initial_snapshot {
        let mut snap_tag = String::with_capacity(final_snapshot.len().saturating_mul(2) + 128);
        push_state_snapshot_tag(&BASE64_STANDARD.encode(&final_snapshot), &mut snap_tag);
        if !send_chunk_until_deadline(&tx, &mut deadline, Bytes::from(snap_tag)).await
            && tx.is_closed()
        {
            return;
        }
    }

    if let Ok(trailer) = session.finish() {
        let wait = deadline
            .deadline()
            .saturating_duration_since(tokio::time::Instant::now())
            .max(FINAL_TRAILER_GRACE);
        let _ = tokio::time::timeout(wait, tx.send(Bytes::from(trailer))).await;
    }
}
