//! Live loopback HTTP/1.1 integration tests for `HttpClient`, `DirectHttpEngine`,
//! `WireHttpClient`, `dispatch_http_wire_async`, and `export_http_direct!`.

#![cfg(not(target_arch = "wasm32"))]

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use flate2::Compression;
use flate2::write::{GzEncoder, ZlibEncoder};
use nativeview_abi::codec::{ByteTransport, TransportDoneFn, TransportError};
use nativeview_abi::{NV_DIRECT_ABI_VERSION, NvModStatus};
use nativeview_http::spec::wire::WireHttpClient;
use nativeview_http::{
    DirectHttpEngine, HttpAsyncBackend, HttpClient, HttpClientConfig, HttpError, HttpHeader,
    HttpMethod, HttpRequest, MAX_REDIRECTS, NV_MOD_HTTP_SCHEMA_HASH, SchemePolicy, SsrfPolicy,
    dispatch_http_wire_async,
};

/// Real RFC 7932 brotli payload decoding to `"hello brotli nativeview"`.
const BROTLI_OK: &[u8] = &[
    11, 11, 128, 104, 101, 108, 108, 111, 32, 98, 114, 111, 116, 108, 105, 32, 110, 97, 116, 105,
    118, 101, 118, 105, 101, 119, 3,
];

/// Real RFC 7932 brotli bomb: 14 bytes decompressing to 262,144 bytes of `'A'`.
const BROTLI_BOMB: &[u8] = &[91, 255, 255, 131, 95, 34, 40, 30, 11, 4, 114, 239, 7, 0];

fn contains_ascii_ci(haystack: &str, needle: &str) -> bool {
    let hb = haystack.as_bytes();
    let nb = needle.as_bytes();
    nb.is_empty() || hb.windows(nb.len()).any(|w| w.eq_ignore_ascii_case(nb))
}

fn read_http_request(stream: &mut std::net::TcpStream) -> String {
    let mut buf = vec![0u8; 4096];
    let n = stream.read(&mut buf).unwrap_or(0);
    String::from_utf8_lossy(&buf[..n]).into_owned()
}

fn spawn_one_shot_server(
    handler: impl FnOnce(String, &mut std::net::TcpStream) + Send + 'static,
) -> (std::net::SocketAddr, thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
    let addr = listener.local_addr().expect("local_addr");
    let handle = thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let req = read_http_request(&mut stream);
            handler(req, &mut stream);
            let _ = stream.flush();
        }
    });
    (addr, handle)
}

#[test]
fn strict_default_client_blocks_loopback_before_connecting() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let addr = listener.local_addr().expect("addr");
    let strict = HttpClient::new();
    let err = strict
        .send(&HttpRequest::get(format!("http://{addr}/secret")))
        .expect_err("BlockNonGlobal must reject loopback");
    assert!(matches!(err, HttpError::SsrfBlocked { .. }));
    drop(listener);
}

#[test]
fn cross_origin_redirect_strips_authorization_and_cookie_while_same_origin_keeps_it() {
    // Target server on a DIFFERENT port (= different origin).
    let seen_cross = Arc::new(Mutex::new(String::new()));
    let seen_cross_srv = Arc::clone(&seen_cross);
    let (target_addr, target_handle) = spawn_one_shot_server(move |req, stream| {
        *seen_cross_srv.lock().expect("lock") = req;
        let resp = "HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok";
        let _ = stream.write_all(resp.as_bytes());
    });

    // Origin server handles: /same -> /final (same origin) and /cross -> target_addr (cross origin).
    let seen_same = Arc::new(Mutex::new(String::new()));
    let seen_same_srv = Arc::clone(&seen_same);
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind origin");
    let origin_addr = listener.local_addr().expect("origin addr");
    let origin_handle = thread::spawn(move || {
        for _ in 0..3 {
            let Ok((mut stream, _)) = listener.accept() else {
                break;
            };
            let req = read_http_request(&mut stream);
            let path = req
                .lines()
                .next()
                .and_then(|l| l.split_whitespace().nth(1))
                .unwrap_or("/");
            match path {
                "/same" => {
                    let resp = "HTTP/1.1 302 Found\r\nLocation: /final\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                    let _ = stream.write_all(resp.as_bytes());
                }
                "/final" => {
                    *seen_same_srv.lock().expect("lock") = req;
                    let resp = "HTTP/1.1 200 OK\r\nContent-Length: 4\r\nConnection: close\r\n\r\nsame";
                    let _ = stream.write_all(resp.as_bytes());
                }
                "/cross" => {
                    let resp = format!(
                        "HTTP/1.1 302 Found\r\nLocation: http://{target_addr}/landed\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    );
                    let _ = stream.write_all(resp.as_bytes());
                }
                _ => {}
            }
            let _ = stream.flush();
        }
    });

    let client = HttpClient::with_ssrf_policy(SsrfPolicy::AllowLoopback);
    let make_req = |path: &str| HttpRequest {
        method: HttpMethod::Get,
        url: format!("http://{origin_addr}{path}"),
        headers: vec![
            HttpHeader {
                name: "Authorization".into(),
                value: "Bearer super-secret-token".into(),
            },
            HttpHeader {
                name: "Cookie".into(),
                value: "sid=abc123".into(),
            },
            HttpHeader {
                name: "X-Trace".into(),
                value: "keep-me".into(),
            },
        ],
        body: Vec::new(),
        timeout_ms: 5_000,
        max_response_bytes: 0,
        follow_redirects: true,
    };

    let same_resp = client.send(&make_req("/same")).expect("same-origin redirect");
    assert_eq!(same_resp.body, b"same");
    assert_eq!(same_resp.final_url, format!("http://{origin_addr}/final"));
    let same_hdrs = seen_same.lock().expect("lock").clone();
    assert!(contains_ascii_ci(&same_hdrs, "authorization: bearer super-secret-token"));
    assert!(contains_ascii_ci(&same_hdrs, "cookie: sid=abc123"));

    let cross_resp = client.send(&make_req("/cross")).expect("cross-origin redirect");
    assert_eq!(cross_resp.body, b"ok");
    assert_eq!(cross_resp.final_url, format!("http://{target_addr}/landed"));
    let cross_hdrs = seen_cross.lock().expect("lock").clone();
    assert!(
        !contains_ascii_ci(&cross_hdrs, "authorization:") && !contains_ascii_ci(&cross_hdrs, "super-secret-token"),
        "Authorization must be stripped on cross-origin redirect, saw:\n{cross_hdrs}"
    );
    assert!(
        !contains_ascii_ci(&cross_hdrs, "cookie:") && !contains_ascii_ci(&cross_hdrs, "sid=abc123"),
        "Cookie must be stripped on cross-origin redirect, saw:\n{cross_hdrs}"
    );
    assert!(contains_ascii_ci(&cross_hdrs, "x-trace: keep-me"));

    let _ = origin_handle.join();
    let _ = target_handle.join();
}

#[test]
fn redirect_per_hop_validation_blocks_metadata_scheme_and_excess_hops() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let addr = listener.local_addr().expect("addr");
    let server = thread::spawn(move || {
        for _ in 0..8 {
            let Ok((mut stream, _)) = listener.accept() else {
                break;
            };
            let req = read_http_request(&mut stream);
            let path = req
                .lines()
                .next()
                .and_then(|l| l.split_whitespace().nth(1))
                .unwrap_or("/");
            let resp = match path {
                "/to-metadata" => "HTTP/1.1 302 Found\r\nLocation: http://169.254.169.254/latest/meta-data\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_owned(),
                "/to-file" => "HTTP/1.1 302 Found\r\nLocation: file:///etc/passwd\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_owned(),
                _ => "HTTP/1.1 302 Found\r\nLocation: /loop\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_owned(),
            };
            let _ = stream.write_all(resp.as_bytes());
            let _ = stream.flush();
        }
    });

    let client = HttpClient::with_ssrf_policy(SsrfPolicy::AllowLoopback);
    assert!(matches!(
        client.send(&HttpRequest::get(format!("http://{addr}/to-metadata"))),
        Err(HttpError::SsrfBlocked { .. })
    ));
    assert!(matches!(
        client.send(&HttpRequest::get(format!("http://{addr}/to-file"))),
        Err(HttpError::SchemeBlocked(_))
    ));
    assert!(matches!(
        client.send(&HttpRequest::get(format!("http://{addr}/loop"))),
        Err(HttpError::TooManyRedirects { limit }) if limit == MAX_REDIRECTS
    ));

    // Also verify HttpsOnly rejects plaintext http:// without touching the network.
    let https_only = HttpClient::with_config(HttpClientConfig {
        ssrf_policy: SsrfPolicy::AllowLoopback,
        scheme_policy: SchemePolicy::HttpsOnly,
        ..HttpClientConfig::default()
    });
    assert!(matches!(
        https_only.send(&HttpRequest::get(format!("http://{addr}/loop"))),
        Err(HttpError::SchemeBlocked(_))
    ));
    let _ = server.join();
}

#[test]
fn chunked_transfer_streaming_byte_cap_and_gzip_deflate_brotli_bombs() {
    let mut gz_ok = GzEncoder::new(Vec::new(), Compression::default());
    gz_ok.write_all(b"hello gzip nativeview").expect("gz write");
    let gz_ok = gz_ok.finish().expect("gz finish");

    let mut def_ok = ZlibEncoder::new(Vec::new(), Compression::default());
    def_ok.write_all(b"hello deflate nativeview").expect("def write");
    let def_ok = def_ok.finish().expect("def finish");

    let mut gz_bomb = GzEncoder::new(Vec::new(), Compression::best());
    gz_bomb.write_all(&vec![0x42u8; 512 * 1024]).expect("gz bomb write");
    let gz_bomb = gz_bomb.finish().expect("gz bomb finish");
    assert!(gz_bomb.len() < 2048, "gzip bomb should be tiny on wire");

    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let addr = listener.local_addr().expect("addr");
    let server = thread::spawn(move || {
        for _ in 0..7 {
            let Ok((mut stream, _)) = listener.accept() else {
                break;
            };
            let req = read_http_request(&mut stream);
            let path = req
                .lines()
                .next()
                .and_then(|l| l.split_whitespace().nth(1))
                .unwrap_or("/");
            match path {
                "/chunked" => {
                    let resp = "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n5;ext=1\r\nhello\r\n6\r\n world\r\n0\r\nX-Trailer: done\r\n\r\n";
                    let _ = stream.write_all(resp.as_bytes());
                }
                "/chunked-too-big" => {
                    let hdr = "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n";
                    let _ = stream.write_all(hdr.as_bytes());
                    let _ = stream.write_all(b"40\r\n");
                    let _ = stream.write_all(&[b'x'; 64]);
                    let _ = stream.write_all(b"\r\n40\r\n");
                    let _ = stream.write_all(&[b'y'; 64]);
                    let _ = stream.write_all(b"\r\n0\r\n\r\n");
                }
                "/gzip-ok" => {
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nContent-Encoding: gzip\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        gz_ok.len()
                    );
                    let _ = stream.write_all(hdr.as_bytes());
                    let _ = stream.write_all(&gz_ok);
                }
                "/deflate-ok" => {
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nContent-Encoding: deflate\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        def_ok.len()
                    );
                    let _ = stream.write_all(hdr.as_bytes());
                    let _ = stream.write_all(&def_ok);
                }
                "/br-ok" => {
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nContent-Encoding: br\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        BROTLI_OK.len()
                    );
                    let _ = stream.write_all(hdr.as_bytes());
                    let _ = stream.write_all(BROTLI_OK);
                }
                "/gzip-bomb" => {
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nContent-Encoding: gzip\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        gz_bomb.len()
                    );
                    let _ = stream.write_all(hdr.as_bytes());
                    let _ = stream.write_all(&gz_bomb);
                }
                "/br-bomb" => {
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nContent-Encoding: br\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        BROTLI_BOMB.len()
                    );
                    let _ = stream.write_all(hdr.as_bytes());
                    let _ = stream.write_all(BROTLI_BOMB);
                }
                _ => {}
            }
            let _ = stream.flush();
        }
    });

    let client = HttpClient::with_ssrf_policy(SsrfPolicy::AllowLoopback);

    let r = client.send(&HttpRequest::get(format!("http://{addr}/chunked"))).expect("chunked");
    assert_eq!(r.body, b"hello world");

    let mut capped = HttpRequest::get(format!("http://{addr}/chunked-too-big"));
    capped.max_response_bytes = 100;
    assert!(matches!(client.send(&capped), Err(HttpError::ResponseTooLarge { limit: 100, .. })));

    assert_eq!(
        client.send(&HttpRequest::get(format!("http://{addr}/gzip-ok"))).expect("gzip").body,
        b"hello gzip nativeview"
    );
    assert_eq!(
        client.send(&HttpRequest::get(format!("http://{addr}/deflate-ok"))).expect("deflate").body,
        b"hello deflate nativeview"
    );
    assert_eq!(
        client.send(&HttpRequest::get(format!("http://{addr}/br-ok"))).expect("br").body,
        b"hello brotli nativeview"
    );

    let mut gz_req = HttpRequest::get(format!("http://{addr}/gzip-bomb"));
    gz_req.max_response_bytes = 4096;
    assert!(matches!(
        client.send(&gz_req),
        Err(HttpError::ResponseTooLarge { limit: 4096, .. })
    ));

    let mut br_req = HttpRequest::get(format!("http://{addr}/br-bomb"));
    br_req.max_response_bytes = 4096;
    assert!(matches!(
        client.send(&br_req),
        Err(HttpError::ResponseTooLarge { limit: 4096, .. })
    ));

    let _ = server.join();
}

#[test]
fn direct_http_engine_roundtrip_wire_bridge_and_cooperative_cancellation() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let addr = listener.local_addr().expect("addr");
    let release_stall = Arc::new(AtomicBool::new(false));
    let release_srv = Arc::clone(&release_stall);
    let server = thread::spawn(move || {
        for _ in 0..2 {
            let Ok((mut stream, _)) = listener.accept() else {
                break;
            };
            let req = read_http_request(&mut stream);
            let path = req
                .lines()
                .next()
                .and_then(|l| l.split_whitespace().nth(1))
                .unwrap_or("/");
            if path == "/stall" {
                while !release_srv.load(Ordering::Relaxed) {
                    thread::sleep(Duration::from_millis(15));
                }
            } else {
                let resp = "HTTP/1.1 200 OK\r\nX-Engine: direct\r\nContent-Length: 4\r\nConnection: close\r\n\r\npong";
                let _ = stream.write_all(resp.as_bytes());
                let _ = stream.flush();
            }
        }
    });

    // 1. DirectHttpEngine + WireHttpClient round-trip through generated dispatch_http_wire_async.
    struct DirectWireTransport {
        engine: Arc<DirectHttpEngine>,
        next_id: std::sync::atomic::AtomicU64,
    }
    impl ByteTransport for DirectWireTransport {
        fn call_sync(
            &self,
            _s: u32,
            _m: u32,
            _r: &[u8],
            _on_reply: &mut dyn FnMut(&[u8]),
        ) -> Result<(), TransportError> {
            Err(TransportError::Unsupported)
        }
        fn call_async(&self, _s: u32, method_id: u32, req: &[u8], on_done: TransportDoneFn) {
            let id = self.next_id.fetch_add(1, Ordering::Relaxed);
            let mut engine_ref = &*self.engine;
            dispatch_http_wire_async(&mut engine_ref, id, method_id, req, on_done);
        }
        fn call_async_cancellable(
            &self,
            _s: u32,
            method_id: u32,
            req: &[u8],
            on_done: TransportDoneFn,
        ) -> Option<u64> {
            let id = self.next_id.fetch_add(1, Ordering::Relaxed);
            let mut engine_ref = &*self.engine;
            dispatch_http_wire_async(&mut engine_ref, id, method_id, req, on_done);
            Some(id)
        }
        fn cancel_async(&self, call_id: u64) {
            self.engine.cancel(call_id);
        }
    }

    let engine = Arc::new(DirectHttpEngine::with_client(HttpClient::with_ssrf_policy(
        SsrfPolicy::AllowLoopback,
    )));
    let wire_client = WireHttpClient::new(DirectWireTransport {
        engine: Arc::clone(&engine),
        next_id: std::sync::atomic::AtomicU64::new(1),
    });

    let (tx, rx) = mpsc::channel();
    wire_client.send(
        HttpRequest::get(format!("http://{addr}/ping")),
        Box::new(move |res| {
            let _ = tx.send(res);
        }),
    );
    let resp = rx
        .recv_timeout(Duration::from_secs(5))
        .expect("wire reply")
        .expect("ok response");
    assert_eq!(resp.status, 200);
    assert_eq!(resp.body, b"pong");
    assert_eq!(resp.header("x-engine"), Some("direct"));

    // 2. Cooperative cancellation interrupts a stalled server promptly (< 2s despite 30s timeout).
    let (cancel_tx, cancel_rx) = mpsc::channel();
    let mut slow_req = HttpRequest::get(format!("http://{addr}/stall"));
    slow_req.timeout_ms = 30_000;
    let t0 = Instant::now();
    let req_id = wire_client
        .send(
            slow_req,
            Box::new(move |res| {
                let _ = cancel_tx.send(res);
            }),
        )
        .expect("cancellable request id");
    thread::sleep(Duration::from_millis(40));
    HttpAsyncBackend::cancel(&wire_client, req_id);
    let cancel_res = cancel_rx
        .recv_timeout(Duration::from_secs(3))
        .expect("cancelled promptly");
    assert_eq!(cancel_res, Err(NvModStatus::Cancelled));
    assert!(t0.elapsed() < Duration::from_secs(3));

    release_stall.store(true, Ordering::Relaxed);
    let _ = server.join();
}

#[test]
fn export_http_direct_macro_emits_valid_c_abi_symbols() {
    mod exported {
        use nativeview_abi::NvModStatus;
        use nativeview_http::{DirectHttpEngine, HttpHybrid, HttpRequest, HttpResponse};

        #[derive(Default)]
        pub struct ExportedHttp(DirectHttpEngine);

        impl HttpHybrid for ExportedHttp {
            fn send(
                &mut self,
                request_id: u64,
                req: HttpRequest,
                on_done: impl FnOnce(Result<HttpResponse, NvModStatus>) + Send + 'static,
            ) {
                self.0.send(request_id, req, on_done);
            }

            fn send_cancel(&mut self, request_id: u64) {
                self.0.send_cancel(request_id);
            }
        }

        nativeview_http::export_http_direct!(ExportedHttp);
    }

    assert_eq!(exported::nv_mod_http_abi_version(), NV_DIRECT_ABI_VERSION);
    assert_eq!(exported::nv_mod_http_schema_hash(), NV_MOD_HTTP_SCHEMA_HASH);
    // SAFETY: `nv_mod_http_create` / `nv_mod_http_destroy` are generated by `export_http_direct!`.
    let handle = unsafe { exported::nv_mod_http_create() };
    assert!(!handle.is_null());
    // SAFETY: valid handle returned by `nv_mod_http_create`.
    unsafe { exported::nv_mod_http_destroy(handle) };
}

#[cfg(feature = "https")]
#[test]
fn loopback_https_supports_tls13_tls12_http11_alpn_and_validates_peer_identity() {
    use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};

    let cert = rcgen::generate_simple_self_signed(vec!["127.0.0.1".to_owned()])
        .expect("generate self-signed loopback cert");
    let cert_der: CertificateDer<'static> = cert.cert.der().clone();
    let key_der = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(cert.signing_key.serialize_der()));

    let make_server_cfg = |versions: &[&'static rustls::SupportedProtocolVersion]| {
        #[allow(deprecated)]
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let mut cfg = rustls::ServerConfig::builder_with_provider(provider)
            .with_protocol_versions(versions)
            .expect("protocol versions")
            .with_no_client_auth()
            .with_single_cert(vec![cert_der.clone()], key_der.clone_key())
            .expect("server cert");
        cfg.alpn_protocols = vec![b"http/1.1".to_vec()];
        Arc::new(cfg)
    };

    // Exercise both TLS 1.3 and TLS 1.2 servers, verifying http/1.1 ALPN negotiation.
    for (label, versions) in [
        ("tls13", &[&rustls::version::TLS13][..]),
        ("tls12", &[&rustls::version::TLS12][..]),
    ] {
        let server_cfg = make_server_cfg(versions);
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind tls loopback");
        let addr = listener.local_addr().expect("tls addr");
        let observed_alpn = Arc::new(Mutex::new(None::<Vec<u8>>));
        let alpn_srv = Arc::clone(&observed_alpn);

        let mobile = cfg!(any(target_os = "android", target_os = "ios"));
        let srv = thread::spawn(move || {
            for _ in 0..(3 + usize::from(mobile)) {
                let Ok((tcp, _)) = listener.accept() else {
                    break;
                };
                let conn = rustls::ServerConnection::new(Arc::clone(&server_cfg)).expect("srv conn");
                let mut tls = rustls::StreamOwned::new(conn, tcp);
                let mut buf = [0u8; 2048];
                if tls.read(&mut buf).is_err() {
                    continue;
                }
                if let Some(proto) = tls.conn.alpn_protocol() {
                    *alpn_srv.lock().expect("lock") = Some(proto.to_vec());
                }
                let body = format!("ok-{label}");
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = tls.write_all(resp.as_bytes());
                let _ = tls.flush();
            }
        });

        let mut roots = rustls::RootCertStore::empty();
        roots.add(cert_der.clone()).expect("add test root");
        let tls_cfg = nativeview_http::tls_config_with_roots(roots).expect("tls config");
        let trusted_client = HttpClient::with_config(HttpClientConfig {
            ssrf_policy: SsrfPolicy::AllowLoopback,
            scheme_policy: SchemePolicy::HttpsOnly,
            tls_config: Some(tls_cfg),
            ..HttpClientConfig::default()
        });

        let resp = trusted_client
            .send(&HttpRequest::get(format!("https://{addr}/check")))
            .expect("trusted loopback HTTPS must succeed");
        assert_eq!(resp.status, 200);
        assert_eq!(resp.body, format!("ok-{label}").as_bytes());
        assert_eq!(
            observed_alpn.lock().expect("lock").as_deref(),
            Some(b"http/1.1".as_slice()),
            "client must advertise http/1.1 ALPN for {label}"
        );

        // Untrusted client (empty trust store) must fail TLS verification cleanly.
        let untrusted_tls =
            nativeview_http::tls_config_with_roots(rustls::RootCertStore::empty()).expect("empty");
        let untrusted_client = HttpClient::with_config(HttpClientConfig {
            ssrf_policy: SsrfPolicy::AllowLoopback,
            tls_config: Some(untrusted_tls),
            ..HttpClientConfig::default()
        });
        let err = untrusted_client
            .send(&HttpRequest::get(format!("https://{addr}/check")))
            .expect_err("untrusted self-signed cert must be rejected");
        assert!(matches!(err, HttpError::Io(_)));

        let err = trusted_client
            .send(&HttpRequest::get(format!("https://localhost:{}/check", addr.port())))
            .expect_err("a trusted certificate for the wrong host must be rejected");
        assert!(
            matches!(&err, HttpError::Io(detail) if detail.contains("not valid for name")),
            "{err}"
        );

        if mobile {
            let system_client = HttpClient::with_ssrf_policy(SsrfPolicy::AllowLoopback);
            let err = system_client
                .send(&HttpRequest::get(format!("https://{addr}/check")))
                .expect_err("the mobile system trust path must reject a self-signed certificate");
            assert!(
                matches!(&err, HttpError::Io(detail) if detail.contains("invalid peer certificate")),
                "{err}"
            );
        }

        let _ = srv.join();
    }
}
