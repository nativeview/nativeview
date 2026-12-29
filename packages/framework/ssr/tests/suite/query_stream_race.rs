//! Regression tests proving streaming `<QuerySuspense>` SSR keeps `seq=0` strictly consistent
//! with the emitted Suspense fallback shell even when a pending query settles before
//! `dehydrate_initial_stream_chunk`, delivering the settled `NV0Q` payload in chunk 1 alongside
//! the replacement slot HTML, and verifying `HydrationStrategy::Intent`/`Paint` in streaming SSR.

use core::time::Duration;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use base64::Engine as _;
use bytes::Bytes;
use nativeview_abi::{FrameId, SurfaceId};
use nativeview_query::{nv0q_entry_count, QueryOptions};
use nativeview_query_view::{
    erased_query_client, erased_ssr_query_client, use_query_with, ErasedQueryClient,
    QueryClientProvider, QuerySuspense,
};
use nativeview_rpc::{
    procedures, BoxFuture, CborCodec, RawCall, RawReply, ReplyKind, RpcCodec, Transport,
    TransportError,
};
use nativeview_ssr::{
    render_reactive_query_stream, HydrationMode, SsrLocalPool, SsrLocalPoolConfig, SsrPageOptions,
    StreamPlan,
};
use nativeview_view::{Node, ReactiveSurface, Text};
use tokio::sync::Notify;

use super::support::{collect_all_html, read_next_chunk, web_backend};

procedures! {
    query RaceItem = "ssr.race.v1.Items/Get" (u64) -> String, ();
}

#[derive(Clone)]
struct ControlledTransport {
    calls: Arc<AtomicUsize>,
    slow_gate: Arc<Notify>,
    settle_on_first_call: bool,
}

impl Transport for ControlledTransport {
    fn call_raw<'a>(&'a self, req: RawCall) -> BoxFuture<'a, Result<RawReply, TransportError>> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        let gate = Arc::clone(&self.slow_gate);
        let fast = self.settle_on_first_call;
        Box::pin(async move {
            let id: u64 = CborCodec::default()
                .decode_bounded(&req.body)
                .expect("decode args");
            if id != 1 && !fast {
                gate.notified().await;
            }
            let mut body = Vec::new();
            CborCodec::default()
                .encode_into(&format!("ITEM_{id}"), &mut body)
                .expect("encode reply");
            Ok(RawReply {
                http_status: 200,
                kind: ReplyKind::Ok,
                invalidated_tags: Vec::new(),
                invalidate_all: false,
                body: Bytes::from(body),
            })
        })
    }
}

fn extract_nv0q_blobs(html: &str) -> Vec<(u64, Vec<u8>)> {
    let mut out = Vec::new();
    let mut rest = html;
    let marker = "<script type=\"application/x-nv-query\"";
    while let Some(pos) = rest.find(marker) {
        let after = &rest[pos + marker.len()..];
        let open_end = after.find('>').expect("script open end");
        let open_attrs = &after[..open_end];
        let seq = open_attrs
            .find("data-nv-seq=\"")
            .and_then(|s| {
                let tail = &open_attrs[s + "data-nv-seq=\"".len()..];
                let end = tail.find('"')?;
                tail[..end].parse::<u64>().ok()
            })
            .unwrap_or(0);
        let body_start = &after[open_end + 1..];
        let close = body_start.find("</script>").expect("script close");
        let b64 = body_start[..close].trim();
        let bytes = BASE64_STANDARD.decode(b64).expect("valid base64 NV0Q");
        out.push((seq, bytes));
        rest = &body_start[close + "</script>".len()..];
    }
    out
}

#[tokio::test]
async fn query_stream_raced_settlement_keeps_shell_pending_and_delivers_payload_in_chunk_1() {
    let pool = SsrLocalPool::with_config(SsrLocalPoolConfig::default().with_worker_count(1))
        .expect("pool init");
    let gate = Arc::new(Notify::new());
    let ssr_transport = ControlledTransport {
        calls: Arc::new(AtomicUsize::new(0)),
        slow_gate: Arc::clone(&gate),
        settle_on_first_call: false,
    };
    let ssr_client = erased_ssr_query_client(ssr_transport);
    // Pre-seed fast query `1` so shell renders it immediately; leave slow query `2` unsettled.
    ssr_client
        .set_query_data::<RaceItem>(&1, "ITEM_1".to_owned())
        .expect("seed fast");

    let page = SsrPageOptions::new("Query Stream Race", web_backend)
        .with_async_boot_src("/app.js")
        .with_hydration_strategy(HydrationMode::Intent)
        .with_style_nonce("race-nonce");

    let resp = render_reactive_query_stream(
        &pool,
        page,
        StreamPlan::default().with_total_deadline(Duration::from_secs(5)),
        ssr_client,
        move |client: ErasedQueryClient| {
            ReactiveSurface::new(SurfaceId::ROOT, move || {
                QueryClientProvider::new(client.clone(), || {
                    let fast = use_query_with::<RaceItem>(1, QueryOptions::default());
                    Node::new()
                        .child(Text(move || {
                            fast.data().map(|s| (*s).clone()).unwrap_or_default()
                        }))
                        .child(
                            QuerySuspense::new(
                                || {
                                    let slow =
                                        use_query_with::<RaceItem>(2, QueryOptions::default());
                                    slow.render_suspended(|val| Text((*val).clone()))
                                },
                                || Text("FALLBACK_SLOW"),
                            )
                            .id("slow"),
                        )
                })
            })
        },
    )
    .await
    .expect("streaming query response");

    let mut body = resp.into_body();
    let shell = tokio::time::timeout(Duration::from_secs(2), read_next_chunk(&mut body))
        .await
        .expect("shell timeout")
        .expect("shell chunk");

    // Shell emits Suspense fallback, Intent hydration boot script with nonce, and seq=0 NV0Q.
    assert!(shell.contains("ITEM_1"), "{shell}");
    assert!(shell.contains("FALLBACK_SLOW"), "{shell}");
    assert!(shell.contains("nv-slot-slow"), "{shell}");
    assert!(shell.contains("data-nv-early-link-taps nonce=\"race-nonce\""), "{shell}");
    assert!(shell.contains("data-nv-boot-strategy=\"intent\""), "{shell}");

    let shell_blobs = extract_nv0q_blobs(&shell);
    assert_eq!(shell_blobs.len(), 1);
    assert_eq!(shell_blobs[0].0, 0);

    // Hydrate a fresh client from seq=0 ONLY: fast item is settled, slow item MUST be StreamPending
    // so client initial hydration matches the Suspense fallback HTML in the shell!
    let client_calls = Arc::new(AtomicUsize::new(0));
    let cli = erased_query_client(ControlledTransport {
        calls: Arc::clone(&client_calls),
        slow_gate: Arc::new(Notify::new()),
        settle_on_first_call: true,
    });
    assert_eq!(cli.hydrate_bytes(&shell_blobs[0].1).expect("hydrate seq0"), 2);
    let h1 = cli
        .subscribe::<RaceItem>(&1, QueryOptions::default())
        .expect("sub 1");
    let h2 = cli
        .subscribe::<RaceItem>(&2, QueryOptions::default())
        .expect("sub 2");
    assert_eq!(cli.read::<RaceItem>(h1).data.as_deref(), Some(&"ITEM_1".to_owned()));
    let slow_snap = cli.read::<RaceItem>(h2);
    assert!(slow_snap.is_stream_pending && slow_snap.data.is_none());

    // Now resolve the slow query -> chunk 1 must carry non-empty seq=1 NV0Q + replacement HTML!
    gate.notify_waiters();
    let rest = collect_all_html(body).await;
    assert!(rest.contains("slot=\"nv-slot-slow\""), "{rest}");
    assert!(rest.contains("ITEM_2"), "{rest}");

    let chunk_blobs = extract_nv0q_blobs(&rest);
    assert_eq!(chunk_blobs.len(), 1, "chunk 1 must carry settled NV0Q delta: {rest}");
    assert_eq!(chunk_blobs[0].0, 1);
    assert_eq!(nv0q_entry_count(&chunk_blobs[0].1), Some(1));

    // Hydrate chunk 1 on client -> slow item resolves with 0 client RPC calls!
    assert_eq!(
        cli.hydrate_stream_chunk_bytes(&chunk_blobs[0].1)
            .expect("hydrate seq1"),
        1
    );
    assert_eq!(
        cli.read::<RaceItem>(h2).data.as_deref(),
        Some(&"ITEM_2".to_owned())
    );
    assert_eq!(client_calls.load(Ordering::SeqCst), 0);

    // Verify client ReactiveSurface renders matching hydrated output cleanly.
    let mut client_surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        QueryClientProvider::new(cli, || {
            let q1 = use_query_with::<RaceItem>(1, QueryOptions::default());
            let q2 = use_query_with::<RaceItem>(2, QueryOptions::default());
            Node::new()
                .child(Text(move || q1.data().map(|s| (*s).clone()).unwrap_or_default()))
                .child(Text(move || q2.data().map(|s| (*s).clone()).unwrap_or_default()))
        })
    });
    let _ = client_surface.reconcile(FrameId(1));
    let rendered = web_backend().render_html(client_surface.store());
    assert!(rendered.contains("ITEM_1") && rendered.contains("ITEM_2"), "{rendered}");
}

#[test]
fn deterministic_post_shell_pre_dehydrate_settlement_produces_zero_hydration_mismatch() {
    use nativeview_backend_web::{StreamingDocumentOptions, StreamingSsrSession};
    use nativeview_query::DehydrateCursor;
    use nativeview_query_view::SsrBoundaryRegistry;
    use nativeview_reactive::{provide_context_in_scope, ScopeId};
    use nativeview_view::MountBudget;
    use nativeview_web_html::register_web_html_tables;

    register_web_html_tables();
    let gate = Arc::new(Notify::new());
    let ssr_client = erased_ssr_query_client(ControlledTransport {
        calls: Arc::new(AtomicUsize::new(0)),
        slow_gate: gate,
        settle_on_first_call: false,
    });
    let registry = SsrBoundaryRegistry::new();
    let client_for_surface = ssr_client.clone();

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        QueryClientProvider::new(client_for_surface.clone(), || {
            QuerySuspense::new(
                || {
                    let q = use_query_with::<RaceItem>(42, QueryOptions::default());
                    q.render_suspended(|val| Text((*val).clone()))
                },
                || Text("FALLBACK_42"),
            )
            .id("raced")
        })
    });
    surface.in_root_scope(|| {
        provide_context_in_scope(ScopeId::ROOT, MountBudget::EAGER);
        provide_context_in_scope(ScopeId::ROOT, registry.clone());
    });
    let mut backend = web_backend();
    surface.commit_to(FrameId(1), &mut backend).expect("frame 1");
    let noop = core::task::Waker::noop();
    let _ = surface.poll_work(noop);
    surface.commit_to(FrameId(2), &mut backend).expect("frame 2");

    let mut shell_out = backend
        .render_ssr_streaming_shell(surface.store())
        .expect("shell");
    assert!(shell_out.ssr.html.contains("FALLBACK_42"), "{}", shell_out.ssr.html);
    assert_eq!(shell_out.pending_slots.len(), 1);
    let pending_slot_ids: Vec<&str> = shell_out
        .pending_slots
        .iter()
        .map(|s| s.slot_id.as_str())
        .collect();
    let pending_handles = registry.begin_streaming_for_slots(&pending_slot_ids);
    assert_eq!(pending_handles.len(), 1);
    let slot = shell_out.pending_slots.remove(0);

    // DETERMINISTIC RACE: the query settles in `ssr_client` AFTER the Suspense fallback shell
    // rendered and BEFORE `dehydrate_initial_stream_chunk` runs!
    ssr_client
        .set_query_data::<RaceItem>(&42, "RACED_42".to_owned())
        .expect("settle before seq0");

    let mut cursor = DehydrateCursor::new();
    let seq0 = ssr_client
        .dehydrate_initial_stream_chunk(&pending_handles, &mut cursor)
        .expect("seq0");
    assert!(cursor.is_empty(), "pending handle must NOT be marked emitted in cursor");

    // Client hydrating seq=0 sees StreamPending (matching fallback HTML -> 0 hydration mismatch!).
    let cli_calls = Arc::new(AtomicUsize::new(0));
    let cli = erased_query_client(ControlledTransport {
        calls: Arc::clone(&cli_calls),
        slow_gate: Arc::new(Notify::new()),
        settle_on_first_call: true,
    });
    assert_eq!(cli.hydrate_bytes(&seq0).expect("hydrate seq0"), 1);

    let mut client_surface = ReactiveSurface::new(SurfaceId::ROOT, {
        let cli = cli.clone();
        move || {
            QueryClientProvider::new(cli, || {
                QuerySuspense::new(
                    || {
                        let q = use_query_with::<RaceItem>(42, QueryOptions::default());
                        q.render_suspended(|val| Text((*val).clone()))
                    },
                    || Text("FALLBACK_42"),
                )
                .id("raced")
            })
        }
    });
    client_surface.in_root_scope(|| {
        provide_context_in_scope(ScopeId::ROOT, MountBudget::EAGER);
    });
    let mut client_backend = web_backend();
    client_surface
        .commit_to(FrameId(1), &mut client_backend)
        .expect("client frame 1");
    let client_seq0_html = client_backend.render_html(client_surface.store());
    assert!(
        client_seq0_html.contains("FALLBACK_42") && !client_seq0_html.contains("RACED_42"),
        "seq=0 client render must match Suspense fallback shell without prematurely showing RACED_42: {client_seq0_html}"
    );
    assert_eq!(cli_calls.load(Ordering::SeqCst), 0);

    // Server flushes resolved subtree + chunk 1 NV0Q delta!
    let _ = surface.poll_work(noop);
    surface.commit_to(FrameId(3), &mut backend).expect("frame 3");
    let handles = registry.entry(&slot.slot_id).unwrap().query_handles();
    let delta = ssr_client
        .dehydrate_handles_delta(&handles, &mut cursor)
        .expect("delta");
    assert_eq!(nv0q_entry_count(&delta), Some(1));

    let delta_dom = backend.render_ssr_subtree_delta(
        surface.store(),
        slot.parent_node_id,
        &mut shell_out.style_tracker,
    );
    assert!(delta_dom.html.contains("RACED_42"), "{}", delta_dom.html);
    let doc_opts = StreamingDocumentOptions::from_streaming_shell("Race", &shell_out);
    let mut session = StreamingSsrSession::new(doc_opts, vec![slot.slot_id.clone()]);
    let _ = session.begin_shell(&shell_out.ssr.html).expect("begin");
    let delta_b64 = BASE64_STANDARD.encode(&delta);
    let chunk1 = session
        .resolve_slot_delta(&slot.slot_id, &delta_dom, Some((1, &delta_b64)))
        .expect("resolve slot");
    assert!(chunk1.contains("data-nv-seq=\"1\""));
    assert!(chunk1.contains("RACED_42"));

    // Client applies chunk 1 and transitions directly to RACED_42 with 0 extra RPCs!
    assert_eq!(cli.hydrate_stream_chunk_bytes(&delta).expect("chunk 1"), 1);
    let _ = client_surface.poll_work(noop);
    client_surface
        .commit_to(FrameId(2), &mut client_backend)
        .expect("client frame 2");
    let client_seq1_html = client_backend.render_html(client_surface.store());
    assert!(
        client_seq1_html.contains("RACED_42") && !client_seq1_html.contains("FALLBACK_42"),
        "chunk 1 client render must transition to RACED_42: {client_seq1_html}"
    );
    assert_eq!(cli_calls.load(Ordering::SeqCst), 0);
}

#[test]
fn shared_already_settled_handle_in_pending_boundary_stays_settled_in_seq0_and_slot_stays_unflushed()
{
    use nativeview_query::DehydrateCursor;
    use nativeview_query_view::SsrBoundaryRegistry;
    use nativeview_reactive::{provide_context_in_scope, ScopeId};
    use nativeview_view::MountBudget;
    use nativeview_web_html::register_web_html_tables;

    register_web_html_tables();
    let gate = Arc::new(Notify::new());
    let ssr_client = erased_ssr_query_client(ControlledTransport {
        calls: Arc::new(AtomicUsize::new(0)),
        slow_gate: gate,
        settle_on_first_call: false,
    });
    // Query 1 is already settled before shell render and shared by shell/B1 AND pending B2.
    ssr_client
        .set_query_data::<RaceItem>(&1, "SHARED_1".to_owned())
        .expect("seed shared");
    let registry = SsrBoundaryRegistry::new();
    let client_for_surface = ssr_client.clone();

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        QueryClientProvider::new(client_for_surface.clone(), || {
            let shell_q = use_query_with::<RaceItem>(1, QueryOptions::default());
            Node::new()
                .child(Text(move || {
                    shell_q.data().map(|s| (*s).clone()).unwrap_or_default()
                }))
                .child(
                    QuerySuspense::new(
                        || {
                            let shared = use_query_with::<RaceItem>(1, QueryOptions::default());
                            let slow = use_query_with::<RaceItem>(2, QueryOptions::default());
                            Node::new()
                                .child(shared.render_suspended(|v| Text((*v).clone())))
                                .child(slow.render_suspended(|v| Text((*v).clone())))
                        },
                        || Text("FALLBACK_B2"),
                    )
                    .id("b2"),
                )
        })
    });
    surface.in_root_scope(|| {
        provide_context_in_scope(ScopeId::ROOT, MountBudget::EAGER);
        provide_context_in_scope(ScopeId::ROOT, registry.clone());
    });
    let mut backend = web_backend();
    surface.commit_to(FrameId(1), &mut backend).expect("frame 1");
    let noop = core::task::Waker::noop();
    let _ = surface.poll_work(noop);
    surface.commit_to(FrameId(2), &mut backend).expect("frame 2");

    let shell_out = backend
        .render_ssr_streaming_shell(surface.store())
        .expect("shell");
    assert!(shell_out.ssr.html.contains("SHARED_1"));
    assert!(shell_out.ssr.html.contains("FALLBACK_B2"));
    assert_eq!(shell_out.pending_slots.len(), 1);

    // Even if slow query 2 settles BEFORE `begin_streaming_for_slots` runs (releasing its
    // SuspenseGuard after shell HTML was emitted), `b2` MUST remain unflushed AND ONLY query 2
    // (NOT already-settled query 1!) may be deferred to `StreamPending` in seq=0!
    ssr_client
        .set_query_data::<RaceItem>(&2, "RACED_2".to_owned())
        .expect("settle slow before begin_streaming");
    let _ = surface.poll_work(noop);
    surface.commit_to(FrameId(3), &mut backend).expect("frame 3");

    let pending_slot_ids: Vec<&str> = shell_out
        .pending_slots
        .iter()
        .map(|s| s.slot_id.as_str())
        .collect();
    let pending_handles = registry.begin_streaming_for_slots(&pending_slot_ids);
    assert_eq!(
        pending_handles.len(),
        1,
        "only genuinely suspended query 2 (not already-settled shared query 1) may be pending"
    );
    let b2_entry = registry.entry("b2").expect("b2 entry");
    assert!(!b2_entry.flushed, "shell-pending slot b2 must remain unflushed");
    assert!(b2_entry.is_ready_to_flush(), "settled slot b2 must be ready to flush");

    let mut cursor = DehydrateCursor::new();
    let seq0 = ssr_client
        .dehydrate_initial_stream_chunk(&pending_handles, &mut cursor)
        .expect("seq0");
    let cli = erased_query_client(ControlledTransport {
        calls: Arc::new(AtomicUsize::new(0)),
        slow_gate: Arc::new(Notify::new()),
        settle_on_first_call: true,
    });
    assert_eq!(cli.hydrate_bytes(&seq0).expect("hydrate seq0"), 2);
    let h1 = cli
        .subscribe::<RaceItem>(&1, QueryOptions::default())
        .expect("sub 1");
    let h2 = cli
        .subscribe::<RaceItem>(&2, QueryOptions::default())
        .expect("sub 2");
    // Shared query 1 MUST stay settled in seq=0 so the shell/B1 hydrates with zero mismatch!
    assert_eq!(
        cli.read::<RaceItem>(h1).data.as_deref(),
        Some(&"SHARED_1".to_owned())
    );
    assert!(!cli.read::<RaceItem>(h1).is_stream_pending);
    // Raced slow query 2 MUST stay StreamPending in seq=0 and flush in chunk 1!
    assert!(cli.read::<RaceItem>(h2).is_stream_pending);
    assert!(cli.read::<RaceItem>(h2).data.is_none());

    let delta = ssr_client
        .dehydrate_handles_delta(&b2_entry.query_handles(), &mut cursor)
        .expect("delta");
    assert_eq!(nv0q_entry_count(&delta), Some(1));
    assert_eq!(cli.hydrate_stream_chunk_bytes(&delta).expect("chunk 1"), 1);
    assert_eq!(
        cli.read::<RaceItem>(h2).data.as_deref(),
        Some(&"RACED_2".to_owned())
    );
}

#[test]
fn handle_that_suspends_on_pass_1_and_settles_on_pass_2_is_unmarked_in_seq0() {
    use nativeview_query::DehydrateCursor;
    use nativeview_query_view::SsrBoundaryRegistry;
    use nativeview_reactive::{provide_context_in_scope, ScopeId};
    use nativeview_view::MountBudget;
    use nativeview_web_html::register_web_html_tables;

    register_web_html_tables();
    // Query 1 resolves immediately on first poll (pass 2); Query 2 stays blocked on `gate`!
    let gate = Arc::new(Notify::new());
    let ssr_client = erased_ssr_query_client(ControlledTransport {
        calls: Arc::new(AtomicUsize::new(0)),
        slow_gate: gate,
        settle_on_first_call: false,
    });
    let registry = SsrBoundaryRegistry::new();
    let client_for_surface = ssr_client.clone();

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        QueryClientProvider::new(client_for_surface.clone(), || {
            QuerySuspense::new(
                || {
                    let fast = use_query_with::<RaceItem>(1, QueryOptions::default());
                    let slow = use_query_with::<RaceItem>(2, QueryOptions::default());
                    Node::new()
                        .child(fast.render_suspended(|v| Text((*v).clone())))
                        .child(slow.render_suspended(|v| Text((*v).clone())))
                },
                || Text("FALLBACK_MIXED"),
            )
            .id("mixed")
        })
    });
    surface.in_root_scope(|| {
        provide_context_in_scope(ScopeId::ROOT, MountBudget::EAGER);
        provide_context_in_scope(ScopeId::ROOT, registry.clone());
    });
    let mut backend = web_backend();
    // Pass 1: BOTH query 1 and query 2 suspend (`mark_suspended` called for both!).
    surface.commit_to(FrameId(1), &mut backend).expect("frame 1");
    // Pass 2: query 1 completes and settles synchronously while query 2 keeps the boundary pending!
    let noop = core::task::Waker::noop();
    let _ = surface.poll_work(noop);
    surface.commit_to(FrameId(2), &mut backend).expect("frame 2");

    let shell_out = backend
        .render_ssr_streaming_shell(surface.store())
        .expect("shell");
    assert_eq!(shell_out.pending_slots.len(), 1);
    let slot_ids: Vec<&str> = shell_out
        .pending_slots
        .iter()
        .map(|s| s.slot_id.as_str())
        .collect();
    let pending_handles = registry.begin_streaming_for_slots(&slot_ids);
    assert_eq!(
        pending_handles.len(),
        1,
        "query 1 settled on pass 2 must be unmarked so only query 2 stays StreamPending"
    );

    let mut cursor = DehydrateCursor::new();
    let seq0 = ssr_client
        .dehydrate_initial_stream_chunk(&pending_handles, &mut cursor)
        .expect("seq0");
    let cli = erased_query_client(ControlledTransport {
        calls: Arc::new(AtomicUsize::new(0)),
        slow_gate: Arc::new(Notify::new()),
        settle_on_first_call: true,
    });
    assert_eq!(cli.hydrate_bytes(&seq0).expect("hydrate seq0"), 2);
    let h1 = cli
        .subscribe::<RaceItem>(&1, QueryOptions::default())
        .expect("sub 1");
    let h2 = cli
        .subscribe::<RaceItem>(&2, QueryOptions::default())
        .expect("sub 2");
    assert_eq!(
        cli.read::<RaceItem>(h1).data.as_deref(),
        Some(&"ITEM_1".to_owned())
    );
    assert!(!cli.read::<RaceItem>(h1).is_stream_pending);
    assert!(cli.read::<RaceItem>(h2).is_stream_pending);
}

#[tokio::test]
async fn query_stream_validates_reactive_slots_before_headers() {
    use nativeview_backend_web::StreamingError;
    use nativeview_ssr::{SsrError, StreamingSuspense};
    let pool =
        SsrLocalPool::with_config(SsrLocalPoolConfig::default().with_worker_count(1)).unwrap();
    let client = erased_ssr_query_client(ControlledTransport {
        calls: Arc::new(AtomicUsize::new(0)),
        slow_gate: Arc::new(Notify::new()),
        settle_on_first_call: true,
    });
    let result = render_reactive_query_stream(
        &pool,
        SsrPageOptions::new("Invalid", web_backend),
        StreamPlan::default(),
        client,
        |_| {
            ReactiveSurface::new(SurfaceId::ROOT, || {
                StreamingSuspense::new("!!!", Text("content"), || Text("loading"))
            })
        },
    )
    .await;
    assert!(matches!(
        result,
        Err(SsrError::Streaming(StreamingError::InvalidSlotId(_)))
    ));
}

#[tokio::test]
async fn query_stream_rejects_plain_suspense_without_a_projectable_slot() {
    use nativeview_backend_web::StreamingError;
    use nativeview_reactive::{SuspenseContext, spawn, try_use_context};
    use nativeview_ssr::SsrError;
    use nativeview_view::{LazyChildren, SuspenseBoundary};
    let pool =
        SsrLocalPool::with_config(SsrLocalPoolConfig::default().with_worker_count(1)).unwrap();
    let client = erased_ssr_query_client(ControlledTransport {
        calls: Arc::new(AtomicUsize::new(0)),
        slow_gate: Arc::new(Notify::new()),
        settle_on_first_call: true,
    });
    let result = render_reactive_query_stream(
        &pool,
        SsrPageOptions::new("Plain suspense", web_backend),
        StreamPlan::default(),
        client,
        |_| {
            ReactiveSurface::new(SurfaceId::ROOT, || {
                SuspenseBoundary::new(
                    LazyChildren::new(|| {
                        let guard = try_use_context::<SuspenseContext>().unwrap().suspend();
                        spawn(async move {
                            let _pending = guard;
                            core::future::pending::<()>().await;
                        });
                        Text("resolved")
                    }),
                    || Text("loading"),
                )
            })
        },
    )
    .await;
    assert!(matches!(
        result,
        Err(SsrError::Streaming(StreamingError::InvalidSlotPlacement(_)))
    ));
}
