//! Requests through HTTP and SOCKS5 proxies, against a local server that plays both the proxy and
//! the origin behind it.
#![cfg(test)]

#![cfg(not(target_arch = "wasm32"))]
#![allow(clippy::unwrap_used)]

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc::{Receiver, channel};
use std::thread;
use std::time::{Duration, Instant};

use nativeview_http::{
    HttpClient, HttpClientConfig, HttpError, HttpHeader, HttpProxyConfig, HttpRequest, SsrfPolicy,
};

mod support;
use support::read_http_req_head;

const OK: &[u8] = b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok";

/// Runs `session` for each connection; what it reports arrives on the receiver.
fn proxy(
    session: impl Fn(&mut TcpStream, &dyn Fn(String)) + Send + 'static,
) -> (String, Receiver<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    let (tx, rx) = channel();
    thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            session(&mut stream, &|line| tx.send(line).unwrap());
        }
    });
    (addr, rx)
}

fn manual(url: String, user: Option<&str>, bypass: &[&str]) -> HttpProxyConfig {
    HttpProxyConfig::Manual {
        url,
        username: user.map(str::to_owned),
        password: user.map(|_| "secret".to_owned()),
        bypass_hosts: bypass.iter().map(|h| (*h).to_owned()).collect(),
    }
}

fn client(proxy: HttpProxyConfig) -> HttpClient {
    client_that_waits(Duration::from_secs(30), proxy)
}

fn client_that_waits(connect_timeout: Duration, proxy: HttpProxyConfig) -> HttpClient {
    HttpClient::with_config(HttpClientConfig {
        ssrf_policy: SsrfPolicy::AllowAll,
        connect_timeout,
        proxy,
        ..HttpClientConfig::default()
    })
}

#[test]
fn plain_http_is_forwarded_with_credentials_and_reuses_the_connection() {
    let (addr, seen) = proxy(|s, report| {
        report("connection".into());
        while let Some(head) = read_http_req_head(s) {
            report(head);
            s.write_all(OK).unwrap();
        }
    });
    let client = client(manual(format!("http://{addr}"), Some("user"), &[]));
    for path in ["one?q=1", "two"] {
        let resp = client
            .send(&HttpRequest::get(format!(
                "http://api.example.test:8080/{path}"
            )))
            .unwrap();
        assert_eq!(resp.body, b"ok");
        assert!(resp.metrics.unwrap().proxy_used);
    }
    assert_eq!(seen.recv().unwrap(), "connection");
    for path in ["one?q=1", "two"] {
        let head = seen.recv().unwrap();
        assert!(
            head.starts_with(&format!(
                "GET http://api.example.test:8080/{path} HTTP/1.1\r\nHost: api.example.test:8080\r\n"
            )),
            "{head}"
        );
        assert!(head.contains("Proxy-Authorization: Basic dXNlcjpzZWNyZXQ=\r\n"));
    }
}

#[test]
fn socks5_authenticates_and_leaves_name_resolution_to_the_proxy() {
    let (addr, seen) = proxy(|s, report| {
        let mut greeting = [0; 4];
        s.read_exact(&mut greeting).unwrap();
        assert_eq!(greeting, [5, 2, 0, 2]);
        s.write_all(&[5, 2]).unwrap();
        let mut auth = [0; 13];
        s.read_exact(&mut auth).unwrap();
        assert_eq!(&auth, b"\x01\x04user\x06secret");
        s.write_all(&[1, 0]).unwrap();
        let mut request = [0; 23];
        s.read_exact(&mut request).unwrap();
        assert_eq!(&request, b"\x05\x01\x00\x03\x10api.example.test\x00\x50");
        // The bound address may be a name; its bytes must not leak into the response.
        s.write_all(b"\x05\x00\x00\x03\x03abc\x12\x34").unwrap();
        report(read_http_req_head(s).unwrap());
        s.write_all(OK).unwrap();
    });
    let resp = client(manual(format!("socks5h://{addr}"), Some("user"), &[]))
        .send(&HttpRequest::get("http://api.example.test/x"))
        .unwrap();
    assert_eq!(resp.body, b"ok");
    let head = seen.recv().unwrap();
    assert!(head.starts_with("GET /x HTTP/1.1\r\n"), "{head}");
    assert!(!head.contains("Proxy-Authorization"));
}

#[test]
fn refusals_name_the_proxy_and_silence_is_bounded_by_the_connect_timeout() {
    let (addr, _seen) = proxy(|s, _| {
        s.read_exact(&mut [0; 3]).unwrap();
        s.write_all(&[5, 0]).unwrap();
        s.read_exact(&mut [0; 23]).unwrap();
        s.write_all(&[5, 5, 0, 1, 0, 0, 0, 0, 0, 0]).unwrap();
    });
    let err = client(manual(format!("socks5://{addr}"), None, &[]))
        .send(&HttpRequest::get("http://api.example.test/"))
        .unwrap_err();
    assert!(err.to_string().contains("proxy refused"), "{err}");

    let (addr, _seen) = proxy(|_, _| thread::sleep(Duration::from_secs(60)));
    let started = Instant::now();
    let silent = manual(format!("socks5://{addr}"), None, &[]);
    let err = client_that_waits(Duration::from_millis(500), silent)
        .open_response_stream(&HttpRequest::get("http://api.example.test/"))
        .err()
        .unwrap();
    assert!(matches!(err, HttpError::Timeout(_)), "{err:?}");
    assert!(started.elapsed() < Duration::from_secs(20));
}

#[test]
fn bypassed_and_loopback_targets_do_not_touch_the_proxy() {
    let (origin, _seen) = proxy(|s, _| {
        assert!(read_http_req_head(s).unwrap().starts_with("GET /direct "));
        s.write_all(OK).unwrap();
    });
    let resp = client(manual("http://127.0.0.1:9".into(), None, &[]))
        .send(&HttpRequest::get(format!("http://{origin}/direct")))
        .unwrap();
    assert!(!resp.metrics.unwrap().proxy_used);

    // The name does not exist, so a direct attempt fails to resolve instead of being proxied.
    let err = client(manual(
        "http://127.0.0.1:9".into(),
        None,
        &["example.invalid"],
    ))
    .send(&HttpRequest::get("http://a.example.invalid/"))
    .unwrap_err();
    assert!(err.to_string().contains("DNS"), "{err}");
}

#[test]
fn address_policies_are_not_bypassed_through_a_proxy() {
    let (addr, seen) = proxy(|_, report| report("connection".into()));
    let client = HttpClient::with_config(HttpClientConfig {
        ssrf_policy: SsrfPolicy::BlockNonGlobal,
        proxy: manual(format!("http://{addr}"), None, &[]),
        ..HttpClientConfig::default()
    });
    let result = client.send(&HttpRequest::get("http://metadata.internal.test/"));
    assert!(
        matches!(result, Err(HttpError::InvalidRequest(_))),
        "{result:?}"
    );
    assert!(seen.try_recv().is_err());
}

#[cfg(feature = "https")]
#[test]
fn https_is_tunnelled_and_verified_against_the_target() {
    use rustls::pki_types::PrivateKeyDer;
    use std::sync::Arc;

    let cert = rcgen::generate_simple_self_signed(vec!["api.example.test".to_owned()]).unwrap();
    let cert_der = cert.cert.der().clone();
    let key = PrivateKeyDer::Pkcs8(cert.signing_key.serialize_der().into());
    let server_cfg = Arc::new(
        rustls::ServerConfig::builder_with_provider(Arc::new(
            rustls::crypto::aws_lc_rs::default_provider(),
        ))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![cert_der.clone()], key)
        .unwrap(),
    );
    let (addr, seen) = proxy(move |s, report| {
        let connect = read_http_req_head(s).unwrap();
        let refuse = connect.contains("denied.example.test");
        report(connect);
        if refuse {
            s.write_all(b"HTTP/1.1 407 Proxy Authentication Required\r\nContent-Length: 0\r\n\r\n")
                .unwrap();
            return;
        }
        // Only an entirely empty line ends the head.
        s.write_all(b"HTTP/1.1 200 Connection established\r\n  \r\nVia: test\r\n\r\n")
            .unwrap();
        let conn = rustls::ServerConnection::new(Arc::clone(&server_cfg)).unwrap();
        let mut tls = rustls::StreamOwned::new(conn, s);
        report(read_http_req_head(&mut tls).unwrap());
        tls.write_all(OK).unwrap();
        tls.flush().unwrap();
    });
    let mut roots = rustls::RootCertStore::empty();
    roots.add(cert_der).unwrap();
    let client = HttpClient::with_config(HttpClientConfig {
        ssrf_policy: SsrfPolicy::AllowAll,
        proxy: manual(format!("http://{addr}"), Some("user"), &[]),
        tls_config: Some(nativeview_http::tls_config_with_roots(roots).unwrap()),
        ..HttpClientConfig::default()
    });
    let resp = client
        .send(&HttpRequest::get("https://api.example.test/secret"))
        .unwrap();
    assert_eq!(resp.body, b"ok");
    let connect = seen.recv().unwrap();
    assert!(
        connect
            .starts_with("CONNECT api.example.test:443 HTTP/1.1\r\nHost: api.example.test:443\r\n"),
        "{connect}"
    );
    assert!(connect.contains("Proxy-Authorization: Basic "));
    // The proxy's credentials never reach the target.
    let inner = seen.recv().unwrap();
    assert!(inner.starts_with("GET /secret HTTP/1.1\r\n"), "{inner}");
    assert!(!inner.contains("Proxy-Authorization"));

    let err = client
        .send(&HttpRequest::get("https://denied.example.test/"))
        .unwrap_err();
    assert!(err.to_string().contains("HTTP 407"), "{err}");
}

#[test]
fn only_a_forwarding_proxy_sees_the_callers_proxy_credentials() {
    let (addr, seen) = proxy(|s, report| {
        report(read_http_req_head(s).unwrap());
        s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
            .unwrap();
    });
    let request = |url: String| {
        let mut req = HttpRequest::get(url);
        req.headers.push(HttpHeader {
            name: "Proxy-Authorization".into(),
            value: "Basic own".into(),
        });
        req
    };
    let sent = |proxy: HttpProxyConfig, url: &str| {
        client(proxy).send(&request(url.to_owned())).unwrap();
        let head = seen.recv().unwrap();
        head.matches("Proxy-Authorization: ").count() + 10 * head.matches("Basic own").count()
    };
    let origin = format!("http://{addr}/");
    let target = "http://api.example.test/";
    let via = |user| manual(format!("http://{addr}"), user, &[]);
    assert_eq!(sent(HttpProxyConfig::Direct, &origin), 0, "origin server");
    assert_eq!(sent(via(None), target), 11, "the caller's own");
    assert_eq!(sent(via(Some("user")), target), 1, "the configured ones");
}
