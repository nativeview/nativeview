//! Integration tests for `nativeview-ssr` `ReactiveSsr` (`--features view`):
//! 1. Static SSR + deterministic mount order (`[INV:deterministic-mount-order]`) + CSP nonce.
//! 2. Reactive `Signal<T: FlatState>` + `StateSlab` snapshot embedding & client hydration round-trip.
//! 3. Adaptive Light-DOM fast path vs out-of-order Declarative Shadow DOM streaming with async
//!    `StreamingSuspense` / `SuspenseBoundary`.
//! 4. Client disconnect cancellation (`< 250ms`) on both stream drop and real loopback HTTP/1.1 TCP
//!    disconnect.

use core::convert::Infallible;
use core::future::Future;
use core::pin::Pin;
use core::time::Duration;
use std::sync::Arc;
use std::time::Instant;

use http::{Request, Response, StatusCode};
use hyper::body::Incoming;
use nativeview_abi::SurfaceId;
use nativeview_backend_web::streaming_http_headers;
use nativeview_http_hyper::{serve_service_with_shutdown, HttpBody};
use nativeview_reactive::{spawn, try_use_context, FlatStr, Signal, SuspenseContext};
use nativeview_ssr::{
    extract_state_snapshot, generate_csp_nonce, render_reactive_stream, render_reactive_to_string,
    ReactiveSsr, SsrLocalPool, SsrLocalPoolConfig, SsrPageOptions, StreamPlan, StreamingSuspense,
};
use nativeview_view::{Node, ReactiveSurface, Text};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{oneshot, Notify};

use super::support::{collect_all_html, read_next_chunk, web_backend, DropNotifier};

// ---------------------------------------------------------------------------
// 1. Static SSR + deterministic mount order + CSP nonce
// ---------------------------------------------------------------------------

#[test]
fn reactive_ssr_static_html_deterministic_mount_order_and_csp() {
    let nonce = generate_csp_nonce().expect("csp nonce");
    let page = SsrPageOptions::new("Reactive Static Page", web_backend)
        .with_lang("en")
        .with_description("Zero-VDOM SSR")
        .with_stylesheet_link("/assets/app.css")
        .with_style_nonce(nonce.clone())
        .with_modulepreload_src("/assets/boot.js")
        .with_async_boot_src("/assets/boot.js");

    let make_root = || {
        Node::new()
            .test_id("root-box")
            .child(Text("First"))
            .child(Node::new().child(Text("Second")).child(Text("Third")))
    };

    let html_a = render_reactive_to_string(&page, make_root).expect("render A");
    let html_b = render_reactive_to_string(&page, make_root).expect("render B");

    assert_eq!(
        html_a, html_b,
        "deterministic mount order must yield byte-identical SSR HTML"
    );
    assert!(html_a.starts_with("<!doctype html>"), "{html_a}");
    assert!(!html_a.contains("shadowrootmode"), "{html_a}");
    assert!(!html_a.contains("data-nv-replay"), "{html_a}");
    assert!(
        html_a.contains(&format!("<style data-nv-base nonce=\"{nonce}\">")),
        "{html_a}"
    );
    assert!(
        html_a.contains(&format!("<style data-nv-ssr nonce=\"{nonce}\"")),
        "{html_a}"
    );
    assert!(
        html_a.contains("<link rel=\"stylesheet\" href=\"/assets/app.css\">"),
        "{html_a}"
    );
    assert!(
        html_a.contains("<link rel=\"modulepreload\" href=\"/assets/boot.js\">"),
        "{html_a}"
    );
    assert!(
        html_a.contains("<script type=\"module\" async src=\"/assets/boot.js\"></script>"),
        "{html_a}"
    );
    assert!(
        html_a.contains("<template data-nv-stream-end></template>"),
        "{html_a}"
    );
    let p1 = html_a.find("First").expect("First");
    let p2 = html_a.find("Second").expect("Second");
    let p3 = html_a.find("Third").expect("Third");
    assert!(p1 < p2 && p2 < p3, "deterministic child ordering: {html_a}");
    assert_eq!(
        extract_state_snapshot(&html_a).expect("parse snapshot"),
        None,
        "purely static view with 0 flat signals omits snapshot tag"
    );
}

// ---------------------------------------------------------------------------
// 2. Reactive Signal + StateSlab snapshot hydration round-trip
// ---------------------------------------------------------------------------

#[test]
fn reactive_ssr_embeds_state_slab_snapshot_and_hydrates_client_surface() {
    fn app_root(default_count: i32, default_user: &str, default_active: bool) -> impl nativeview_view::View {
        let count = Signal::new(default_count);
        let user = Signal::<FlatStr>::new(default_user.to_owned());
        let active = Signal::new(default_active);
        Node::new()
            .child(Text(move || format!("COUNT={}", count.get())))
            .child(Text(move || format!("USER={}", user.get())))
            .child(Text(move || format!("ACTIVE={}", active.get())))
    }

    let page = SsrPageOptions::new("Hydration Test", web_backend);

    // Server mounts signals with server-computed initial state.
    let out = ReactiveSsr::render_to_string_with_snapshot(&page, || app_root(42, "alice", true))
        .expect("reactive ssr with snapshot");

    assert!(out.html.contains("COUNT=42"), "{}", out.html);
    assert!(out.html.contains("USER=alice"), "{}", out.html);
    assert!(out.html.contains("ACTIVE=true"), "{}", out.html);
    assert!(
        out.html
            .contains("<script type=\"application/x-nv-state\" data-nv-state=\"snapshot\">"),
        "{}",
        out.html
    );

    let extracted = extract_state_snapshot(&out.html)
        .expect("decode snapshot")
        .expect("snapshot tag present");
    assert_eq!(extracted, out.state_snapshot);

    // Client boots the SAME component with DIFFERENT fallback defaults, staged with the extracted
    // StateSlab snapshot. Zero-copy Frame-0 adoption must adopt server values (`42`, `"alice"`, `true`)!
    let mut client_surface = ReactiveSurface::with_state_snapshot(
        SurfaceId::ROOT,
        &extracted,
        || app_root(0, "guest", false),
    )
    .expect("load extracted StateSlab snapshot");
    let _ = client_surface.reconcile(nativeview_abi::FrameId(1));

    let client_html = web_backend().render_html(client_surface.store());
    assert!(client_html.contains("COUNT=42"), "{client_html}");
    assert!(client_html.contains("USER=alice"), "{client_html}");
    assert!(client_html.contains("ACTIVE=true"), "{client_html}");
    assert!(!client_html.contains("guest"), "{client_html}");
}

// ---------------------------------------------------------------------------
// 3. Adaptive fast path & Out-of-order Streaming DSD with async SuspenseBoundary
// ---------------------------------------------------------------------------

#[tokio::test]
async fn reactive_ssr_streaming_dsd_out_of_order_slots_and_fast_path() {
    let pool = SsrLocalPool::with_config(SsrLocalPoolConfig::default().with_worker_count(2))
        .expect("pool init");

    // 3a. Adaptive fast path when zero slots suspend.
    let fast_resp = render_reactive_stream(
        &pool,
        SsrPageOptions::new("Fast Reactive", web_backend),
        StreamPlan::default(),
        || ReactiveSurface::new(SurfaceId::ROOT, || Node::new().child(Text("Immediate Light DOM"))),
    )
    .await
    .expect("fast path");
    assert_eq!(fast_resp.status(), StatusCode::OK);
    assert!(
        matches!(fast_resp.body(), HttpBody::Full(_)),
        "0-suspense must take adaptive HttpBody::Full fast path"
    );
    let fast_html = collect_all_html(fast_resp.into_body()).await;
    assert!(!fast_html.contains("shadowrootmode"), "{fast_html}");
    assert!(fast_html.contains("Immediate Light DOM"), "{fast_html}");

    // 3b. Out-of-order streaming DSD: `stats` resolves BEFORE `comments`, and updates a flat Signal!
    let stats_gate = Arc::new(Notify::new());
    let comments_gate = Arc::new(Notify::new());
    let stats_wait = Arc::clone(&stats_gate);
    let comments_wait = Arc::clone(&comments_gate);

    let resp = render_reactive_stream(
        &pool,
        SsrPageOptions::new("Streaming Reactive", web_backend),
        StreamPlan::default().with_total_deadline(Duration::from_secs(5)),
        move || {
            ReactiveSurface::new(SurfaceId::ROOT, move || {
                let stats_text = Signal::<FlatStr>::persisted("ssr.stats", String::new());
                let comments_text = Signal::<FlatStr>::persisted("ssr.comments", String::new());

                Node::new()
                    .child(Text("Shell Header"))
                    .child(StreamingSuspense::new(
                        "stats",
                        nativeview_view::LazyChildren::new(move || {
                            if let Some(susp) = try_use_context::<SuspenseContext>() {
                                let guard = susp.suspend();
                                let gate = Arc::clone(&stats_wait);
                                spawn(async move {
                                    gate.notified().await;
                                    let _ = stats_text.set_str("STATS:99_ONLINE");
                                    drop(guard);
                                });
                            }
                            Text(stats_text)
                        }),
                        || Text("Loading stats..."),
                    ))
                    .child(StreamingSuspense::new(
                        "comments",
                        nativeview_view::LazyChildren::new(move || {
                            if let Some(susp) = try_use_context::<SuspenseContext>() {
                                let guard = susp.suspend();
                                let gate = Arc::clone(&comments_wait);
                                spawn(async move {
                                    gate.notified().await;
                                    let _ = comments_text.set_str("COMMENTS:42_REPLIES");
                                    drop(guard);
                                });
                            }
                            Text(comments_text)
                        }),
                        || Text("Loading comments..."),
                    ))
            })
        },
    )
    .await
    .expect("streaming response");

    assert!(matches!(resp.body(), HttpBody::Stream(_)));
    for (k, v) in streaming_http_headers() {
        assert_eq!(
            resp.headers().get(k).and_then(|h| h.to_str().ok()),
            Some(v),
            "missing streaming header {k}"
        );
    }

    let mut body = resp.into_body();

    // Chunk 1: initial DSD shell arrives BEFORE either gate is released!
    let shell_chunk = tokio::time::timeout(Duration::from_secs(2), read_next_chunk(&mut body))
        .await
        .expect("shell timeout")
        .expect("shell chunk");
    assert!(shell_chunk.contains("<template shadowrootmode=\"open\">"), "{shell_chunk}");
    assert!(shell_chunk.contains("<slot name=\"nv-slot-stats\">"), "{shell_chunk}");
    assert!(shell_chunk.contains("<slot name=\"nv-slot-comments\">"), "{shell_chunk}");
    assert!(shell_chunk.contains("Loading stats..."), "{shell_chunk}");
    assert!(shell_chunk.contains("Loading comments..."), "{shell_chunk}");

    // Release `comments` FIRST to prove out-of-order streaming (slot 2 before slot 1).
    comments_gate.notify_waiters();
    let chunk_comments = tokio::time::timeout(Duration::from_secs(2), read_next_chunk(&mut body))
        .await
        .expect("comments chunk timeout")
        .expect("comments chunk");
    assert!(
        chunk_comments.contains("slot=\"nv-slot-comments\"")
            && chunk_comments.contains("COMMENTS:42_REPLIES")
            && chunk_comments.contains("<template data-nv-slot-ack=\"comments\"></template>"),
        "{chunk_comments}"
    );
    assert!(!chunk_comments.contains("STATS:99_ONLINE"), "{chunk_comments}");

    // Release `stats` SECOND.
    stats_gate.notify_waiters();
    let mut rest = String::new();
    while let Some(chunk) = tokio::time::timeout(Duration::from_secs(2), read_next_chunk(&mut body))
        .await
        .expect("drain chunk timeout")
    {
        rest.push_str(&chunk);
    }
    assert!(
        rest.contains("slot=\"nv-slot-stats\"")
            && rest.contains("STATS:99_ONLINE")
            && rest.contains("<template data-nv-slot-ack=\"stats\"></template>"),
        "{rest}"
    );
    assert!(
        rest.contains("<template data-nv-stream-end></template>"),
        "stream must close with data-nv-stream-end: {rest}"
    );

    // Finalized StateSlab snapshot embedded at end of stream must carry BOTH async-resolved signals!
    let full_html = format!("{shell_chunk}{chunk_comments}{rest}");
    let final_snap = extract_state_snapshot(&full_html)
        .expect("decode final snapshot")
        .expect("final snapshot tag present");
    let mut hydrated = ReactiveSurface::with_state_snapshot(
        SurfaceId::ROOT,
        &final_snap,
        || {
            let stats_text = Signal::<FlatStr>::persisted("ssr.stats", "STALE_STATS".to_owned());
            let comments_text =
                Signal::<FlatStr>::persisted("ssr.comments", "STALE_COMMENTS".to_owned());
            Node::new()
                .child(Text(stats_text))
                .child(Text(comments_text))
        },
    )
    .expect("hydrate from streamed snapshot");
    let _ = hydrated.reconcile(nativeview_abi::FrameId(1));
    let hydrated_html = web_backend().render_html(hydrated.store());
    assert!(hydrated_html.contains("STATS:99_ONLINE"), "{hydrated_html}");
    assert!(hydrated_html.contains("COMMENTS:42_REPLIES"), "{hydrated_html}");
}

// ---------------------------------------------------------------------------
// 4. Client disconnect cancellation (< 250ms): stream drop + real loopback TCP
// ---------------------------------------------------------------------------

#[tokio::test]
async fn reactive_ssr_stream_drop_cancels_hanging_task_under_250ms() {
    let pool = SsrLocalPool::with_config(SsrLocalPoolConfig::default().with_worker_count(1))
        .expect("pool init");
    let (started_tx, started_rx) = oneshot::channel::<()>();
    let (dropped_tx, dropped_rx) = oneshot::channel::<Instant>();

    let resp = render_reactive_stream(
        &pool,
        SsrPageOptions::new("Cancel Stream Drop", web_backend),
        StreamPlan::default().with_total_deadline(Duration::from_secs(10)),
        move || {
            ReactiveSurface::new(SurfaceId::ROOT, move || {
                Node::new().child(StreamingSuspense::new(
                    "hang",
                    nativeview_view::LazyChildren::new(move || {
                        if let Some(susp) = try_use_context::<SuspenseContext>() {
                            let guard = susp.suspend();
                            spawn(async move {
                                let _drop_guard = DropNotifier(Some(dropped_tx));
                                let _keep_suspended = guard;
                                let _ = started_tx.send(());
                                core::future::pending::<()>().await;
                            });
                        }
                        Text("Never resolves")
                    }),
                    || Text("Waiting..."),
                ))
            })
        },
    )
    .await
    .expect("streaming response");

    tokio::time::timeout(Duration::from_secs(2), started_rx)
        .await
        .expect("task start timeout")
        .expect("task started");

    let mut body = resp.into_body();
    let _shell = read_next_chunk(&mut body).await.expect("initial shell");

    let drop_start = Instant::now();
    drop(body);

    let dropped_at = tokio::time::timeout(Duration::from_millis(250), dropped_rx)
        .await
        .expect("hanging !Send task MUST cancel within 250ms of stream drop")
        .expect("drop notifier fired");
    assert!(
        dropped_at.saturating_duration_since(drop_start) < Duration::from_millis(250),
        "cancellation exceeded 250ms"
    );
}

#[tokio::test]
async fn reactive_ssr_real_tcp_disconnect_cancels_hanging_task_under_250ms() {
    let pool = SsrLocalPool::with_config(SsrLocalPoolConfig::default().with_worker_count(1))
        .expect("pool init");
    let (started_tx, started_rx) = oneshot::channel::<()>();
    let (dropped_tx, dropped_rx) = oneshot::channel::<Instant>();

    let started_slot = Arc::new(std::sync::Mutex::new(Some(started_tx)));
    let dropped_slot = Arc::new(std::sync::Mutex::new(Some(dropped_tx)));

    #[derive(Clone)]
    struct ReactiveLoopbackSvc {
        pool: SsrLocalPool,
        started: Arc<std::sync::Mutex<Option<oneshot::Sender<()>>>>,
        dropped: Arc<std::sync::Mutex<Option<oneshot::Sender<Instant>>>>,
    }

    impl hyper::service::Service<Request<Incoming>> for ReactiveLoopbackSvc {
        type Response = Response<HttpBody>;
        type Error = Infallible;
        type Future = Pin<Box<dyn Future<Output = Result<Self::Response, Self::Error>> + Send>>;

        fn call(&self, _req: Request<Incoming>) -> Self::Future {
            let pool = self.pool.clone();
            let started_tx = self.started.lock().expect("lock").take();
            let dropped_tx = self.dropped.lock().expect("lock").take();
            Box::pin(async move {
                let plan = StreamPlan::default()
                    .with_total_deadline(Duration::from_secs(10))
                    .with_keepalive_interval(Duration::from_millis(20));
                let resp = render_reactive_stream(
                    &pool,
                    SsrPageOptions::new("Reactive TCP Cancel", web_backend),
                    plan,
                    move || {
                        ReactiveSurface::new(SurfaceId::ROOT, move || {
                            Node::new().child(StreamingSuspense::new(
                                "slow-slot",
                                nativeview_view::LazyChildren::new(move || {
                                    if let Some(susp) = try_use_context::<SuspenseContext>() {
                                        let guard = susp.suspend();
                                        spawn(async move {
                                            let _drop_guard = DropNotifier(dropped_tx);
                                            let _keep = guard;
                                            if let Some(tx) = started_tx {
                                                let _ = tx.send(());
                                            }
                                            core::future::pending::<()>().await;
                                        });
                                    }
                                    Text("Done")
                                }),
                                || Text("Pending..."),
                            ))
                        })
                    },
                )
                .await
                .expect("reactive streaming response");
                Ok(resp)
            })
        }
    }

    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let (shutdown_tx, shutdown_rx) = oneshot::channel::<()>();

    let svc = ReactiveLoopbackSvc {
        pool,
        started: started_slot,
        dropped: dropped_slot,
    };
    let server_task = tokio::spawn(async move {
        serve_service_with_shutdown(listener, svc, async {
            let _ = shutdown_rx.await;
        })
        .await
        .expect("loopback server");
    });

    let mut tcp = TcpStream::connect(addr).await.expect("connect");
    tcp.write_all(b"GET / HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n")
        .await
        .expect("write request");

    let mut acc = Vec::new();
    let needle = b"nv-slot-slow-slot";
    tokio::time::timeout(Duration::from_secs(2), async {
        let mut buf = [0u8; 1024];
        while !acc.windows(needle.len()).any(|w| w == needle) {
            let n = tcp.read(&mut buf).await.expect("tcp read");
            assert!(n > 0, "unexpected EOF before shell arrived");
            acc.extend_from_slice(&buf[..n]);
        }
    })
    .await
    .expect("timed out reading shell");

    tokio::time::timeout(Duration::from_secs(2), started_rx)
        .await
        .expect("task start timeout")
        .expect("task started");

    let drop_start = Instant::now();
    drop(tcp);

    let dropped_at = tokio::time::timeout(Duration::from_millis(250), dropped_rx)
        .await
        .expect("TCP disconnect MUST cancel ReactiveSurface tasks within 250ms")
        .expect("drop guard fired");
    let elapsed = dropped_at.saturating_duration_since(drop_start);
    assert!(
        elapsed < Duration::from_millis(250),
        "TCP cancellation took {elapsed:?} (>= 250ms)"
    );

    let _ = shutdown_tx.send(());
    server_task.await.expect("server shutdown");
}

#[tokio::test(flavor = "current_thread")]
async fn reactive_ssr_asset_manifest_emits_preloads_and_early_hints_link_header() {
    use std::collections::BTreeMap;
    use nativeview_web_delivery::manifest::{ASSET_MANIFEST_SCHEMA_VERSION, AssetManifest, AssetRecord};

    let manifest = AssetManifest {
        schema_version: ASSET_MANIFEST_SCHEMA_VERSION,
        entry: AssetRecord {
            path: "assets/app.112233445566.js".to_owned(),
            hash: "112233445566".to_owned(),
            raw_bytes: 1200,
            gz_bytes: Some(500),
            br_bytes: Some(420),
            integrity: None,
        },
        chunks: vec![AssetRecord {
            path: "assets/chunk.77889900aabb.js".to_owned(),
            hash: "77889900aabb".to_owned(),
            raw_bytes: 600,
            gz_bytes: Some(250),
            br_bytes: Some(200),
            integrity: None,
        }],
        wasm: Some(AssetRecord {
            path: "assets/app.aabbccddeeff.wasm".to_owned(),
            hash: "aabbccddeeff".to_owned(),
            raw_bytes: 16384,
            gz_bytes: Some(8192),
            br_bytes: Some(6400),
            integrity: None,
        }),
        wasm_chunks: BTreeMap::new(),
        assets: BTreeMap::new(),
        dictionaries: Vec::new(),
        fonts: Vec::new(),
    };

    let expected_link = format!(
        "<https://api.example.com>; rel=preconnect; crossorigin, {}",
        manifest.early_hints_link_header("/")
    );
    let page = SsrPageOptions::new("Manifest SSR", web_backend)
        .with_asset_manifest(&manifest, "/")
        .with_preconnect_url("wss://api.example.com:443/ws", Some("https://app.example.com"));
    assert_eq!(page.early_hints_link_header(), Some(expected_link.as_str()));

    let pool = SsrLocalPool::with_config(SsrLocalPoolConfig::default().with_worker_count(1))
        .expect("pool");

    // Fast path response carries Link header + HTML preload/modulepreload/boot tags.
    let resp = render_reactive_stream(
        &pool,
        page.clone(),
        StreamPlan::default(),
        || ReactiveSurface::new(SurfaceId::ROOT, || Text("Fast Manifest")),
    )
    .await
    .expect("fast render");
    assert_eq!(
        resp.headers().get("link").and_then(|v| v.to_str().ok()),
        Some(expected_link.as_str())
    );
    let html = collect_all_html(resp.into_body()).await;
    assert!(html.contains("<link rel=\"preconnect\" href=\"https://api.example.com\" crossorigin>"), "{html}");
    assert!(html.contains("<link rel=\"modulepreload\" href=\"/assets/app.112233445566.js\">"), "{html}");
    assert!(html.contains("<link rel=\"modulepreload\" href=\"/assets/chunk.77889900aabb.js\">"), "{html}");
    assert!(html.contains("<link rel=\"preload\" href=\"/assets/app.aabbccddeeff.wasm\" as=\"fetch\" crossorigin>"), "{html}");
    assert!(html.contains("<script type=\"speculationrules\">{\"prefetch\":"), "{html}");
    assert!(html.contains("<script type=\"module\" async src=\"/assets/app.112233445566.js\"></script>"), "{html}");

    // Also verify fonts from `AssetManifest`: inlined critical font + external critical font + non-critical font,
    // with CSP nonce stamped onto `<style nonce="..." data-nv-fonts>`.
    use nativeview_web_delivery::font::{FontAssetRecord, FontDelivery, FontDisplay};
    let mut font_manifest = manifest.clone();
    font_manifest.fonts = vec![
        FontAssetRecord {
            family: "Geist".to_owned(),
            weight: "100 900".to_owned(),
            style: "normal".to_owned(),
            critical: true,
            display: FontDisplay::Block,
            unicode_range: Some("U+0000-00FF".to_owned()),
            mime: "font/woff2".to_owned(),
            format: "woff2".to_owned(),
            delivery: FontDelivery::Inlined {
                data_uri: "data:font/woff2;base64,d09GMg==".to_owned(),
                raw_bytes: 4,
            },
        },
        FontAssetRecord {
            family: "DisplaySerif".to_owned(),
            weight: "700".to_owned(),
            style: "normal".to_owned(),
            critical: true,
            display: FontDisplay::Optional,
            unicode_range: None,
            mime: "font/woff2".to_owned(),
            format: "woff2".to_owned(),
            delivery: FontDelivery::External {
                asset: AssetRecord {
                    path: "assets/display.1234567890ab.woff2".to_owned(),
                    hash: "1234567890ab".to_owned(),
                    raw_bytes: 40_000,
                    gz_bytes: None,
                    br_bytes: None,
                    integrity: None,
                },
            },
        },
        FontAssetRecord {
            family: "Mono".to_owned(),
            weight: "400".to_owned(),
            style: "normal".to_owned(),
            critical: false,
            display: FontDisplay::Swap,
            unicode_range: None,
            mime: "font/woff2".to_owned(),
            format: "woff2".to_owned(),
            delivery: FontDelivery::External {
                asset: AssetRecord {
                    path: "assets/mono.abcdef012345.woff2".to_owned(),
                    hash: "abcdef012345".to_owned(),
                    raw_bytes: 12_000,
                    gz_bytes: None,
                    br_bytes: None,
                    integrity: None,
                },
            },
        },
    ];
    let font_page = SsrPageOptions::new("Font Manifest SSR", web_backend)
        .with_asset_manifest(&font_manifest, "/")
        .with_style_nonce("csp-nonce-42");
    let font_resp = render_reactive_stream(
        &pool,
        font_page,
        StreamPlan::default(),
        || ReactiveSurface::new(SurfaceId::ROOT, || Text("Fast Font Manifest")),
    )
    .await
    .expect("fast font render");
    let font_link = font_resp
        .headers()
        .get("link")
        .and_then(|v| v.to_str().ok())
        .expect("font link header");
    assert!(
        font_link.contains("</assets/display.1234567890ab.woff2>; rel=preload; as=font; type=font/woff2; crossorigin; fetchpriority=high"),
        "font_link={font_link}"
    );
    assert!(!font_link.contains("mono.abcdef012345.woff2"), "non-critical font in Link: {font_link}");
    let font_html = collect_all_html(font_resp.into_body()).await;
    assert!(
        font_html.contains("<link rel=\"preload\" href=\"/assets/display.1234567890ab.woff2\" as=\"font\" type=\"font/woff2\" crossorigin fetchpriority=\"high\">"),
        "{font_html}"
    );
    assert!(!font_html.contains("rel=\"preload\" href=\"/assets/mono.abcdef012345.woff2\""), "{font_html}");
    assert!(font_html.contains("<style nonce=\"csp-nonce-42\" data-nv-fonts>"), "{font_html}");
    assert!(font_html.contains("data:font/woff2;base64,d09GMg=="), "{font_html}");
    assert!(font_html.contains("font-display:block"), "{font_html}");
    assert!(font_html.contains("url(\"/assets/display.1234567890ab.woff2\")"), "{font_html}");
    assert!(font_html.contains("url(\"/assets/mono.abcdef012345.woff2\")"), "{font_html}");

    // Streaming path also carries the Link header and wasm preload in its shell.
    let (tx, rx) = oneshot::channel::<()>();
    let resp_stream = render_reactive_stream(
        &pool,
        page,
        StreamPlan::default(),
        move || {
            ReactiveSurface::new(SurfaceId::ROOT, move || {
                let mut rx = Some(rx);
                StreamingSuspense::new(
                    "hero",
                    nativeview_view::LazyChildren::new(move || {
                        if let (Some(susp), Some(rx)) = (try_use_context::<SuspenseContext>(), rx.take()) {
                            let guard = susp.suspend();
                            spawn(async move {
                                let _ = rx.await;
                                drop(guard);
                            });
                        }
                        Text("Streamed Content")
                    }),
                    || Text("Loading..."),
                )
            })
        },
    )
    .await
    .expect("stream render");
    assert_eq!(
        resp_stream.headers().get("link").and_then(|v| v.to_str().ok()),
        Some(expected_link.as_str())
    );
    let _ = tx.send(());
    let streamed_html = collect_all_html(resp_stream.into_body()).await;
    assert!(streamed_html.contains("<link rel=\"preconnect\" href=\"https://api.example.com\" crossorigin>"), "{streamed_html}");
    assert!(streamed_html.contains("<link rel=\"preload\" href=\"/assets/app.aabbccddeeff.wasm\" as=\"fetch\" crossorigin>"), "{streamed_html}");
    assert!(streamed_html.contains("<script type=\"speculationrules\">{\"prefetch\":"), "{streamed_html}");
}
