//! End-to-end tests for `HttpRpcTransport` (`feature = "rpc"`) executing `nativeview_rpc::call`
//! over `DirectHttpEngine` and `WireHttpClient`.

#![cfg(all(feature = "rpc", not(target_arch = "wasm32")))]

use core::future::Future;
use core::pin::Pin;
use core::task::{Context, Poll, Waker};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::Arc;
use std::task::Wake;
use std::thread::{self, Thread};
use std::time::Duration;

use nativeview_http::{DirectHttpEngine, HttpClient, HttpRpcConfig, HttpRpcTransport, SsrfPolicy};
use nativeview_rpc::{
    CborCodec, RpcCodec, RpcError, RpcStatus, Tag64, TransportErrorKind, call,
    decode_get_query_param, procedures,
};

procedures! {
    query Double = "demo.v1.Math/Double" (u32) -> u32, String;
    action SetVal = "demo.v1.Math/SetVal" (u32) -> u32, String;
}

struct ThreadWaker(Thread);
impl Wake for ThreadWaker {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }
}

fn block_on<F: Future>(mut fut: F) -> F::Output {
    let waker = Waker::from(Arc::new(ThreadWaker(thread::current())));
    let mut cx = Context::from_waker(&waker);
    // SAFETY: `fut` is shadowed and never moved after pinning.
    let mut pinned = unsafe { Pin::new_unchecked(&mut fut) };
    loop {
        match pinned.as_mut().poll(&mut cx) {
            Poll::Ready(out) => return out,
            Poll::Pending => thread::park_timeout(Duration::from_millis(50)),
        }
    }
}

#[test]
fn http_rpc_transport_executes_cbor_call_domain_error_and_invalidation_headers() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let addr = listener.local_addr().expect("addr");
    let server = thread::spawn(move || {
        let codec = CborCodec::default();
        for idx in 0..4 {
            let Ok((mut stream, _)) = listener.accept() else {
                break;
            };
            let mut raw = Vec::with_capacity(512);
            let mut chunk = [0u8; 1024];
            let split = loop {
                let n = stream.read(&mut chunk).unwrap_or(0);
                if n == 0 {
                    break raw.len();
                }
                raw.extend_from_slice(&chunk[..n]);
                if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                    break pos + 4;
                }
            };
            let head = String::from_utf8_lossy(&raw[..split]).into_owned();
            let content_len = head
                .lines()
                .find_map(|l| {
                    let (k, v) = l.split_once(':')?;
                    k.trim()
                        .eq_ignore_ascii_case("content-length")
                        .then(|| v.trim().parse::<usize>().ok())
                        .flatten()
                })
                .unwrap_or(0);
            while raw.len() < split + content_len {
                let n = stream.read(&mut chunk).unwrap_or(0);
                if n == 0 {
                    break;
                }
                raw.extend_from_slice(&chunk[..n]);
            }
            let body = &raw[split..split + content_len];

            let want = b"authorization: bearer tok-123";
            assert!(
                head.as_bytes()
                    .windows(want.len())
                    .any(|w| w.eq_ignore_ascii_case(want))
            );

            let input: u32 = if idx < 3 {
                // Small Query uses GET ?q=<base64url(cbor)> without Content-Type.
                let first_line = head.lines().next().unwrap_or("");
                assert!(
                    first_line.starts_with("GET /rpc/demo.v1.Math/Double?q="),
                    "expected GET query, got: {first_line}"
                );
                let target = first_line.split_whitespace().nth(1).unwrap_or("");
                let query = target.split_once('?').map(|(_, q)| q).unwrap_or("");
                let decoded_cbor = decode_get_query_param(query, 2048).expect("decode ?q=");
                codec.decode_bounded(&decoded_cbor).expect("decode u32 arg")
            } else {
                // Action always uses POST with CBOR body.
                assert!(head.starts_with("POST /rpc/demo.v1.Math/SetVal HTTP/1.1"));
                codec.decode_bounded(body).expect("decode u32 arg")
            };
            if input == 0 {
                // Domain error response
                let mut err_buf = Vec::new();
                codec
                    .encode_into(&"zero not allowed".to_owned(), &mut err_buf)
                    .expect("encode err");
                let resp = format!(
                    "HTTP/1.1 422 Unprocessable Entity\r\nNv-Error-Kind: domain\r\nContent-Type: application/cbor\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    err_buf.len()
                );
                let _ = stream.write_all(resp.as_bytes());
                let _ = stream.write_all(&err_buf);
            } else if input == 999 {
                // Unexpected 302 redirect must be rejected as TransportErrorKind::Redirect
                let resp = "HTTP/1.1 302 Found\r\nLocation: /other\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                let _ = stream.write_all(resp.as_bytes());
            } else {
                let mut out_buf = Vec::new();
                codec
                    .encode_into(&(input * 2), &mut out_buf)
                    .expect("encode out");
                let tag = Tag64::of("math:double");
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/cbor\r\nNv-Invalidate: {tag}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    out_buf.len()
                );
                let _ = stream.write_all(resp.as_bytes());
                let _ = stream.write_all(&out_buf);
            }
            let _ = stream.flush();
        }
    });

    let engine = Arc::new(DirectHttpEngine::with_client(HttpClient::with_ssrf_policy(
        SsrfPolicy::AllowLoopback,
    )));
    let cfg = HttpRpcConfig::new(format!("http://{addr}"))
        .with_timeout_ms(5_000)
        .with_bearer_token("tok-123")
        .expect("valid bearer token");
    let transport = HttpRpcTransport::new(engine, cfg);

    // 1. Success + cache invalidation tag
    let reply = block_on(call::<Double>(&transport, &21)).expect("rpc ok");
    assert_eq!(reply.value, 42);
    assert_eq!(reply.invalidated_tags, vec![Tag64::of("math:double")]);
    assert!(!reply.invalidate_all);

    // 2. Domain error classification
    let err = block_on(call::<Double>(&transport, &0)).expect_err("domain error");
    assert_eq!(
        err,
        RpcError::Domain {
            status: RpcStatus::Unprocessable,
            error: "zero not allowed".to_owned(),
        }
    );

    // 3. Unexpected 302 redirect rejected deterministically
    let redir = block_on(call::<Double>(&transport, &999)).expect_err("redirect rejected");
    assert!(matches!(
        redir,
        RpcError::Transport(ref te) if te.kind == TransportErrorKind::Redirect
    ));

    // 4. Action always uses POST
    let act_reply = block_on(call::<SetVal>(&transport, &15)).expect("action ok");
    assert_eq!(act_reply.value, 30);

    let _ = server.join();
}

#[test]
fn http_rpc_future_drop_cancels_inflight_backend_request_promptly() {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Instant;

    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let addr = listener.local_addr().expect("addr");
    let release = Arc::new(AtomicBool::new(false));
    let release_srv = Arc::clone(&release);
    let accepted = Arc::new(AtomicBool::new(false));
    let accepted_srv = Arc::clone(&accepted);

    let server = thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let mut buf = [0u8; 512];
            let _ = stream.read(&mut buf);
            accepted_srv.store(true, Ordering::Release);
            while !release_srv.load(Ordering::Acquire) {
                thread::sleep(Duration::from_millis(10));
            }
        }
    });

    let engine = Arc::new(DirectHttpEngine::with_client(HttpClient::with_ssrf_policy(
        SsrfPolicy::AllowLoopback,
    )));
    let cfg = HttpRpcConfig::new(format!("http://{addr}")).with_timeout_ms(30_000);
    let transport = HttpRpcTransport::new(Arc::clone(&engine), cfg);

    let waker = Waker::from(Arc::new(ThreadWaker(thread::current())));
    let mut cx = Context::from_waker(&waker);
    let mut fut = Box::pin(call::<Double>(&transport, &7));
    assert!(matches!(fut.as_mut().poll(&mut cx), Poll::Pending));

    // Wait briefly until server has accepted the stalled request.
    let wait_start = Instant::now();
    while !accepted.load(Ordering::Acquire) && wait_start.elapsed() < Duration::from_secs(2) {
        thread::sleep(Duration::from_millis(5));
    }
    assert!(
        accepted.load(Ordering::Acquire),
        "server should have accepted request"
    );
    assert_eq!(engine.inflight_count(), 1);

    // Dropping the future must cooperatively cancel the in-flight HTTP worker promptly.
    let drop_start = Instant::now();
    drop(fut);
    while engine.inflight_count() > 0 && drop_start.elapsed() < Duration::from_secs(3) {
        thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(
        engine.inflight_count(),
        0,
        "dropping HttpRpcFuture must cancel in-flight request promptly"
    );

    release.store(true, Ordering::Release);
    let _ = server.join();
}

#[test]
fn http_rpc_transport_does_not_misclassify_304_as_redirect() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let addr = listener.local_addr().expect("addr");
    let server = thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let mut buf = [0u8; 512];
            let _ = stream.read(&mut buf);
            let resp = "HTTP/1.1 304 Not Modified\r\nETag: \"abc\"\r\nConnection: close\r\n\r\n";
            let _ = stream.write_all(resp.as_bytes());
            let _ = stream.flush();
        }
    });

    let engine = Arc::new(DirectHttpEngine::with_client(HttpClient::with_ssrf_policy(
        SsrfPolicy::AllowLoopback,
    )));
    let cfg = HttpRpcConfig::new(format!("http://{addr}")).with_timeout_ms(5_000);
    let transport = HttpRpcTransport::new(engine, cfg);

    let err = block_on(call::<Double>(&transport, &1)).expect_err("304 without body is not ok");
    assert!(
        !matches!(err, RpcError::Transport(ref te) if te.kind == TransportErrorKind::Redirect),
        "304 Not Modified must not be classified as TransportErrorKind::Redirect, got {err:?}"
    );
    let _ = server.join();
}
