//! Integration tests for `nativeview-http` v2 connection pooling, TLS reuse, RFC 9111 HTTP cache,
//! RFC 6265 cookie jar, SSRF across redirects, W3C `traceparent`, and DevTools metrics wiring.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::Duration;

use nativeview_abi::NvModStatus;
use nativeview_http::{
    DirectHttpEngine, HttpCacheConfig, HttpCachePolicy, HttpClient, HttpClientConfig, HttpCookie,
    HttpCookieConfig, HttpCookieMode, HttpCookieSameSite, HttpError, HttpHeader, HttpHybrid,
    HttpRequest, HttpTracePropagation, SsrfPolicy, default_session_config,
};
use nativeview_test_support::loader_common::TempDirGuard;

fn read_http_req_head(stream: &mut impl Read) -> Option<String> {
    let mut buf = Vec::new();
    let mut b = [0u8; 1];
    while !buf.ends_with(b"\r\n\r\n") {
        match stream.read(&mut b) {
            Ok(0) => return None,
            Ok(_) => buf.push(b[0]),
            Err(_) => return None,
        }
    }
    String::from_utf8(buf).ok()
}

#[test]
fn connection_pool_reuses_keep_alive_evicts_close_and_retries_stale_socket() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let accepts = Arc::new(AtomicUsize::new(0));
    let accepts_srv = Arc::clone(&accepts);

    let server = thread::spawn(move || {
        // Socket 1: serves 2 keep-alive requests, then silently closes without Connection: close
        // so request 3 hits a stale pooled socket and triggers dead-socket auto-retry.
        let (mut s1, _) = listener.accept().unwrap();
        accepts_srv.fetch_add(1, Ordering::SeqCst);
        for i in 1..=2 {
            let _ = read_http_req_head(&mut s1).unwrap();
            let body = format!("ka-{i}");
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: keep-alive\r\n\r\n{}",
                body.len(),
                body
            );
            s1.write_all(resp.as_bytes()).unwrap();
            s1.flush().unwrap();
        }
        drop(s1);

        // Socket 2: serves retried request 3 with `Connection: close` (must be evicted).
        let (mut s2, _) = listener.accept().unwrap();
        accepts_srv.fetch_add(1, Ordering::SeqCst);
        let _ = read_http_req_head(&mut s2).unwrap();
        s2.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 7\r\nConnection: close\r\n\r\nretried")
            .unwrap();
        drop(s2);

        // Socket 3: proves socket 2 was evicted after `Connection: close`.
        let (mut s3, _) = listener.accept().unwrap();
        accepts_srv.fetch_add(1, Ordering::SeqCst);
        let _ = read_http_req_head(&mut s3).unwrap();
        s3.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\nConnection: close\r\n\r\nfresh")
            .unwrap();
    });

    let client = HttpClient::with_ssrf_policy(SsrfPolicy::AllowLoopback);
    let url = format!("http://{addr}/ping");

    let r1 = client.send(&HttpRequest::get(&url)).unwrap();
    assert_eq!(r1.body, b"ka-1");
    let m1 = r1.metrics.as_ref().unwrap();
    assert!(!m1.reused_connection);
    assert_eq!(m1.remote_ip.as_deref(), Some("127.0.0.1"));

    let r2 = client.send(&HttpRequest::get(&url)).unwrap();
    assert_eq!(r2.body, b"ka-2");
    assert!(r2.metrics.as_ref().unwrap().reused_connection);
    assert_eq!(accepts.load(Ordering::SeqCst), 1);

    thread::sleep(Duration::from_millis(40));
    let r3 = client.send(&HttpRequest::get(&url)).unwrap();
    assert_eq!(r3.body, b"retried");
    assert!(!r3.metrics.as_ref().unwrap().reused_connection);
    assert_eq!(accepts.load(Ordering::SeqCst), 2);

    let r4 = client.send(&HttpRequest::get(&url)).unwrap();
    assert_eq!(r4.body, b"fresh");
    assert!(!r4.metrics.as_ref().unwrap().reused_connection);
    assert_eq!(accepts.load(Ordering::SeqCst), 3);

    server.join().unwrap();
}

#[cfg(feature = "https")]
#[test]
fn https_tls_keep_alive_pool_reuse_and_secure_cookie() {
    use rustls::pki_types::PrivateKeyDer;

    let cert = rcgen::generate_simple_self_signed(vec!["localhost".to_owned()]).unwrap();
    let cert_der = cert.cert.der().clone();
    let key_der = PrivateKeyDer::Pkcs8(cert.signing_key.serialize_der().into());

    let server_cfg = Arc::new(
        rustls::ServerConfig::builder_with_provider(Arc::new(
            rustls::crypto::aws_lc_rs::default_provider(),
        ))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![cert_der.clone()], key_der)
        .unwrap(),
    );

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let accepts = Arc::new(AtomicUsize::new(0));
    let accepts_srv = Arc::clone(&accepts);

    let server = thread::spawn(move || {
        let (tcp, _) = listener.accept().unwrap();
        accepts_srv.fetch_add(1, Ordering::SeqCst);
        let conn = rustls::ServerConnection::new(server_cfg).unwrap();
        let mut tls = rustls::StreamOwned::new(conn, tcp);

        let _ = read_http_req_head(&mut tls).unwrap();
        tls.write_all(
            b"HTTP/1.1 200 OK\r\nSet-Cookie: sec=secret123; Path=/; Secure; HttpOnly\r\nContent-Length: 2\r\nConnection: keep-alive\r\n\r\nr1",
        )
        .unwrap();
        tls.flush().unwrap();

        let req2 = read_http_req_head(&mut tls).unwrap();
        assert!(
            req2.contains("Cookie: sec=secret123"),
            "expected Secure cookie over HTTPS, got:\n{req2}"
        );
        tls.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nr2")
            .unwrap();
        tls.flush().unwrap();
    });

    let mut roots = rustls::RootCertStore::empty();
    roots.add(cert_der).unwrap();
    let tls_cfg = nativeview_http::tls_config_with_roots(roots).unwrap();

    let client = HttpClient::with_config(HttpClientConfig {
        ssrf_policy: SsrfPolicy::AllowLoopback,
        tls_config: Some(tls_cfg),
        cookie_config: Some(HttpCookieConfig {
            mode: HttpCookieMode::Ephemeral,
            storage_path: None,
        }),
        ..HttpClientConfig::default()
    });

    let url = format!("https://localhost:{port}/secure");
    let r1 = client.send(&HttpRequest::get(&url)).unwrap();
    assert_eq!(r1.body, b"r1");
    assert!(!r1.metrics.as_ref().unwrap().reused_connection);

    let r2 = client.send(&HttpRequest::get(&url)).unwrap();
    assert_eq!(r2.body, b"r2");
    assert!(r2.metrics.as_ref().unwrap().reused_connection);
    assert_eq!(accepts.load(Ordering::SeqCst), 1);

    let plain_cookies = client
        .get_cookies(&format!("http://localhost:{port}/secure"))
        .unwrap();
    assert!(
        plain_cookies.is_empty(),
        "Secure cookie must never match plaintext http://"
    );
    let https_cookies = client.get_cookies(&url).unwrap();
    assert_eq!(https_cookies.len(), 1);
    assert_eq!(https_cookies[0].name, "sec");

    server.join().unwrap();
}

#[test]
fn http_cache_max_age_no_store_etag_last_modified_304_vary_disk_and_clear() {
    let tmp = TempDirGuard::new("http-v2-cache");
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let hits = Arc::new(AtomicUsize::new(0));
    let hits_srv = Arc::clone(&hits);

    let server = thread::spawn(move || {
        loop {
            let Ok((mut s, _)) = listener.accept() else {
                break;
            };
            let Some(head) = read_http_req_head(&mut s) else {
                continue;
            };
            let path = head
                .lines()
                .next()
                .unwrap_or("")
                .split_whitespace()
                .nth(1)
                .unwrap_or("/");
            if path == "/quit" {
                let _ = s.write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                );
                break;
            }
            hits_srv.fetch_add(1, Ordering::SeqCst);
            match path {
                "/maxage" => {
                    let _ = s.write_all(
                        b"HTTP/1.1 200 OK\r\nCache-Control: max-age=60\r\nContent-Length: 5\r\nConnection: close\r\n\r\nfresh",
                    );
                }
                "/nostore" => {
                    let _ = s.write_all(
                        b"HTTP/1.1 200 OK\r\nCache-Control: no-store\r\nContent-Length: 6\r\nConnection: close\r\n\r\nsecret",
                    );
                }
                "/etag" => {
                    let inm = head.lines().find_map(|l| {
                        let (k, v) = l.split_once(':')?;
                        k.eq_ignore_ascii_case("if-none-match")
                            .then(|| v.trim().to_owned())
                    });
                    if inm.as_deref() == Some("\"e1\"") {
                        let _ = s.write_all(
                            b"HTTP/1.1 304 Not Modified\r\nETag: \"e1\"\r\nX-Revalidated: true\r\nConnection: close\r\n\r\n",
                        );
                    } else {
                        let _ = s.write_all(
                            b"HTTP/1.1 200 OK\r\nCache-Control: no-cache\r\nETag: \"e1\"\r\nContent-Length: 7\r\nConnection: close\r\n\r\npayload",
                        );
                    }
                }
                "/lastmod" => {
                    let ims = head.lines().find_map(|l| {
                        let (k, v) = l.split_once(':')?;
                        k.eq_ignore_ascii_case("if-modified-since")
                            .then(|| v.trim().to_owned())
                    });
                    if ims.as_deref() == Some("Wed, 21 Oct 2015 07:28:00 GMT") {
                        let _ = s.write_all(
                            b"HTTP/1.1 304 Not Modified\r\nLast-Modified: Wed, 21 Oct 2015 07:28:00 GMT\r\nX-LM-304: yes\r\nConnection: close\r\n\r\n",
                        );
                    } else {
                        let _ = s.write_all(
                            b"HTTP/1.1 200 OK\r\nCache-Control: no-cache\r\nLast-Modified: Wed, 21 Oct 2015 07:28:00 GMT\r\nContent-Length: 6\r\nConnection: close\r\n\r\nlmbody",
                        );
                    }
                }
                "/vary" => {
                    let lang = head
                        .lines()
                        .find_map(|l| {
                            let (k, v) = l.split_once(':')?;
                            k.eq_ignore_ascii_case("accept-language")
                                .then(|| v.trim().to_owned())
                        })
                        .unwrap_or_else(|| "default".into());
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nCache-Control: max-age=60\r\nVary: Accept-Language\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        lang.len(),
                        lang
                    );
                    let _ = s.write_all(resp.as_bytes());
                }
                "/vary-star" => {
                    let _ = s.write_all(
                        b"HTTP/1.1 200 OK\r\nCache-Control: max-age=60\r\nVary: *\r\nContent-Length: 4\r\nConnection: close\r\n\r\nstar",
                    );
                }
                _ => {
                    let _ = s.write_all(
                        b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                    );
                }
            }
        }
    });

    let cache_cfg = HttpCacheConfig {
        policy: HttpCachePolicy::UseProtocol,
        memory_capacity_bytes: 1024 * 1024,
        disk_capacity_bytes: 1024 * 1024,
        disk_path: Some(tmp.path().to_string_lossy().into_owned()),
    };
    let client = HttpClient::with_config(HttpClientConfig {
        ssrf_policy: SsrfPolicy::AllowLoopback,
        cache_config: Some(cache_cfg.clone()),
        ..HttpClientConfig::default()
    });

    // 1. max-age=60 hits network once, serves 2nd from cache.
    let r1 = client
        .send(&HttpRequest::get(format!("http://{addr}/maxage")))
        .unwrap();
    assert_eq!(r1.body, b"fresh");
    assert!(!r1.metrics.as_ref().unwrap().from_cache);
    let r2 = client
        .send(&HttpRequest::get(format!("http://{addr}/maxage")))
        .unwrap();
    assert_eq!(r2.body, b"fresh");
    assert!(r2.metrics.as_ref().unwrap().from_cache);
    assert_eq!(hits.load(Ordering::SeqCst), 1);

    // 2. Disk cache survives fresh HttpClient instance on same disk_path.
    let client2 = HttpClient::with_config(HttpClientConfig {
        ssrf_policy: SsrfPolicy::AllowLoopback,
        cache_config: Some(cache_cfg),
        ..HttpClientConfig::default()
    });
    let r_disk = client2
        .send(&HttpRequest::get(format!("http://{addr}/maxage")))
        .unwrap();
    assert_eq!(r_disk.body, b"fresh");
    assert!(r_disk.metrics.as_ref().unwrap().from_cache);
    assert_eq!(hits.load(Ordering::SeqCst), 1);

    // 3. clear_cache purges both memory and disk.
    client.clear_cache();
    let r_after_clear = client
        .send(&HttpRequest::get(format!("http://{addr}/maxage")))
        .unwrap();
    assert!(!r_after_clear.metrics.as_ref().unwrap().from_cache);
    assert_eq!(hits.load(Ordering::SeqCst), 2);

    // 4. no-store never caches.
    let _ = client
        .send(&HttpRequest::get(format!("http://{addr}/nostore")))
        .unwrap();
    let _ = client
        .send(&HttpRequest::get(format!("http://{addr}/nostore")))
        .unwrap();
    assert_eq!(hits.load(Ordering::SeqCst), 4);

    // 5. ETag + If-None-Match -> 304 Not Modified revalidation.
    let e1 = client
        .send(&HttpRequest::get(format!("http://{addr}/etag")))
        .unwrap();
    assert_eq!(e1.body, b"payload");
    let e2 = client
        .send(&HttpRequest::get(format!("http://{addr}/etag")))
        .unwrap();
    assert_eq!(e2.status, 200);
    assert_eq!(e2.body, b"payload");
    assert!(e2.metrics.as_ref().unwrap().from_cache);
    assert_eq!(e2.header("x-revalidated"), Some("true"));

    // 6. Last-Modified + If-Modified-Since -> 304 Not Modified revalidation.
    let lm1 = client
        .send(&HttpRequest::get(format!("http://{addr}/lastmod")))
        .unwrap();
    assert_eq!(lm1.body, b"lmbody");
    let lm2 = client
        .send(&HttpRequest::get(format!("http://{addr}/lastmod")))
        .unwrap();
    assert_eq!(lm2.status, 200);
    assert_eq!(lm2.body, b"lmbody");
    assert!(lm2.metrics.as_ref().unwrap().from_cache);
    assert_eq!(lm2.header("x-lm-304"), Some("yes"));

    // 7. Vary: Accept-Language isolates variants.
    let mut req_en = HttpRequest::get(format!("http://{addr}/vary"));
    req_en.headers.push(HttpHeader {
        name: "Accept-Language".into(),
        value: "en-US".into(),
    });
    let mut req_de = HttpRequest::get(format!("http://{addr}/vary"));
    req_de.headers.push(HttpHeader {
        name: "Accept-Language".into(),
        value: "de-DE".into(),
    });
    assert_eq!(client.send(&req_en).unwrap().body, b"en-US");
    assert_eq!(client.send(&req_de).unwrap().body, b"de-DE");
    let hits_before_vary_cache = hits.load(Ordering::SeqCst);
    let en_cached = client.send(&req_en).unwrap();
    let de_cached = client.send(&req_de).unwrap();
    assert_eq!(en_cached.body, b"en-US");
    assert_eq!(de_cached.body, b"de-DE");
    assert!(en_cached.metrics.as_ref().unwrap().from_cache);
    assert!(de_cached.metrics.as_ref().unwrap().from_cache);
    assert_eq!(hits.load(Ordering::SeqCst), hits_before_vary_cache);

    // 8. Vary: * is uncacheable per RFC 9111 §4.1.
    let hits_before_star = hits.load(Ordering::SeqCst);
    let _ = client
        .send(&HttpRequest::get(format!("http://{addr}/vary-star")))
        .unwrap();
    let _ = client
        .send(&HttpRequest::get(format!("http://{addr}/vary-star")))
        .unwrap();
    assert_eq!(hits.load(Ordering::SeqCst), hits_before_star + 2);

    let _ = client.send(&HttpRequest::get(format!("http://{addr}/quit")));
    server.join().unwrap();
}

#[test]
fn cookie_jar_domain_path_max_age_delete_cross_origin_redirect_and_w3c_traceparent() {
    let origin_a = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr_a = origin_a.local_addr().unwrap();
    let origin_b = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr_b = origin_b.local_addr().unwrap();

    let srv_b = thread::spawn(move || {
        let (mut s, _) = origin_b.accept().unwrap();
        let head = read_http_req_head(&mut s).unwrap();
        assert!(
            !head.to_ascii_lowercase().contains("\ncookie:"),
            "cross-origin redirect leaked Cookie header to origin B:\n{head}"
        );
        let _ =
            s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\nConnection: close\r\n\r\nland");
    });

    let srv_a = thread::spawn(move || {
        let mut seen_traceparent = None;
        for step in 0..5 {
            let (mut s, _) = origin_a.accept().unwrap();
            let head = read_http_req_head(&mut s).unwrap();
            if step == 0 {
                seen_traceparent = head.lines().find_map(|l| {
                    let (k, v) = l.split_once(':')?;
                    k.eq_ignore_ascii_case("traceparent")
                        .then(|| v.trim().to_owned())
                });
                let _ = s.write_all(
                    b"HTTP/1.1 200 OK\r\nSet-Cookie: sid=alpha; Path=/app; Max-Age=3600\r\nContent-Length: 2\r\nConnection: close\r\n\r\ns1",
                );
            } else if step == 1 {
                assert!(
                    head.contains("Cookie: sid=alpha"),
                    "expected cookie on /app/page: {head}"
                );
                let _ = s.write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\ns2",
                );
            } else if step == 2 {
                assert!(
                    !head.contains("sid=alpha"),
                    "cookie must NOT match /other: {head}"
                );
                let _ = s.write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\ns3",
                );
            } else if step == 3 {
                let resp = format!(
                    "HTTP/1.1 302 Found\r\nLocation: http://{addr_b}/target\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                );
                let _ = s.write_all(resp.as_bytes());
            } else {
                let _ = s.write_all(
                    b"HTTP/1.1 200 OK\r\nSet-Cookie: sid=; Path=/app; Max-Age=0\r\nContent-Length: 3\r\nConnection: close\r\n\r\ndel",
                );
            }
        }
        seen_traceparent
    });

    let mut engine = DirectHttpEngine::new();
    let mut cfg = default_session_config();
    cfg.ssrf_policy = nativeview_http::HttpSsrfPolicy::AllowLoopback;
    cfg.cookies = HttpCookieConfig {
        mode: HttpCookieMode::Ephemeral,
        storage_path: None,
    };
    cfg.trace_propagation = HttpTracePropagation::W3cTraceContext;
    let sess = engine.create_session(cfg).unwrap();
    assert_ne!(sess, 0);

    let send_sync = |eng: &mut DirectHttpEngine, req: HttpRequest| {
        let (tx, rx) = std::sync::mpsc::channel();
        eng.send_with_session(1, sess, req, move |r| {
            let _ = tx.send(r);
        });
        rx.recv_timeout(Duration::from_secs(5)).unwrap().unwrap()
    };

    assert_eq!(
        send_sync(&mut engine, HttpRequest::get(format!("http://{addr_a}/app/login"))).body,
        b"s1"
    );
    assert_eq!(
        send_sync(&mut engine, HttpRequest::get(format!("http://{addr_a}/app/page"))).body,
        b"s2"
    );
    assert_eq!(
        send_sync(&mut engine, HttpRequest::get(format!("http://{addr_a}/other"))).body,
        b"s3"
    );
    assert_eq!(
        send_sync(&mut engine, HttpRequest::get(format!("http://{addr_a}/app/redir"))).body,
        b"land"
    );
    assert_eq!(
        send_sync(&mut engine, HttpRequest::get(format!("http://{addr_a}/app/logout"))).body,
        b"del"
    );

    assert!(
        engine
            .get_cookies(sess, &format!("http://{addr_a}/app/page"))
            .unwrap()
            .is_empty()
    );

    // Domain suffix matching: `.example.test` matches `sub.example.test` and `example.test`,
    // never `evil-example.test`, and cannot be set for a foreign host.
    engine
        .set_cookie(
            sess,
            "https://api.example.test/v1",
            HttpCookie {
                name: "dom".into(),
                value: "ok".into(),
                domain: Some(".example.test".into()),
                path: Some("/".into()),
                expires_unix_ms: None,
                max_age_secs: Some(60),
                secure: false,
                http_only: true,
                same_site: HttpCookieSameSite::Strict,
            },
        )
        .unwrap();
    assert_eq!(
        engine
            .get_cookies(sess, "https://sub.example.test/any")
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        engine
            .get_cookies(sess, "https://example.test/any")
            .unwrap()
            .len(),
        1
    );
    assert!(
        engine
            .get_cookies(sess, "https://evil-example.test/any")
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        engine.set_cookie(
            sess,
            "https://attacker.test/",
            HttpCookie {
                name: "spoof".into(),
                value: "bad".into(),
                domain: Some("example.test".into()),
                path: Some("/".into()),
                expires_unix_ms: None,
                max_age_secs: Some(60),
                secure: false,
                http_only: false,
                same_site: HttpCookieSameSite::Lax,
            }
        ),
        Err(NvModStatus::InvalidArg)
    );

    engine.clear_cookies(sess).unwrap();
    assert!(
        engine
            .get_cookies(sess, "https://sub.example.test/any")
            .unwrap()
            .is_empty()
    );

    engine.close_session(sess).unwrap();
    assert_eq!(engine.close_session(sess), Err(NvModStatus::NotFound));

    srv_b.join().unwrap();
    let tp = srv_a.join().unwrap().expect("W3C traceparent injected");
    assert!(
        tp.starts_with("00-") && tp.ends_with("-01") && tp.len() == 55,
        "invalid traceparent: {tp}"
    );
}

#[test]
fn ssrf_is_preserved_across_redirects_with_pooling_enabled() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let server = thread::spawn(move || {
        if let Ok((mut s, _)) = listener.accept() {
            let _ = read_http_req_head(&mut s);
            let _ = s.write_all(
                b"HTTP/1.1 302 Found\r\nLocation: http://169.254.169.254/latest/meta-data/\r\nContent-Length: 0\r\nConnection: keep-alive\r\n\r\n",
            );
        }
    });

    let client = HttpClient::with_ssrf_policy(SsrfPolicy::AllowLoopback);
    let err = client
        .send(&HttpRequest::get(format!("http://{addr}/redir-meta")))
        .unwrap_err();
    assert!(
        matches!(err, HttpError::SsrfBlocked { .. }),
        "expected SsrfBlocked on redirect to cloud metadata, got {err:?}"
    );
    server.join().unwrap();
}

#[cfg(feature = "devtools")]
#[test]
fn devtools_wrapper_captures_transaction_metrics() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let server = thread::spawn(move || {
        let (mut s, _) = listener.accept().unwrap();
        let _ = read_http_req_head(&mut s);
        let _ =
            s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\nConnection: close\r\n\r\nhello");
    });

    let rec = Arc::new(nativeview_http::HttpDevToolsRecorder::new());
    let client = nativeview_http::DevToolsHttpClient::new(
        HttpClient::with_ssrf_policy(SsrfPolicy::AllowLoopback),
        Arc::clone(&rec),
    );
    let resp = client
        .send(&HttpRequest::get(format!("http://{addr}/metrics")))
        .unwrap();
    assert_eq!(resp.body, b"hello");

    let entries = rec.entries();
    assert_eq!(entries.len(), 1);
    let m = entries[0]
        .metrics
        .as_ref()
        .expect("DevTools trace entry must record HttpTransactionMetrics");
    assert_eq!(m.response_decoded_bytes, 5);
    assert_eq!(m.remote_ip.as_deref(), Some("127.0.0.1"));
    server.join().unwrap();
}
