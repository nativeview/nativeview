//! End-to-end challenges on the embedded HTTP/1.1 transport.
#![cfg(test)]
#![cfg(not(target_arch = "wasm32"))]
#[path = "../support/mod.rs"]
mod support;

use nativeview_http::{
    AuthResponse, HttpAuthChallengeKind, HttpClient, HttpClientConfig, HttpError, HttpProxyConfig,
    HttpRequest, SsrfPolicy,
};
use std::io::Write;
use std::sync::{Arc, Mutex};
use support::serve;

const CHALLENGE: &[u8] = b"HTTP/1.1 401 Unauthorized\r\nWWW-Authenticate: Basic realm=\"a,b\"\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
const PROXY: &[u8] = b"HTTP/1.1 407 Proxy Authentication Required\r\nProxy-Authenticate: Basic realm=\"edge\"\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
const OK: &[u8] = b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";

fn login() -> AuthResponse {
    AuthResponse::Basic {
        username: "u".into(),
        password: "p".into(),
    }
}

#[test]
fn retries_are_bounded_and_only_for_supported_challenges() {
    let url = serve(|_, s| s.write_all(CHALLENGE).unwrap());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let record = seen.clone();
    let client =
        HttpClient::with_ssrf_policy(SsrfPolicy::AllowLoopback).with_auth_handler(move |c| {
            assert_eq!(c.kind, HttpAuthChallengeKind::Basic);
            assert_eq!(c.realm.as_deref(), Some("a,b"));
            record.lock().unwrap().push(c.previous_failure_count);
            login()
        });
    assert_eq!(client.send(&HttpRequest::get(url)).unwrap().status, 401);
    assert_eq!(*seen.lock().unwrap(), [0, 1, 2, 3, 4]);
    let fake_proxy = serve(|_, s| s.write_all(PROXY).unwrap());
    assert_eq!(
        client.send(&HttpRequest::get(fake_proxy)).unwrap().status,
        407
    );
    assert_eq!(seen.lock().unwrap().len(), 5);
}

#[test]
fn streaming_challenge_and_explicit_cancel() {
    let url = serve(|head, s| {
        s.write_all(if head.contains("\r\nAuthorization: Basic dTpw\r\n") {
            OK
        } else {
            CHALLENGE
        })
        .unwrap()
    });
    let req = HttpRequest::get(url);
    let client = HttpClient::with_ssrf_policy(SsrfPolicy::AllowLoopback);
    assert_eq!(client.send(&req).unwrap().status, 401);
    let cancel = client.clone().with_auth_handler(|_| AuthResponse::Cancel);
    assert!(matches!(cancel.send(&req), Err(HttpError::Cancelled)));
    let auth = client.with_auth_handler(|_| login());
    assert_eq!(auth.open_response_stream(&req).unwrap().head().status, 200);
}

#[test]
fn forwarding_proxy_and_origin_challenges_have_separate_addresses_and_headers() {
    let proxy = serve(|head, s| {
        let response = if !head.contains("\r\nProxy-Authorization: Basic dTpw\r\n") {
            PROXY
        } else if !head.contains("\r\nAuthorization: Basic dTpw\r\n") {
            CHALLENGE
        } else {
            OK
        };
        s.write_all(response).unwrap();
    });
    let client = HttpClient::with_config(HttpClientConfig {
        ssrf_policy: SsrfPolicy::AllowAll,
        proxy: HttpProxyConfig::Manual {
            url: proxy,
            username: None,
            password: None,
            bypass_hosts: vec![],
        },
        ..Default::default()
    })
    .with_auth_handler(|challenge| {
        assert_eq!(challenge.previous_failure_count, 0);
        match challenge.kind {
            HttpAuthChallengeKind::Proxy => assert_eq!(challenge.host, "127.0.0.1"),
            HttpAuthChallengeKind::Basic => assert_eq!(challenge.host, "example.test"),
            _ => panic!("unexpected scheme"),
        }
        login()
    });
    assert_eq!(
        client
            .send(&HttpRequest::get("http://example.test/"))
            .unwrap()
            .status,
        200
    );
}

#[test]
fn webview_jar_requires_explicit_host_and_session_opt_in() {
    use nativeview_http::{
        CookieJar, DirectHttpEngine, HttpCookieConfig, HttpCookieMode, HttpHeader, HttpHybrid,
        default_session_config, parse_url,
    };
    let jar = Arc::new(CookieJar::new(&HttpCookieConfig {
        mode: HttpCookieMode::Ephemeral,
        storage_path: None,
    }));
    let mut engine = DirectHttpEngine::new()
        .with_webview_cookie_jar(jar.clone())
        .unwrap();
    let mut config = default_session_config();
    config.cookies.mode = HttpCookieMode::SharedWithWebView;
    let shared = engine.create_session(config).unwrap();
    let url = "https://example.test/";
    let parsed = parse_url(url, 4096).unwrap();
    jar.store_response_headers(
        &parsed,
        &[HttpHeader {
            name: "Set-Cookie".into(),
            value: "cart=42; Secure; Path=/".into(),
        }],
    );
    assert!(engine.get_cookies(0, url).unwrap().is_empty());
    assert_eq!(engine.get_cookies(shared, url).unwrap()[0].value, "42");
    engine.clear_cookies(shared).unwrap();
    assert!(jar.get_cookies(&parsed).is_empty());
}

#[test]
fn created_rust_session_round_trips_the_generated_challenge_event() {
    use nativeview_http::{
        AuthChallengeDecision, DirectHttpEngine, HttpAuthDecisionKind, HttpHybrid, HttpSsrfPolicy,
        default_session_config,
    };
    use std::time::Duration;
    let guard = support::EventSinkGuard::install();
    let url = serve(|req, s| {
        s.write_all(if req.contains("\r\nAuthorization: Basic dTpw\r\n") {
            OK
        } else {
            CHALLENGE
        })
        .unwrap()
    });
    let mut engine = DirectHttpEngine::new();
    let mut config = default_session_config();
    config.ssrf_policy = HttpSsrfPolicy::AllowLoopback;
    let session = engine.create_session(config).unwrap();
    let stream = engine
        .open_stream(session, HttpRequest::get(url), 1024)
        .unwrap();
    let wait = Duration::from_secs(5);
    assert!(
        guard
            .capture
            .wait_for(wait, |e| !e.challenges.lock().unwrap().is_empty())
    );
    let c = guard.capture.challenges.lock().unwrap()[0].clone();
    assert_eq!(c.session_id, session);
    let response = AuthChallengeDecision {
        decision: HttpAuthDecisionKind::UseCredential,
        username: Some("u".into()),
        password: Some("p".into()),
        client_identity: None,
    };
    engine
        .respond_auth_challenge(c.challenge_id, response.clone())
        .unwrap();
    assert!(
        engine
            .respond_auth_challenge(c.challenge_id, response)
            .is_err()
    );
    assert!(guard.capture.wait_closed(stream, wait).is_some());
    assert_eq!(guard.capture.heads.lock().unwrap()[0].1.status, 200);
}

#[test]
fn never_replay_credentials_across_redirects_or_cache_the_success_as_anonymous() {
    use nativeview_http::{HttpCacheConfig, HttpCachePolicy};
    let second = serve(|head, s| {
        let response = if head.to_lowercase().contains("\r\nauthorization:") {
            CHALLENGE
        } else {
            OK
        };
        s.write_all(response).unwrap();
    });
    let server = serve(move |head, s| {
        let logged_in = head.contains("\r\nAuthorization: Basic dTpw\r\n");
        if !logged_in {
            s.write_all(CHALLENGE).unwrap();
        } else if head.starts_with("GET /redirect ") {
            write!(s,"HTTP/1.1 302 Found\r\nLocation: {second}/\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
        } else {
            s.write_all(b"HTTP/1.1 200 OK\r\nCache-Control: max-age=100\r\nConnection: close\r\nContent-Length: 0\r\n\r\n").unwrap();
        }
    });
    let client = HttpClient::with_config(HttpClientConfig {
        ssrf_policy: SsrfPolicy::AllowLoopback,
        cache_config: Some(HttpCacheConfig {
            policy: HttpCachePolicy::UseProtocol,
            memory_capacity_bytes: 4096,
            disk_capacity_bytes: 0,
            disk_path: None,
        }),
        ..Default::default()
    });
    let auth = client.clone().with_auth_handler(|c| {
        assert_eq!(c.previous_failure_count, 0);
        login()
    });
    assert_eq!(
        auth.send(&HttpRequest::get(format!("{server}/redirect")))
            .unwrap()
            .status,
        200
    );
    let req = HttpRequest::get(server);
    assert_eq!(auth.send(&req).unwrap().status, 200);
    assert_eq!(client.send(&req).unwrap().status, 401);
}

#[cfg(feature = "https")]
#[test]
fn connect_challenge_is_answered_to_the_tunnel_endpoint() {
    let proxy = serve(|head, s| {
        assert!(head.starts_with("CONNECT example.test:443 "));
        if head.contains("\r\nProxy-Authorization: Basic dTpw\r\n") {
            s.write_all(b"HTTP/1.1 403 Forbidden\r\n\r\n").unwrap();
        } else {
            s.write_all(PROXY).unwrap();
        }
    });
    let client = HttpClient::with_config(HttpClientConfig {
        ssrf_policy: SsrfPolicy::AllowAll,
        proxy: HttpProxyConfig::Manual {
            url: proxy,
            username: None,
            password: None,
            bypass_hosts: vec![],
        },
        ..Default::default()
    })
    .with_auth_handler(|c| {
        assert_eq!(c.kind, HttpAuthChallengeKind::Proxy);
        assert_eq!(c.host, "127.0.0.1");
        login()
    });
    let err = client
        .send(&HttpRequest::get("https://example.test/"))
        .unwrap_err();
    assert!(err.to_string().contains("403"));
}
