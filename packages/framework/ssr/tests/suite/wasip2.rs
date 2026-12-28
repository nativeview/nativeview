//! End-to-end integration tests for the WASI Preview 2 (`feature = "wasip2"`) edge streaming SSR
//! adapter in `nativeview-ssr` using `MockWasiExchange` (verifying every WASI Component Model
//! resource-lifetime & backpressure invariant with zero Tokio/Hyper runtime):
//! 1. Adaptive Light-DOM fast path with `StateSlab` snapshot, CSP nonce, and tight write budget.
//! 2. Out-of-order Declarative Shadow DOM streaming driven by real `wait_pollable` futures inside
//!    `ReactiveSurface` tasks (proving nested custom-waker forwarding through `wasi:io/poll`).
//! 3. `<QuerySuspense>` + `ErasedQueryClient` streaming with atomic `seq=0` and per-slot `NV0Q` v2
//!    hydration chunks verified by hydrating a fresh client `QueryClient`.
//! 4. `StreamPlan::total_deadline` cutoff emitting `<template data-nv-stream-end></template>`.
//! 5. `StreamPlan::keepalive_interval` emitting `<!-- nv-keepalive -->\n`.
//! 6. Client disconnect (`OutputStream` error) aborting cleanly and dropping `ReactiveSurface`.
//! 7. Pre-headers DSD placement hygiene error (`StreamingError`) setting `ResponseOutparam` once.
//! 8. `export_nv_wasip2_ssr_handler!` macro compile-time signature verification.

use core::sync::atomic::{AtomicBool, Ordering};
use core::time::Duration;
use std::sync::Arc;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use bytes::Bytes;
use http::Method;
use nativeview_abi::SurfaceId;
use nativeview_backend_web::{NV_STREAM_KEEPALIVE_COMMENT, WebBackend};
use nativeview_http_wasip2::testing::{MockClock, MockWasiExchange};
use nativeview_http_wasip2::{Pollable, WasiMethod, WasiStreamError, wait_pollable};
use nativeview_query::{
    ManualClock, QueryClient, QueryClientConfig, QueryOptions, Shared, erased_ssr_query_client,
};
use nativeview_query_view::{QueryClientProvider, QuerySuspense, use_query};
use nativeview_reactive::{FlatStr, Signal, SuspenseContext, spawn, try_use_context};
use nativeview_rpc::{
    BoxFuture, CborCodec, RawCall, RawReply, ReplyKind, RpcCodec, Transport, TransportError,
    procedures,
};
use nativeview_ssr::{
    SsrError, SsrPageOptions, SsrWasiError, StreamPlan, StreamingSuspense,
    export_nv_wasip2_ssr_handler, extract_state_snapshot, generate_csp_nonce, handle_ssr_exchange,
    handle_ssr_query_exchange,
};
use nativeview_view::{Node, ReactiveSurface, SuspenseBoundary, Text};

fn web_backend() -> WebBackend {
    let mut backend = WebBackend::new();
    nativeview_web_html_web::register_web_html_systems(backend.table_registry_mut());
    backend
}

fn demo_ssr_handler(path: Option<String>) -> (SsrPageOptions, StreamPlan, ReactiveSurface) {
    let title = path.unwrap_or_else(|| "/".to_owned());
    let page = SsrPageOptions::new(title, web_backend);
    let surface = ReactiveSurface::new(SurfaceId::ROOT, || Text("Edge Hello"));
    (page, StreamPlan::default(), surface)
}

export_nv_wasip2_ssr_handler!(demo_ssr_handler);

struct DropFlag(Arc<AtomicBool>);
impl Drop for DropFlag {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

procedures! {
    query Profile = "edge.v1.Profile/Get" (u32) -> String, ();
}

struct WasiPollTransport {
    polls: usize,
}

impl Transport for WasiPollTransport {
    fn call_raw<'a>(&'a self, req: RawCall) -> BoxFuture<'a, Result<RawReply, TransportError>> {
        let polls = self.polls;
        Box::pin(async move {
            let id: u32 = CborCodec::default()
                .decode_bounded(&req.body)
                .map_err(|e| TransportError::new(e.to_string()))?;
            wait_pollable(Pollable::after_polls(polls))
                .await
                .map_err(|e| TransportError::network(e.to_string()))?;
            let reply = format!("User#{id}");
            let mut body = Vec::new();
            CborCodec::default()
                .encode_into(&reply, &mut body)
                .map_err(|e| TransportError::new(e.to_string()))?;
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

fn extract_query_payloads(html: &str) -> Vec<(u64, Vec<u8>)> {
    let mut out = Vec::new();
    let mut rest = html;
    let marker = "<script type=\"application/x-nv-query\" data-nv-seq=\"";
    while let Some(start) = rest.find(marker) {
        rest = &rest[start + marker.len()..];
        let Some(seq_end) = rest.find('"') else {
            break;
        };
        let seq: u64 = rest[..seq_end].parse().expect("valid seq");
        let Some(gt) = rest.find('>') else {
            break;
        };
        rest = &rest[gt + 1..];
        let Some(close) = rest.find("</script>") else {
            break;
        };
        let b64 = rest[..close].trim();
        let bytes = BASE64_STANDARD.decode(b64).expect("valid base64 nv0q");
        out.push((seq, bytes));
        rest = &rest[close + "</script>".len()..];
    }
    out
}

#[test]
fn wasip2_ssr_fast_path_light_dom_csp_state_snapshot_and_chunked_backpressure() {
    let nonce = generate_csp_nonce().expect("csp nonce");
    let page = SsrPageOptions::new("Edge Fast Path", web_backend)
        .with_lang("en")
        .with_style_nonce(nonce.clone())
        .with_modulepreload_src("/assets/edge.js")
        .with_async_boot_src("/assets/edge.js");

    let (ex, handle) = MockWasiExchange::new(WasiMethod::Standard(Method::GET), Some("/"));
    let mut ex = ex.with_write_budget(64, 1, 1);

    handle_ssr_exchange(&mut ex, page, StreamPlan::default(), || {
        ReactiveSurface::new(SurfaceId::ROOT, || {
            let count = Signal::new(42u32);
            let label = Signal::new(FlatStr::from("ready"));
            Node::new()
                .child(Text(format!("Count={}", count.get())))
                .child(Text(label.get().as_str().to_owned()))
        })
    })
    .expect("fast-path SSR succeeds");

    let report = handle.report();
    assert!(
        report.invariant_violations().is_empty(),
        "WASI invariants violated: {:?}",
        report.invariant_violations()
    );
    assert_eq!(report.status, Some(200));
    assert!(report.write_calls > 4, "64-byte budget must chunk response");
    let html = String::from_utf8(report.body).expect("valid utf8 html");
    assert!(
        html.get(..15)
            .is_some_and(|p| p.eq_ignore_ascii_case("<!doctype html>"))
    );
    assert!(html.contains("Count=42"));
    assert!(html.contains("ready"));
    assert!(html.contains("<template data-nv-stream-end></template>"));
    assert!(html.contains("/assets/edge.js"));
    assert!(
        !html.contains("<template shadowrootmode=\"open\">"),
        "0-suspense fast path must stay Light DOM"
    );
    let snap = extract_state_snapshot(&html)
        .expect("valid snapshot")
        .expect("state snapshot embedded");
    assert!(!snap.is_empty());
}

#[test]
fn wasip2_ssr_streams_out_of_order_dsd_slots_over_wasi_pollables() {
    let page = SsrPageOptions::new("Edge Streaming", web_backend)
        .with_head(
            nativeview_ssr::DocumentHead::default()
                .robots("noindex")
                .hydrate_theme(None)
                .unwrap(),
        )
        .with_cookie("edge=1".parse().unwrap())
        .unwrap()
        .with_async_boot_src("/assets/app.js");
    let plan = StreamPlan::new()
        .with_total_deadline(Duration::from_secs(30))
        .with_keepalive_interval(Duration::ZERO);

    let (ex, handle) = MockWasiExchange::new(WasiMethod::Standard(Method::GET), Some("/feed"));
    let mut ex = ex.with_write_budget(4096, 1, 1);

    handle_ssr_exchange(&mut ex, page, plan, || {
        ReactiveSurface::new(SurfaceId::ROOT, || {
            let slow_text = Signal::new(FlatStr::from(""));
            let fast_text = Signal::new(FlatStr::from(""));

            Node::new()
                .child(Text("Header Shell"))
                .child(StreamingSuspense::new(
                    "slow",
                    nativeview_view::LazyChildren::new(move || {
                        if let Some(susp) = try_use_context::<SuspenseContext>() {
                            let guard = susp.suspend();
                            spawn(async move {
                                let _ = wait_pollable(Pollable::after_polls(25)).await;
                                slow_text.set(FlatStr::from("Slow Resolved"));
                                drop(guard);
                            });
                        }
                        Text(move || slow_text.get().as_str().to_owned())
                    }),
                    || Text("Loading slow..."),
                ))
                .child(StreamingSuspense::new(
                    "fast",
                    nativeview_view::LazyChildren::new(move || {
                        if let Some(susp) = try_use_context::<SuspenseContext>() {
                            let guard = susp.suspend();
                            spawn(async move {
                                let _ = wait_pollable(Pollable::after_polls(5)).await;
                                fast_text.set(FlatStr::from("Fast Resolved"));
                                drop(guard);
                            });
                        }
                        Text(move || fast_text.get().as_str().to_owned())
                    }),
                    || Text("Loading fast..."),
                ))
        })
    })
    .expect("streaming SSR succeeds");

    let report = handle.report();
    assert!(
        report.invariant_violations().is_empty(),
        "WASI invariants violated: {:?}",
        report.invariant_violations()
    );
    assert_eq!(report.status, Some(200));
    assert_eq!(
        report.header_values("set-cookie"),
        vec![b"edge=1".as_slice()]
    );
    assert!(report.flush_calls >= 3, "shell + 2 slots + trailer flushed");

    let html = String::from_utf8(report.body).expect("valid utf8 html");
    assert!(html.contains("Header Shell"));
    assert!(html.contains("noindex"));
    assert!(html.find("data-nv-theme").unwrap() < html.find("<style").unwrap());
    assert!(html.contains("<template shadowrootmode=\"open\">"));
    let fast_pos = html.find("Fast Resolved").expect("fast slot streamed");
    let slow_pos = html.find("Slow Resolved").expect("slow slot streamed");
    let end_pos = html
        .find("<template data-nv-stream-end></template>")
        .expect("stream end marker emitted");
    assert!(
        fast_pos < slow_pos && slow_pos < end_pos,
        "out-of-order streaming must emit fast ({fast_pos}) before slow ({slow_pos}) before end ({end_pos})"
    );
    let snap = extract_state_snapshot(&html)
        .expect("valid snapshot")
        .expect("updated StateSlab snapshot embedded");
    assert!(!snap.is_empty());
}

#[test]
fn wasip2_ssr_query_suspense_streams_atomic_nv0q_chunks_and_hydrates_client() {
    let page =
        SsrPageOptions::new("Edge Query SSR", web_backend).with_async_boot_src("/assets/boot.js");
    let plan = StreamPlan::new()
        .with_total_deadline(Duration::from_secs(30))
        .with_keepalive_interval(Duration::ZERO);

    let server_client = erased_ssr_query_client(WasiPollTransport { polls: 2 });
    let (ex, handle) = MockWasiExchange::new(WasiMethod::Standard(Method::GET), Some("/profile/7"));
    let mut ex = ex.with_write_budget(256, 1, 1);

    handle_ssr_query_exchange(&mut ex, page, plan, server_client, |client| {
        ReactiveSurface::new(SurfaceId::ROOT, move || {
            QueryClientProvider::new(client, || {
                Node::new().child(
                    QuerySuspense::new(
                        || {
                            let q = use_query::<Profile>(7u32);
                            Text(move || {
                                q.suspend()
                                    .map(|v| (*v).clone())
                                    .unwrap_or_else(|| "pending".to_owned())
                            })
                        },
                        || Text("Loading profile..."),
                    )
                    .id("profile"),
                )
            })
        })
    })
    .expect("query streaming SSR succeeds");

    let report = handle.report();
    assert!(
        report.invariant_violations().is_empty(),
        "WASI invariants violated: {:?}",
        report.invariant_violations()
    );
    let html = String::from_utf8(report.body).expect("valid utf8 html");
    assert!(html.contains("User#7"));

    let payloads = extract_query_payloads(&html);
    assert!(
        payloads.len() >= 2,
        "expected seq=0 + seq=1 NV0Q payloads, got {}",
        payloads.len()
    );
    assert_eq!(payloads[0].0, 0);
    assert_eq!(payloads[1].0, 1);

    let seq0_pos = html.find("data-nv-seq=\"0\"").unwrap();
    let boot_pos = html.find("/assets/boot.js").unwrap();
    let seq1_pos = html.find("data-nv-seq=\"1\"").unwrap();
    let slot_pos = html.find("User#7").unwrap();
    assert!(seq0_pos < boot_pos, "seq=0 must precede async boot script");
    assert!(seq1_pos < slot_pos, "slot NV0Q chunk must precede slot DOM");

    // Hydrate a fresh client QueryClient from the streamed NV0Q v2 chunks.
    let client = QueryClient::with_clock(
        WasiPollTransport { polls: 0 },
        CborCodec::default(),
        Shared::new(ManualClock::new(10_000)),
        QueryClientConfig::default(),
    );
    client.hydrate_bytes(&payloads[0].1).expect("hydrate seq=0");
    client
        .hydrate_stream_chunk_bytes(&payloads[1].1)
        .expect("hydrate seq=1");
    let h = client
        .subscribe::<Profile>(&7u32, QueryOptions::default())
        .unwrap();
    let snap = client.read::<Profile>(h);
    assert_eq!(snap.data.as_deref().map(String::as_str), Some("User#7"));
}

#[test]
fn wasip2_ssr_deadline_closes_stream_cleanly_with_trailer() {
    let page = SsrPageOptions::new("Edge Deadline", web_backend);
    let plan = StreamPlan::new()
        .with_total_deadline(Duration::from_millis(25))
        .with_keepalive_interval(Duration::ZERO);
    let clock = MockClock::new(1_000_000).with_timer_polls(2);

    let (ex, handle) = MockWasiExchange::new(WasiMethod::Standard(Method::GET), Some("/slow"));
    let mut ex = ex.with_clock(clock);

    handle_ssr_exchange(&mut ex, page, plan, || {
        ReactiveSurface::new(SurfaceId::ROOT, || {
            StreamingSuspense::new(
                "stalled",
                nativeview_view::LazyChildren::new(|| {
                    if let Some(susp) = try_use_context::<SuspenseContext>() {
                        let guard = susp.suspend();
                        spawn(async move {
                            let _ = wait_pollable(Pollable::never()).await;
                            drop(guard);
                        });
                    }
                    Text("Never resolves")
                }),
                || Text("Fallback"),
            )
        })
    })
    .expect("deadline closes stream cleanly");

    let report = handle.report();
    assert!(
        report.invariant_violations().is_empty(),
        "WASI invariants violated: {:?}",
        report.invariant_violations()
    );
    let html = String::from_utf8(report.body).expect("valid utf8 html");
    assert!(html.contains("Fallback"));
    assert!(
        !html.contains("Never resolves"),
        "stalled slot must not resolve after deadline"
    );
    assert!(
        html.contains("<template data-nv-stream-end></template>"),
        "deadline must still emit stream-end trailer for client recovery"
    );
}

#[test]
fn wasip2_ssr_emits_keepalive_comment_before_slot_resolves() {
    let page = SsrPageOptions::new("Edge Keepalive", web_backend);
    let plan = StreamPlan::new()
        .with_total_deadline(Duration::from_secs(10))
        .with_keepalive_interval(Duration::from_millis(5));
    // Timer fires after 1 poll while slot resolves after 3 polls -> keepalive emits first.
    let clock = MockClock::new(1_000_000).with_timer_polls(1);

    let (ex, handle) = MockWasiExchange::new(WasiMethod::Standard(Method::GET), Some("/ka"));
    let mut ex = ex.with_clock(clock);

    handle_ssr_exchange(&mut ex, page, plan, || {
        ReactiveSurface::new(SurfaceId::ROOT, || {
            StreamingSuspense::new(
                "delayed",
                nativeview_view::LazyChildren::new(|| {
                    if let Some(susp) = try_use_context::<SuspenseContext>() {
                        let guard = susp.suspend();
                        spawn(async move {
                            let _ = wait_pollable(Pollable::after_polls(3)).await;
                            drop(guard);
                        });
                    }
                    Text("Eventually Ready")
                }),
                || Text("Waiting..."),
            )
        })
    })
    .expect("keepalive + streaming succeeds");

    let report = handle.report();
    assert!(
        report.invariant_violations().is_empty(),
        "WASI invariants violated: {:?}",
        report.invariant_violations()
    );
    let html = String::from_utf8(report.body).expect("valid utf8 html");
    assert!(
        html.contains(NV_STREAM_KEEPALIVE_COMMENT),
        "expected keepalive comment in streamed HTML: {html}"
    );
}

#[test]
fn wasip2_ssr_client_disconnect_aborts_and_drops_surface_tasks() {
    let dropped = Arc::new(AtomicBool::new(false));
    let dropped_in_task = Arc::clone(&dropped);

    let page = SsrPageOptions::new("Edge Disconnect", web_backend);
    let plan = StreamPlan::new()
        .with_total_deadline(Duration::from_secs(10))
        .with_keepalive_interval(Duration::ZERO);

    let (ex, handle) = MockWasiExchange::new(WasiMethod::Standard(Method::GET), Some("/drop"));
    let mut ex = ex.with_fail_flush(WasiStreamError::Closed);

    let err = handle_ssr_exchange(&mut ex, page, plan, move || {
        ReactiveSurface::new(SurfaceId::ROOT, move || {
            let sentinel = DropFlag(dropped_in_task);
            StreamingSuspense::new(
                "disconnect-slot",
                nativeview_view::LazyChildren::new(move || {
                    if let Some(susp) = try_use_context::<SuspenseContext>() {
                        let guard = susp.suspend();
                        spawn(async move {
                            let _hold = sentinel;
                            let _ = wait_pollable(Pollable::never()).await;
                            drop(guard);
                        });
                    }
                    Text("Unreachable")
                }),
                || Text("Loading..."),
            )
        })
    })
    .expect_err("closed stream must abort SSR");

    assert!(
        matches!(err, SsrWasiError::Write(_)),
        "expected Write error, got {err:?}"
    );
    assert!(
        dropped.load(Ordering::Acquire),
        "client disconnect must drop ReactiveSurface and cancel in-flight tasks immediately"
    );
    let report = handle.report();
    assert_eq!(report.response_set_count, 1);
    assert!(!report.dropped_output_stream_with_live_pollable);
    assert!(!report.finished_or_dropped_outgoing_body_with_live_stream);
}

#[test]
fn wasip2_ssr_pre_headers_placement_error_fails_closed_before_body_writes() {
    let page = SsrPageOptions::new("Bad Placement", web_backend);
    let (mut ex, handle) = MockWasiExchange::new(WasiMethod::Standard(Method::GET), Some("/bad"));

    let err = handle_ssr_exchange(&mut ex, page, StreamPlan::default(), || {
        ReactiveSurface::new(SurfaceId::ROOT, || {
            SuspenseBoundary::new(
                nativeview_view::LazyChildren::new(|| {
                    if let Some(susp) = try_use_context::<SuspenseContext>() {
                        let guard = susp.suspend();
                        spawn(async move {
                            let _ = wait_pollable(Pollable::never()).await;
                            drop(guard);
                        });
                    }
                    Text("Unwrapped")
                }),
                || Text("Stuck Fallback"),
            )
        })
    })
    .expect_err("unwrapped SuspenseBoundary must fail pre-headers");

    assert!(
        matches!(err, SsrWasiError::Ssr(SsrError::Streaming(_))),
        "expected Streaming error, got {err:?}"
    );
    let report = handle.report();
    assert!(
        report.invariant_violations().is_empty(),
        "WASI invariants violated: {:?}",
        report.invariant_violations()
    );
    assert_eq!(report.response_set_count, 1);
    assert!(report.response_internal_error.is_some());
    assert!(report.body.is_empty());
}

#[test]
fn wasip2_ssr_emits_early_hints_link_header_and_wasm_preload() {
    let base_link = "</assets/edge.123456789abc.js>; rel=modulepreload; crossorigin, </assets/edge.fedcba987654.wasm>; rel=preload; as=fetch; crossorigin";
    let expected_link =
        format!("<https://api.edge.example>; rel=preconnect; crossorigin, {base_link}");
    let page = SsrPageOptions::new("Edge Early Hints", web_backend)
        .with_modulepreload_src("/assets/edge.123456789abc.js")
        .with_wasm_preload_src("/assets/edge.fedcba987654.wasm")
        .with_early_hints_link(base_link)
        .with_preconnect_url("wss://api.edge.example:443/rpc", None);

    let (mut ex, handle) = MockWasiExchange::new(WasiMethod::Standard(Method::GET), Some("/"));
    handle_ssr_exchange(&mut ex, page, StreamPlan::default(), || {
        ReactiveSurface::new(SurfaceId::ROOT, || Text("Edge OK"))
    })
    .expect("edge ssr succeeds");

    let report = handle.report();
    assert!(report.invariant_violations().is_empty());
    assert!(
        report.headers.iter().any(
            |(k, v)| k.eq_ignore_ascii_case("link") && v.as_slice() == expected_link.as_bytes()
        ),
        "expected Link header in WASI response: {:?}",
        report.headers
    );
    let html = String::from_utf8(report.body).expect("utf8");
    assert!(
        html.contains("<link rel=\"preconnect\" href=\"https://api.edge.example\" crossorigin>")
    );
    assert!(html.contains(
        "<link rel=\"preload\" href=\"/assets/edge.fedcba987654.wasm\" as=\"fetch\" crossorigin>"
    ));
    assert!(html.contains("<script type=\"speculationrules\">{\"prefetch\":"));
}

#[test]
fn response_controls_reach_wasi_before_body_and_status_can_suppress_rendering() {
    for (status, has_body) in [
        (204, false),
        (205, false),
        (304, false),
        (401, true),
        (403, true),
        (404, true),
        (429, true),
    ] {
        let page = SsrPageOptions::new("controlled", web_backend)
            .with_cookie("a=x".parse().unwrap())
            .unwrap();
        let (mut ex, h) =
            MockWasiExchange::new(WasiMethod::Standard(Method::GET), Some("/controlled"));
        handle_ssr_exchange(&mut ex, page, StreamPlan::default(), move || {
            ReactiveSurface::new(SurfaceId::ROOT, move || {
                let response = try_use_context::<nativeview_ssr::ResponseControl>().unwrap();
                response
                    .set_status(http::StatusCode::from_u16(status).unwrap())
                    .unwrap();
                response.set_cookie("b=y".parse().unwrap()).unwrap();
                response
                    .set_header(http::header::RETRY_AFTER, "30".parse().unwrap())
                    .unwrap();
                Text("response")
            })
        })
        .unwrap();
        let report = h.report();
        assert_eq!(report.status, Some(status));
        assert_eq!(!report.body.is_empty(), has_body);
        assert_eq!(!report.header_values("content-type").is_empty(), has_body);
        assert_eq!(
            report.header_values("set-cookie"),
            vec![b"a=x".as_slice(), b"b=y".as_slice()]
        );
        assert_eq!(report.header_values("retry-after"), vec![b"30".as_slice()]);
        assert!(report.invariant_violations().is_empty());
    }
}

#[test]
fn head_request_preserves_ssr_headers_and_omits_body() {
    let page = SsrPageOptions::new("head-check", web_backend)
        .with_header(http::header::ETAG, "\"ssr-v1\"".parse().unwrap())
        .unwrap();
    let (mut ex, h) = MockWasiExchange::new(WasiMethod::Standard(Method::HEAD), Some("/"));
    handle_ssr_exchange(&mut ex, page, StreamPlan::default(), || {
        ReactiveSurface::new(SurfaceId::ROOT, || Text("head body must not be sent"))
    })
    .unwrap();
    let report = h.report();
    assert_eq!(report.status, Some(200));
    assert!(report.body.is_empty(), "HEAD must omit SSR body");
    assert!(!report.header_values("content-type").is_empty());
    assert_eq!(report.header_values("etag"), vec![b"\"ssr-v1\"".as_slice()]);
    assert!(report.invariant_violations().is_empty());

    use std::sync::{Arc, atomic::{AtomicBool, Ordering}};
    struct OnDrop(Arc<AtomicBool>);
    impl Drop for OnDrop { fn drop(&mut self) { self.0.store(true, Ordering::SeqCst); } }
    let dropped = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&dropped);
    let spage = SsrPageOptions::new("head-stream", web_backend).with_header(http::header::ETAG, "\"ssr-stream\"".parse().unwrap()).unwrap();
    let (mut sex, sh) = MockWasiExchange::new(WasiMethod::Standard(Method::HEAD), Some("/stream"));
    handle_ssr_exchange(&mut sex, spage, StreamPlan::default(), move || {
        let f = Arc::clone(&flag);
        ReactiveSurface::new(SurfaceId::ROOT, move || {
            let f = Arc::clone(&f);
            StreamingSuspense::new("s", nativeview_view::LazyChildren::new(move || {
                if let Some(susp) = try_use_context::<SuspenseContext>() {
                    let (g, d) = (susp.suspend(), OnDrop(Arc::clone(&f)));
                    spawn(async move { let _d = d; let _ = wait_pollable(Pollable::never()).await; drop(g); });
                }
                Text("Never")
            }), || Text("Fallback"))
        })
    }).unwrap();
    let srep = sh.report();
    assert_eq!(srep.status, Some(200));
    assert!(srep.body.is_empty() && !srep.header_values("content-type").is_empty());
    assert_eq!(srep.header_values("etag"), vec![b"\"ssr-stream\"".as_slice()]);
    assert!(srep.invariant_violations().is_empty() && dropped.load(Ordering::SeqCst));
}
