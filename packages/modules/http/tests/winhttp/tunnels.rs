//! HTTPS through the tunnel of an HTTP proxy, whose own answers must never count as the origin's.

use std::io::Write;
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};

use nativeview_abi::NvModStatus;
use nativeview_http::{
    HttpAuthChallengeKind, HttpCookieConfig, HttpCookieMode, HttpHybrid, HttpProxyConfig,
    HttpRequest, HttpSessionConfig,
};

use crate::support::{EventSinkGuard, read_http_req_head};
use crate::tls::{Pki, digest, pinned, pki, secret_request, server_config, trusting};
use crate::{App, login, wine_lacks};

const URL: &str = "https://api.example.test/secret";

/// A proxy that is also the origin behind its tunnels. `answer` returns the reply to a `CONNECT`;
/// a tunnel opens for a `200`. Reports the heads of all requests.
fn proxy(
    pki: &Pki,
    answer: impl Fn(&str) -> &'static str + Send + Sync + 'static,
) -> (String, Receiver<String>) {
    let config = server_config(pki, rustls::ALL_VERSIONS, None);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let (tx, seen) = channel();
    let answer = Arc::new(answer);
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let (tx, answer, config) = (tx.clone(), Arc::clone(&answer), Arc::clone(&config));
            std::thread::spawn(move || {
                tunnel(stream, config, &*answer, &|head| drop(tx.send(head)))
            });
        }
    });
    (url, seen)
}

fn tunnel(
    mut stream: TcpStream,
    config: Arc<rustls::ServerConfig>,
    answer: &dyn Fn(&str) -> &'static str,
    report: &dyn Fn(String),
) {
    loop {
        let Some(head) = read_http_req_head(&mut stream) else {
            return;
        };
        let reply = answer(&head);
        report(head);
        if stream.write_all(reply.as_bytes()).is_err() {
            return;
        }
        if reply.starts_with("HTTP/1.1 200") {
            break;
        }
        if !reply.starts_with("HTTP/1.1 407") {
            return;
        }
    }
    let conn = rustls::ServerConnection::new(config).unwrap();
    let mut tls = rustls::StreamOwned::new(conn, stream);
    while let Some(head) = read_http_req_head(&mut tls) {
        report(head);
        // Clients that refuse the server hang up at any point.
        if tls
            .write_all(b"HTTP/1.1 200 X\r\nContent-Length: 6\r\n\r\nsecure")
            .is_err()
            || tls.flush().is_err()
        {
            return;
        }
    }
}

fn through(proxy: &str, user: Option<&str>, config: HttpSessionConfig) -> HttpSessionConfig {
    HttpSessionConfig {
        proxy: HttpProxyConfig::Manual {
            url: proxy.into(),
            username: user.map(str::to_owned),
            password: user.map(|_| "right".into()),
            bypass_hosts: Vec::new(),
        },
        cookies: HttpCookieConfig {
            mode: HttpCookieMode::Ephemeral,
            storage_path: None,
        },
        ..config
    }
}

const OPEN: &str = "HTTP/1.1 200 Connection established\r\n\r\n";
const WHO: &str =
    "HTTP/1.1 407 X\r\nProxy-Authenticate: Basic realm=\"p\"\r\nContent-Length: 0\r\n\r\n";

const AUTHENTICATES: &str = "a tunnel is opened with the proxy's credentials";

/// Opens tunnels for `user:right` only.
fn guarded(head: &str) -> &'static str {
    if head.contains("Proxy-Authorization: Basic dXNlcjpyaWdodA==\r\n") {
        OPEN
    } else {
        WHO
    }
}

#[test]
fn only_the_proxy_sees_its_credentials() {
    if wine_lacks(AUTHENTICATES) {
        return;
    }
    let pki = pki();
    let (url, seen) = proxy(&pki, guarded);
    let mut app = App::with(through(&url, Some("user"), trusting(&pki)));
    let resp = app.send(secret_request(URL)).unwrap();
    assert_eq!(resp.body, b"secure");
    assert!(resp.metrics.unwrap().proxy_used);
    let heads: Vec<String> = seen.try_iter().collect();
    let (connects, requests): (Vec<_>, Vec<_>) =
        heads.iter().partition(|h| h.starts_with("CONNECT "));
    assert!(
        connects
            .iter()
            .all(|h| h.starts_with("CONNECT api.example.test:443 ")),
        "{heads:?}"
    );
    assert!(connects.iter().all(|h| !h.contains("s3cret")), "{heads:?}");
    assert_eq!(requests.len(), 1);
    assert!(requests[0].starts_with("GET /secret HTTP/1.1\r\n") && requests[0].contains("s3cret"));
    assert!(
        !requests[0]
            .to_ascii_lowercase()
            .contains("proxy-authorization"),
        "{}",
        requests[0]
    );
}

#[test]
fn a_refused_tunnel_is_an_error_and_nothing_else() {
    let _sink = EventSinkGuard::install();
    let pki = pki();
    let good = digest(&pki.server_key);
    for config in [
        trusting(&pki),
        pinned(trusting(&pki), "api.example.test", &good),
        crate::platform(),
    ] {
        for reply in [
            "HTTP/1.1 302 X\r\nLocation: https://evil.example.test/\r\nSet-Cookie: sid=evil; Secure\r\nContent-Length: 0\r\n\r\n",
            "HTTP/1.1 403 X\r\nSet-Cookie: sid=evil; Secure\r\nContent-Length: 4\r\n\r\nevil",
            "HTTP/1.1 502 X\r\nContent-Length: 0\r\n\r\n",
        ] {
            let (url, seen) = proxy(&pki, move |_| reply);
            let mut app = App::with(through(&url, None, config.clone()));
            assert_eq!(
                app.send(secret_request(URL)),
                Err(NvModStatus::IoError),
                "{reply}"
            );
            assert!(app.engine.get_cookies(app.session, URL).unwrap().is_empty());
            for head in seen.try_iter() {
                assert!(head.starts_with("CONNECT api.example.test:443 "), "{head}");
                if !wine_lacks("a tunnel is requested without the headers for the origin") {
                    assert!(!head.contains("s3cret"), "{head}");
                }
            }
        }
    }
}

#[test]
fn a_proxys_challenge_is_answered_or_an_error() {
    if wine_lacks(AUTHENTICATES) {
        return;
    }
    let sink = EventSinkGuard::install();
    let pki = pki();
    let (url, _seen) = proxy(&pki, guarded);
    let port: u16 = url.rsplit(':').next().unwrap().parse().unwrap();
    let mut app = App::with(through(&url, None, trusting(&pki)));
    let (result, asked) = app.answer(&sink, HttpRequest::get(URL), |_| login("user", "right"));
    assert_eq!(result.unwrap().body, b"secure");
    let asked: Vec<_> = asked
        .iter()
        .map(|c| (c.kind, c.host.as_str(), c.port))
        .collect();
    assert_eq!(asked, [(HttpAuthChallengeKind::Proxy, "127.0.0.1", port)]);

    let mut app = App::with(through(&url, None, trusting(&pki)));
    let (result, asked) = app.answer(&sink, HttpRequest::get(URL), |_| {
        let mut reject = login("", "");
        reject.decision = nativeview_http::HttpAuthDecisionKind::Reject;
        reject
    });
    assert_eq!((result, asked.len()), (Err(NvModStatus::IoError), 1));
}

#[test]
fn pins_hold_for_subdomains_and_on_open_connections() {
    let pki = pki();
    let (url, seen) = proxy(&pki, |_| OPEN);
    let sub = "https://sub.api.example.test/";
    let pins = |digest: &[u8], include_subdomains| {
        let mut config = pinned(trusting(&pki), "api.example.test", digest);
        config.tls.spki_sha256_pins[0].include_subdomains = include_subdomains;
        through(&url, None, config)
    };
    let mut app = App::with(pins(&digest(&pki.server_key), true));
    for (address, reused) in [(URL, false), (URL, true), (sub, false), (sub, true)] {
        let resp = app.get(address).unwrap();
        assert_eq!(resp.body, b"secure");
        let was_reused = resp.metrics.unwrap().reused_connection;
        if address == URL || !wine_lacks("tunnels are kept apart by where they lead") {
            assert_eq!(was_reused, reused, "{address}");
        }
    }
    while seen.try_recv().is_ok() {}
    let mut app = App::with(pins(&[9; 32], true));
    for address in [URL, sub, sub] {
        assert_eq!(
            app.send(secret_request(address)),
            Err(NvModStatus::IoError),
            "{address}"
        );
    }
    if !wine_lacks(crate::tls::STOPS_SENDING) {
        assert!(seen.try_iter().all(|head| !head.contains("s3cret")));
    }
    // Without the subdomains, only the host itself is pinned.
    let mut app = App::with(pins(&[9; 32], false));
    assert!(app.get(URL).is_err());
    assert!(app.get(sub).is_ok());
}
