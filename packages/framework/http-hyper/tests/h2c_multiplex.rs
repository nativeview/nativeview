//! Live prior-knowledge HTTP/2 (`h2c`) multiplexed RPC tests for `HyperTransport` and
//! `serve_service_with_config`: single-connection barrier-synchronized 16-way concurrency,
//! `Version::HTTP_2` verification, typed errors & invalidation tags, byte caps, non-Tokio
//! background runtime, and graceful HTTP/2 `GOAWAY` drain of in-flight RPCs.

use core::convert::Infallible;
use core::future::Future;
use core::pin::Pin;
use core::sync::atomic::{AtomicUsize, Ordering};
use core::task::{Context, Poll};
use core::time::Duration;
use std::sync::Arc;

use bytes::Bytes;
use http::{Request, Response, Version};
use http_body_util::Full;
use hyper::body::Incoming;
use nativeview_http_hyper::{
    serve_service_with_config, HttpProtocol, HyperTransport, NvHyperService, ServeConfig,
};
use nativeview_rpc::{
    call, procedures, DomainStatus, RpcError, RpcStatus, Tag64, MAX_INVALIDATE_HEADER_TAGS,
};
use nativeview_server::{AnonymousAuth, CsrfPolicy, Cx, RpcRegistry, Server, ServerConfig};
use tokio::net::TcpListener;
use tokio::sync::{oneshot, Barrier, Mutex, Notify};

#[derive(Clone, Debug, PartialEq, Eq, minicbor::Encode, minicbor::Decode)]
#[cbor(map)]
struct EchoReq {
    #[n(0)]
    text: String,
}

#[derive(Clone, Debug, PartialEq, Eq, minicbor::Encode, minicbor::Decode)]
#[cbor(map)]
struct EchoRes {
    #[n(0)]
    text: String,
}

#[derive(Clone, Debug, PartialEq, Eq, minicbor::Encode, minicbor::Decode)]
enum DemoErr {
    #[n(0)]
    Empty,
}

impl DomainStatus for DemoErr {
    fn rpc_status(&self) -> RpcStatus {
        RpcStatus::Unprocessable
    }
}

procedures! {
    query Echo = "h2c.v1.Test/Echo" (EchoReq) -> EchoRes, DemoErr;
    query BarrierSync = "h2c.v1.Test/BarrierSync" (u64) -> u64, DemoErr;
    action Bump = "h2c.v1.Test/Bump" (u64) -> u64, DemoErr;
    action BulkInvalidate = "h2c.v1.Test/BulkInvalidate" (u64) -> u64, DemoErr;
    query Gated = "h2c.v1.Test/Gated" (u64) -> u64, DemoErr;
}

#[derive(Clone)]
struct DemoState {
    barrier: Arc<Barrier>,
    gated_entered: Arc<Notify>,
    gated_release: Arc<Mutex<Option<oneshot::Receiver<()>>>>,
}

#[derive(Clone)]
struct VersionCountingService<S> {
    inner: S,
    h2_count: Arc<AtomicUsize>,
    non_h2_count: Arc<AtomicUsize>,
}

impl<S> hyper::service::Service<Request<Incoming>> for VersionCountingService<S>
where
    S: hyper::service::Service<
            Request<Incoming>,
            Response = Response<Full<Bytes>>,
            Error = Infallible,
        > + Clone
        + Send
        + 'static,
    S::Future: Send + 'static,
{
    type Response = Response<Full<Bytes>>;
    type Error = Infallible;
    type Future = Pin<Box<dyn Future<Output = Result<Self::Response, Self::Error>> + Send>>;

    fn call(&self, req: Request<Incoming>) -> Self::Future {
        if req.version() == Version::HTTP_2 {
            self.h2_count.fetch_add(1, Ordering::Relaxed);
        } else {
            self.non_h2_count.fetch_add(1, Ordering::Relaxed);
        }
        let inner = self.inner.clone();
        Box::pin(async move { inner.call(req).await })
    }
}

fn build_h2_server(
    state: DemoState,
    max_body_bytes: usize,
) -> Server<DemoState, (), AnonymousAuth> {
    let mut reg = RpcRegistry::<DemoState, ()>::builder();
    reg.register::<Echo, _, _>(|_cx: Cx<DemoState, ()>, req: EchoReq| async move {
        if req.text.is_empty() {
            return Err(DemoErr::Empty);
        }
        Ok(EchoRes { text: req.text })
    });
    reg.register::<BarrierSync, _, _>(|cx: Cx<DemoState, ()>, id: u64| async move {
        // Every concurrent stream MUST arrive concurrently before ANY stream returns!
        // Under `ServeConfig { max_connections: 1, .. }`, this is impossible on HTTP/1.1
        // and mathematically proves true HTTP/2 stream multiplexing on a single TCP socket.
        cx.state.barrier.wait().await;
        Ok(id.wrapping_mul(10))
    });
    reg.register::<Bump, _, _>(|cx: Cx<DemoState, ()>, n: u64| async move {
        cx.invalidate(Tag64::keyed("h2-counter", n));
        Ok(n + 1)
    });
    reg.register::<BulkInvalidate, _, _>(|cx: Cx<DemoState, ()>, count: u64| async move {
        for i in 0..count {
            cx.invalidate(Tag64::keyed("h2-bulk", i));
        }
        Ok(count)
    });
    reg.register::<Gated, _, _>(|cx: Cx<DemoState, ()>, n: u64| async move {
        cx.state.gated_entered.notify_one();
        let rx = cx.state.gated_release.lock().await.take();
        if let Some(rx) = rx {
            let _ = rx.await;
        }
        Ok(n + 100)
    });
    Server::new(
        state,
        reg.build(),
        AnonymousAuth,
        CsrfPolicy::allow_origins(["http://127.0.0.1"]),
        ServerConfig {
            max_body_bytes,
            ..ServerConfig::default()
        },
    )
}

#[tokio::test]
async fn h2c_single_connection_multiplexes_16_concurrent_rpcs_and_preserves_rpc_semantics() {
    const CONCURRENCY: usize = 16;

    let (gate_tx, gate_rx) = oneshot::channel::<()>();
    let gated_entered = Arc::new(Notify::new());
    let state = DemoState {
        barrier: Arc::new(Barrier::new(CONCURRENCY)),
        gated_entered: Arc::clone(&gated_entered),
        gated_release: Arc::new(Mutex::new(Some(gate_rx))),
    };

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let (shutdown_tx, shutdown_rx) = oneshot::channel::<()>();

    let h2_count = Arc::new(AtomicUsize::new(0));
    let non_h2_count = Arc::new(AtomicUsize::new(0));
    let svc = VersionCountingService {
        inner: NvHyperService::new(build_h2_server(state, 256)),
        h2_count: Arc::clone(&h2_count),
        non_h2_count: Arc::clone(&non_h2_count),
    };

    // Strict `max_connections: 1` forces all concurrent RPC streams through ONE TCP socket!
    let config = ServeConfig {
        max_connections: 1,
        http2_max_concurrent_streams: 64,
        http2_keep_alive_interval: Some(Duration::from_secs(5)),
        http2_keep_alive_timeout: Duration::from_secs(2),
        graceful_shutdown_timeout: Duration::from_secs(2),
        ..ServeConfig::default()
    };
    let server_task = tokio::spawn(async move {
        serve_service_with_config(listener, svc, config, async {
            let _ = shutdown_rx.await;
        })
        .await
        .unwrap();
    });

    let transport = HyperTransport::new_http2(format!("http://{addr}"))
        .with_connect_timeout(Duration::from_secs(5))
        .with_http2_keep_alive(Some(Duration::from_secs(5)), Duration::from_secs(2));
    assert_eq!(transport.protocol(), HttpProtocol::Http2PriorKnowledge);

    // 1. Fire 16 concurrent barrier-synchronized RPCs over the ONE TCP connection.
    let mut handles = Vec::with_capacity(CONCURRENCY);
    for i in 0..CONCURRENCY as u64 {
        let tx = transport.clone();
        handles.push(tokio::spawn(async move {
            call::<BarrierSync>(&tx, &i).await.unwrap().value
        }));
    }
    let mut results = Vec::with_capacity(CONCURRENCY);
    for h in handles {
        let val = tokio::time::timeout(Duration::from_secs(5), h)
            .await
            .expect("16-way HTTP/2 multiplexed barrier must not deadlock")
            .unwrap();
        results.push(val);
    }
    let expected: Vec<u64> = (0..CONCURRENCY as u64).map(|i| i * 10).collect();
    assert_eq!(results, expected);

    // 2. Typed query, domain error, explicit Tag64 invalidation, and wildcard >128 invalidation.
    let echo = call::<Echo>(
        &transport,
        &EchoReq {
            text: "hello-h2c".into(),
        },
    )
    .await
    .unwrap();
    assert_eq!(echo.value.text, "hello-h2c");

    let dom_err = call::<Echo>(&transport, &EchoReq { text: String::new() })
        .await
        .unwrap_err();
    assert_eq!(
        dom_err,
        RpcError::Domain {
            status: RpcStatus::Unprocessable,
            error: DemoErr::Empty,
        }
    );

    let bumped = call::<Bump>(&transport, &41).await.unwrap();
    assert_eq!(bumped.value, 42);
    assert_eq!(bumped.invalidated_tags, vec![Tag64::keyed("h2-counter", 41)]);
    assert!(!bumped.invalidate_all);

    let bulk = call::<BulkInvalidate>(&transport, &(MAX_INVALIDATE_HEADER_TAGS as u64 + 10))
        .await
        .unwrap();
    assert!(bulk.invalidate_all);
    assert!(bulk.invalidated_tags.is_empty());

    // 3. Oversized request body -> 413 Payload Too Large over HTTP/2.
    let big_err = call::<Echo>(
        &transport,
        &EchoReq {
            text: "x".repeat(512),
        },
    )
    .await
    .unwrap_err();
    assert!(
        matches!(
            big_err,
            RpcError::Protocol {
                status: RpcStatus::PayloadTooLarge,
                ..
            }
        ),
        "expected 413 Protocol error, got {big_err:?}"
    );

    // 4. Client `max_response_bytes` cap & explicit `https://` rejection.
    let capped = transport.clone().with_max_response_bytes(4);
    let cap_err = call::<Echo>(
        &capped,
        &EchoReq {
            text: "more-than-four-bytes".into(),
        },
    )
    .await
    .unwrap_err();
    assert!(matches!(cap_err, RpcError::Transport(_)));

    #[cfg(not(feature = "client-tls"))]
    {
        let https_h2 = HyperTransport::new("https://example.com").with_http2_prior_knowledge();
        assert_eq!(https_h2.protocol(), HttpProtocol::Http2PriorKnowledge);
        let https_err = call::<Bump>(&https_h2, &1).await.unwrap_err();
        assert!(matches!(https_err, RpcError::Transport(_)));
    }

    // 5. Graceful HTTP/2 GOAWAY drain: start a gated RPC, trigger server shutdown while it is
    //    in-flight, then release the handler and verify the RPC completes cleanly before exit.
    let inflight_tx = transport.clone();
    let inflight = tokio::spawn(async move { call::<Gated>(&inflight_tx, &7).await.unwrap().value });
    tokio::time::timeout(Duration::from_secs(2), gated_entered.notified())
        .await
        .expect("gated HTTP/2 RPC must enter handler");
    let _ = shutdown_tx.send(());
    // Give graceful shutdown a moment to emit GOAWAY, then release the in-flight RPC.
    tokio::time::sleep(Duration::from_millis(20)).await;
    gate_tx.send(()).unwrap();
    let gated_val = tokio::time::timeout(Duration::from_secs(2), inflight)
        .await
        .expect("in-flight HTTP/2 RPC must drain cleanly during GOAWAY shutdown")
        .unwrap();
    assert_eq!(gated_val, 107);

    drop(transport);
    drop(capped);
    tokio::time::timeout(Duration::from_secs(3), server_task)
        .await
        .expect("server must shut down promptly after HTTP/2 drain")
        .unwrap();

    // Every single exchange observed by the server MUST have been genuine HTTP/2.
    assert_eq!(non_h2_count.load(Ordering::Relaxed), 0);
    assert!(
        h2_count.load(Ordering::Relaxed) >= CONCURRENCY + 6,
        "expected at least {} HTTP/2 requests, saw {}",
        CONCURRENCY + 6,
        h2_count.load(Ordering::Relaxed)
    );
}

#[tokio::test]
async fn h2c_background_runtime_works_from_non_tokio_ui_thread() {
    let (_gate_tx, gate_rx) = oneshot::channel::<()>();
    let state = DemoState {
        barrier: Arc::new(Barrier::new(1)),
        gated_entered: Arc::new(Notify::new()),
        gated_release: Arc::new(Mutex::new(Some(gate_rx))),
    };
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let (shutdown_tx, shutdown_rx) = oneshot::channel::<()>();

    let h2_count = Arc::new(AtomicUsize::new(0));
    let non_h2_count = Arc::new(AtomicUsize::new(0));
    let svc = VersionCountingService {
        inner: NvHyperService::new(build_h2_server(state, 1024)),
        h2_count: Arc::clone(&h2_count),
        non_h2_count: Arc::clone(&non_h2_count),
    };
    let srv_task = tokio::spawn(async move {
        serve_service_with_config(listener, svc, ServeConfig::default(), async {
            let _ = shutdown_rx.await;
        })
        .await
        .unwrap();
    });

    let base_url = format!("http://{addr}");
    let (res_tx, res_rx) = oneshot::channel();
    let ui_thread = std::thread::spawn(move || {
        assert!(tokio::runtime::Handle::try_current().is_err());
        let client = HyperTransport::new_http2(base_url)
            .with_background_runtime()
            .unwrap();
        let req = EchoReq {
            text: "h2-from-winit-thread".into(),
        };
        let mut fut = std::pin::pin!(call::<Echo>(&client, &req));
        let thread = std::thread::current();
        struct ThreadWake(std::thread::Thread);
        impl std::task::Wake for ThreadWake {
            fn wake(self: std::sync::Arc<Self>) {
                self.0.unpark();
            }
        }
        let waker = std::task::Waker::from(std::sync::Arc::new(ThreadWake(thread)));
        let mut cx = Context::from_waker(&waker);
        let res = loop {
            match fut.as_mut().poll(&mut cx) {
                Poll::Ready(res) => break res,
                Poll::Pending => std::thread::park(),
            }
        };
        let _ = res_tx.send(res);
    });
    let reply = res_rx.await.expect("UI thread result").unwrap();
    ui_thread.join().expect("UI thread must not panic");
    assert_eq!(reply.value.text, "h2-from-winit-thread");
    assert_eq!(non_h2_count.load(Ordering::Relaxed), 0);
    assert_eq!(h2_count.load(Ordering::Relaxed), 1);

    let _ = shutdown_tx.send(());
    srv_task.await.unwrap();
}
