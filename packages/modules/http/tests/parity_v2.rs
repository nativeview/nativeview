//! Rules that every engine shares, found by comparing them with each other.
#![cfg(test)]
#![cfg(not(target_arch = "wasm32"))]
#![allow(clippy::unwrap_used, clippy::disallowed_methods)]

use std::io::Write;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::channel;
use std::thread;
use std::time::Duration;

use nativeview_abi::NvModStatus;
use nativeview_http::{
    CookieJar, DirectHttpEngine, HttpCachePolicy, HttpClient, HttpCookieConfig, HttpCookieMode,
    HttpHeader, HttpHybrid, HttpRequest, HttpSessionConfig, HttpSsrfPolicy, SsrfPolicy,
    default_session_config, parse_url,
};

mod support;
use support::{EventSinkGuard, serve};

const WAIT: Duration = Duration::from_secs(10);

fn engine() -> DirectHttpEngine {
    DirectHttpEngine::with_client(HttpClient::with_ssrf_policy(SsrfPolicy::AllowLoopback))
}

fn session_config() -> HttpSessionConfig {
    HttpSessionConfig {
        ssrf_policy: HttpSsrfPolicy::AllowLoopback,
        ..default_session_config()
    }
}

#[test]
fn a_beacon_takes_no_request_number_of_the_caller() {
    let (release, wait) = channel::<()>();
    let wait = std::sync::Mutex::new(wait);
    let base = serve(move |head, s| {
        if head.contains("/beacon") {
            let _ = wait.lock().unwrap().recv_timeout(WAIT);
        }
        let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
    });
    let mut engine = engine();
    let beacon = HttpRequest::post(format!("{base}/beacon"), b"x".to_vec());
    assert_eq!(engine.send_beacon(0, beacon), Ok(true));
    for id in 1..=3 {
        let (tx, rx) = channel();
        HttpHybrid::send(&mut engine, id, HttpRequest::get(&*base), move |r| {
            tx.send(r.map(|r| r.status)).unwrap();
        });
        assert_eq!(rx.recv_timeout(WAIT).unwrap(), Ok(200), "request {id}");
    }
    release.send(()).unwrap();
}

#[cfg(feature = "https")]
#[test]
fn authorities_that_are_none_are_refused() {
    let valid = rcgen::generate_simple_self_signed(vec!["ca.test".to_owned()]).unwrap();
    let valid = valid.cert.pem().into_bytes();
    let create = |pem: Vec<Vec<u8>>| {
        let mut config = session_config();
        config.tls.extra_ca_pem = pem;
        engine().create_session(config).map(drop)
    };
    assert_eq!(create(vec![valid.clone()]), Ok(()));
    for bad in [&b""[..], b"not a certificate", b"\xff\xfe"] {
        for list in [vec![bad.to_vec()], vec![valid.clone(), bad.to_vec()]] {
            assert_eq!(create(list), Err(NvModStatus::InvalidArg));
        }
    }
}

#[test]
fn streams_are_served_from_the_cache_when_that_is_asked_for() {
    let sink = EventSinkGuard::install();
    let hits = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&hits);
    let base = serve(move |_, s| {
        count.fetch_add(1, Ordering::SeqCst);
        let _ = s.write_all(
            b"HTTP/1.1 200 OK\r\nCache-Control: max-age=60\r\nX-Kept: yes\r\nContent-Length: 6\r\nConnection: close\r\n\r\nstored",
        );
    });
    let mut config = session_config();
    config.cache.policy = HttpCachePolicy::UseProtocol;
    config.cache.memory_capacity_bytes = 1 << 20;
    let mut engine = engine();
    let session = engine.create_session(config).unwrap();
    let mut only_cache = HttpRequest::get(&*base);
    only_cache.cache_policy_override = Some(HttpCachePolicy::ReturnCacheDontLoad);

    let missed = engine
        .open_stream(session, only_cache.clone(), 100)
        .unwrap();
    assert_eq!(
        sink.capture.wait_closed(missed, WAIT),
        Some(NvModStatus::Unsupported)
    );
    assert_eq!(hits.load(Ordering::SeqCst), 0);

    let (tx, rx) = channel();
    engine.send_with_session(1, session, HttpRequest::get(&*base), move |r| {
        tx.send(r.map(|r| r.status)).unwrap();
    });
    assert_eq!(rx.recv_timeout(WAIT).unwrap(), Ok(200));
    // Credits hold back a stored body like any other.
    let kept = engine.open_stream(session, only_cache, 4).unwrap();
    assert!(sink.capture.wait_for(WAIT, |c| c.body_of(kept).len() == 4));
    engine.grant_read_credits(kept, 2).unwrap();
    assert_eq!(sink.capture.wait_closed(kept, WAIT), Some(NvModStatus::Ok));
    assert_eq!(sink.capture.body_of(kept), b"stored");
    assert_eq!(hits.load(Ordering::SeqCst), 1);
    let closed = sink.capture.closed.lock().unwrap();
    let metrics = closed
        .iter()
        .find(|(id, ..)| *id == kept)
        .unwrap()
        .2
        .clone();
    assert!(metrics.unwrap().from_cache);
    let heads = sink.capture.heads.lock().unwrap();
    let head = &heads.iter().find(|(id, _)| *id == kept).unwrap().1;
    assert_eq!(head.status, 200);
    assert!(head.headers.iter().any(|h| h.name == "X-Kept"));
}

#[test]
fn a_consumer_that_pauses_does_not_run_into_the_read_timeout() {
    let sink = EventSinkGuard::install();
    let base = serve(|_, s| {
        let _ =
            s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 8\r\nConnection: close\r\n\r\ndata");
        thread::sleep(Duration::from_millis(900));
        let _ = s.write_all(b"more");
    });
    let mut engine = engine();
    let mut req = HttpRequest::get(&*base);
    req.read_timeout_ms = 200;
    // All four bytes are paid for and nothing is asked for while the server is silent.
    let paused = engine.open_stream(0, req.clone(), 4).unwrap();
    // This one waits for more, so the limit applies.
    let waiting = engine.open_stream(0, req, 100).unwrap();
    assert_eq!(
        sink.capture.wait_closed(waiting, WAIT),
        Some(NvModStatus::IoError)
    );
    thread::sleep(Duration::from_millis(800));
    engine.grant_read_credits(paused, 4).unwrap();
    assert_eq!(
        sink.capture.wait_closed(paused, WAIT),
        Some(NvModStatus::Ok)
    );
    assert_eq!(sink.capture.body_of(paused), b"datamore");
}

#[test]
fn the_cookie_jar_is_bounded_and_keeps_name_prefixes_honest() {
    let jar = CookieJar::new(&HttpCookieConfig {
        mode: HttpCookieMode::Ephemeral,
        storage_path: None,
    });
    let set = |url: &str, value: String| {
        let header = HttpHeader {
            name: "Set-Cookie".into(),
            value,
        };
        jar.store_response_headers(&parse_url(url, 8192).unwrap(), &[header]);
    };
    let names = |url: &str| -> Vec<String> {
        let cookies = jar.get_cookies(&parse_url(url, 8192).unwrap());
        cookies.into_iter().map(|c| c.name).collect()
    };
    set("https://a.example.com/", "keep=1; Secure".into());
    for i in 0..300 {
        set("http://a.example.com/", format!("c{i}=1"));
    }
    let kept = names("https://a.example.com/");
    assert_eq!(kept.len(), 180);
    assert!(kept.contains(&"keep".to_owned()), "http cannot push it out");
    assert!(kept.contains(&"c299".to_owned()) && !kept.contains(&"c0".to_owned()));

    set(
        "https://b.example.com/",
        format!("big={}", "x".repeat(4096)),
    );
    for refused in [
        "__Secure-a=1",
        "__secure-a=1",
        "__Host-a=1; Path=/",
        "__Host-a=1; Secure; Path=/x",
        "__Host-a=1; Secure; Path=/; Domain=b.example.com",
    ] {
        set("https://b.example.com/", refused.into());
        assert_eq!(names("https://b.example.com/x"), [""; 0], "{refused}");
    }
    set(
        "https://b.example.com/",
        "__Host-a=1; Secure; Path=/".into(),
    );
    set("https://b.example.com/", "__Secure-b=1; Secure".into());
    assert_eq!(names("https://b.example.com/"), ["__Host-a", "__Secure-b"]);
}
