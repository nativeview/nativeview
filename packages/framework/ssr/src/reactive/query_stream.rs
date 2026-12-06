//! `nativeview-view` + `nativeview-query-view` streaming SSR orchestrator uniting
//! [`ReactiveSurface`], [`SsrBoundaryRegistry`], atomic per-slot `NV0Q` v2 query dehydration
//! (`DehydrateCursor`), and optional `StateSlab` hydration snapshots.

use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use base64::Engine as _;
use bytes::Bytes;
use http::Response;
use nativeview_backend_web::{
    pre_hydration_replay_script_tag, push_async_boot_script, push_modulepreload_link,
    push_query_payload_tag, push_stylesheet_links, streaming_http_headers, PendingStreamSlot,
    ReplayScope, SsrDocumentOptions, StreamSlotState, StreamingDocumentOptions,
    StreamingShellOutput, StreamingSsrSession, WebBackend, NV_STREAM_KEEPALIVE_COMMENT,
    PAGE_MOUNT_ID,
};
use nativeview_http_hyper::HttpBody;
use nativeview_query::{nv0q_entry_count, DehydrateCursor, QueryHandle};
use nativeview_query_view::{ErasedQueryClient, SsrBoundaryRegistry};
use nativeview_reactive::{provide_context_in_scope, ScopeId};
use nativeview_store::NodeStore;
use nativeview_view::ReactiveSurface;
use nativeview_web_html::register_web_html_tables;
use tokio::sync::{mpsc, oneshot, OwnedSemaphorePermit};

use crate::options::{SsrPageOptions, StreamPlan, FAST_PATH_HTTP_HEADERS};
use crate::reactive::flush_reactive_until_quiescent;
use crate::reactive::snapshot::{has_state_slots, push_state_snapshot_tag};
use crate::render::{build_http_response, send_chunk_until_deadline, FINAL_TRAILER_GRACE};
use crate::SsrError;

fn render_reactive_query_fast_path(
    page: &SsrPageOptions,
    backend: &WebBackend,
    store: &NodeStore,
    client: &ErasedQueryClient,
    state_snapshot: &[u8],
) -> Result<Response<HttpBody>, SsrError> {
    let dehydrated = client.dehydrate_bytes()?;

    let mut head_extra = String::new();
    push_stylesheet_links(&page.stylesheet_links, &mut head_extra);
    if let Some(extra) = page.head_extra.as_deref().filter(|s| !s.is_empty()) {
        head_extra.push_str(extra);
        if !extra.ends_with('\n') {
            head_extra.push('\n');
        }
    }
    push_modulepreload_link(page.modulepreload_src.as_deref(), &mut head_extra);

    let mut body_scripts = String::with_capacity(
        dehydrated.len().saturating_mul(2) + state_snapshot.len().saturating_mul(2) + 192,
    );
    if nv0q_entry_count(&dehydrated).unwrap_or(0) > 0 {
        let b64 = BASE64_STANDARD.encode(&dehydrated);
        push_query_payload_tag(0, None, &b64, &mut body_scripts);
    }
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

    let html = backend.render_ssr_document(store, &doc_opts);
    build_http_response(
        page.status,
        &FAST_PATH_HTTP_HEADERS,
        HttpBody::full(Bytes::from(html)),
    )
}

fn prepare_reactive_query_streaming_session(
    page: &SsrPageOptions,
    shell_out: &StreamingShellOutput,
    pending_handles: &[QueryHandle],
    client: &ErasedQueryClient,
    initial_state_snapshot: &[u8],
) -> Result<(StreamingSsrSession, DehydrateCursor, Bytes), SsrError> {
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

    // Always emit `seq=0` + `data-nv-q-ack="0"` on the streaming path strictly before
    // `async_boot_src` for deterministic mid-stream WASM hydration.
    let mut cursor = DehydrateCursor::new();
    let seq0 = client.dehydrate_initial_stream_chunk(pending_handles, &mut cursor)?;
    let seq0_b64 = BASE64_STANDARD.encode(&seq0);
    initial.push_str(&session.emit_query_payload(0, &seq0_b64)?);

    if has_state_slots(initial_state_snapshot) {
        let b64 = BASE64_STANDARD.encode(initial_state_snapshot);
        push_state_snapshot_tag(&b64, &mut initial);
    }

    if let Some(src) = page.async_boot_src.as_deref() {
        initial.push_str(&session.emit_async_boot_script(src)?);
    }

    Ok((session, cursor, Bytes::from(initial)))
}

/// Executes one reactive + query streaming SSR render on its dedicated `LocalSet` worker, holding
/// `_render_slot` until completion, `plan.total_deadline`, or client disconnect.
pub(crate) async fn execute_reactive_query_render_streaming<F>(
    page: SsrPageOptions,
    plan: StreamPlan,
    client: ErasedQueryClient,
    build_surface: F,
    headers_tx: oneshot::Sender<Result<Response<HttpBody>, SsrError>>,
    _render_slot: OwnedSemaphorePermit,
) where
    F: FnOnce(ErasedQueryClient) -> ReactiveSurface + Send + 'static,
{
    register_web_html_tables();
    let registry = SsrBoundaryRegistry::new();
    let mut surface = build_surface(client.clone());
    surface.in_root_scope(|| {
        provide_context_in_scope(ScopeId::ROOT, registry.clone());
    });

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

    let has_unresolved_boundary = registry.boundaries().iter().any(|e| e.is_pending());
    if shell_out.pending_slots.is_empty() && !has_unresolved_boundary {
        let state_snapshot = surface.dump_all_state();
        let resp = render_reactive_query_fast_path(
            &page,
            &backend,
            surface.store(),
            &client,
            &state_snapshot,
        );
        let _ = headers_tx.send(resp);
        return;
    }

    let pending_handles = registry.begin_streaming();
    #[cfg(debug_assertions)]
    for slot in &shell_out.pending_slots {
        debug_assert!(
            registry.entry(&slot.slot_id).is_none_or(|e| e.is_pending()),
            "streaming shell slot `{}` must remain pending after begin_streaming()",
            slot.slot_id
        );
    }

    let initial_snapshot = surface.dump_all_state();
    let (mut session, mut cursor, initial_bytes) = match prepare_reactive_query_streaming_session(
        &page,
        &shell_out,
        &pending_handles,
        &client,
        &initial_snapshot,
    ) {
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
    let mut next_seq: u64 = 1;
    let mut last_emitted_snapshot = initial_snapshot;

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
                    let reg_entry = registry.entry(&slot.slot_id);
                    let reg_ready = reg_entry
                        .as_ref()
                        .is_none_or(|entry| entry.is_ready_to_flush());
                    if !reg_ready {
                        still_pending.push(slot);
                        continue;
                    }

                    let handles = reg_entry
                        .map(|entry| entry.query_handles())
                        .unwrap_or_default();
                    registry.mark_flushed(&slot.slot_id);
                    let delta_nv0q = match client.dehydrate_handles_delta(&handles, &mut cursor) {
                        Ok(bytes) => bytes,
                        Err(_) => {
                            should_break = true;
                            continue;
                        }
                    };
                    let delta_dom = backend.render_ssr_subtree_delta(
                        surface.store(),
                        slot.parent_node_id,
                        &mut shell_out.style_tracker,
                    );

                    // One atomic chunk: slot-bound `NV0Q` strictly BEFORE `<div slot>` + ack.
                    let b64 = (nv0q_entry_count(&delta_nv0q).unwrap_or(0) > 0)
                        .then(|| BASE64_STANDARD.encode(&delta_nv0q));
                    let payload = b64.as_deref().map(|b64| (next_seq, b64));
                    let slot_chunk = match session.resolve_slot_delta(&slot.slot_id, &delta_dom, payload) {
                        Ok(chunk) => chunk,
                        Err(_) => {
                            should_break = true;
                            continue;
                        }
                    };
                    if payload.is_some() {
                        next_seq = next_seq.saturating_add(1);
                    }

                    let current_snapshot = surface.dump_all_state();
                    let snapshot_changed = current_snapshot != last_emitted_snapshot;
                    let chunk = if snapshot_changed {
                        let mut combined = String::with_capacity(
                            current_snapshot.len().saturating_mul(2) + slot_chunk.len() + 128,
                        );
                        push_state_snapshot_tag(
                            &BASE64_STANDARD.encode(&current_snapshot),
                            &mut combined,
                        );
                        combined.push_str(&slot_chunk);
                        combined
                    } else {
                        slot_chunk
                    };

                    if !send_chunk_until_deadline(&tx, &mut deadline, Bytes::from(chunk)).await {
                        if tx.is_closed() {
                            stream_aborted = true;
                        } else {
                            should_break = true;
                        }
                    } else if snapshot_changed {
                        last_emitted_snapshot = current_snapshot;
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

    if let Ok(trailer) = session.finish() {
        let final_snapshot = surface.dump_all_state();
        let payload = if final_snapshot != last_emitted_snapshot {
            let mut combined = String::with_capacity(
                final_snapshot.len().saturating_mul(2) + trailer.len() + 128,
            );
            push_state_snapshot_tag(&BASE64_STANDARD.encode(&final_snapshot), &mut combined);
            combined.push_str(&trailer);
            combined
        } else {
            trailer
        };
        let wait = deadline
            .deadline()
            .saturating_duration_since(tokio::time::Instant::now())
            .max(FINAL_TRAILER_GRACE);
        let _ = tokio::time::timeout(wait, tx.send(Bytes::from(payload))).await;
    }
}
