//! Buffered requests, redirects, limits, cookies, caching, and proxies.

use std::io::Write;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

use nativeview_abi::NvModStatus;
use nativeview_http::{
    AuthChallengeDecision, HttpAuthChallengeKind, HttpAuthDecisionKind, HttpBodySource,
    HttpCacheConfig, HttpCachePolicy, HttpCookieConfig, HttpCookieMode, HttpHybrid, HttpMethod,
    HttpMultipartPart, HttpMultipartSource, HttpProtocol, HttpProxyConfig, HttpRedirectPolicy,
    HttpRequest, HttpSchemePolicy, HttpSessionConfig,
};
use nativeview_test_support::loader_common::TempDirGuard;

use crate::support::{EventSinkGuard, read_http_req_head, serve};
use crate::{
    App, CANCELS_IO, LONG, echo, header, login, platform, respond, wait_for_close, wine_lacks,
};

fn text(body: Vec<u8>) -> String {
    String::from_utf8(body).unwrap()
}

#[test]
fn requests_arrive_as_written() {
    let base = serve(echo);
    let mut app = App::with(HttpSessionConfig {
        user_agent: Some("test/1".into()),
        default_headers: vec![header("X-Default", "d")],
        ..platform()
    });
    let mut req = HttpRequest::get(format!("{base}/a%20b/../ü?q=%C3%BC&x[]=1"));
    req.custom_method = Some("PROPFIND".into());
    req.headers = vec![
        header("X-One", "1"),
        header("x-one", "2"),
        header("Host", "evil.test"),
    ];
    req.body = b"<x/>".to_vec();
    let resp = app.send(req).unwrap();
    assert_eq!((resp.status, resp.protocol), (200, HttpProtocol::Http11));
    let metrics = resp.metrics.unwrap();
    assert_eq!(metrics.remote_ip.as_deref(), Some("127.0.0.1"));
    assert!(!metrics.proxy_used && !metrics.from_cache);
    let seen = text(resp.body);
    assert!(
        seen.starts_with("PROPFIND /a%20b/../%C3%BC?q=%C3%BC&x[]=1 HTTP/1.1\r\n"),
        "{seen}"
    );
    assert!(seen.ends_with("\r\n\r\n<x/>"), "{seen}");
    let lower = seen.to_ascii_lowercase();
    for line in [
        "x-one: 1",
        "x-one: 2",
        "x-default: d",
        "user-agent: test/1",
        "content-length: 4",
    ] {
        assert_eq!(
            lower.matches(&format!("\r\n{line}\r\n")).count(),
            1,
            "{line} in {seen}"
        );
    }
    assert!(
        !lower.contains("evil.test") && !lower.contains("\r\ncookie:"),
        "{seen}"
    );
}

#[test]
fn bodies_come_from_files_and_multipart_parts() {
    let base = serve(echo);
    let mut app = App::new();
    let tmp = TempDirGuard::new("winhttp-bodies");
    let path = tmp.path().join("data").to_string_lossy().into_owned();
    let content: Vec<u8> = (0..300_000u32).map(|i| b'a' + (i % 26) as u8).collect();
    std::fs::write(&path, &content).unwrap();

    let slice = HttpBodySource::File {
        path: path.clone(),
        offset: 7,
        length: Some(200_000),
    };
    let mut req = HttpRequest::post(base.clone(), Vec::new()).with_body_source(slice);
    req.method = HttpMethod::Put;
    let seen = app.send(req).unwrap().body;
    assert!(seen.ends_with(&content[7..200_007]) && seen.starts_with(b"PUT "));

    let part = |name: &str, source| HttpMultipartPart {
        name: name.into(),
        filename: None,
        content_type: None,
        headers: Vec::new(),
        source,
    };
    let body = HttpBodySource::Multipart {
        boundary: Some("B".into()),
        parts: vec![
            part("small", HttpMultipartSource::Bytes(b"one".to_vec())),
            part(
                "file",
                HttpMultipartSource::File {
                    path,
                    offset: 0,
                    length: Some(5),
                },
            ),
        ],
    };
    let seen = text(
        app.send(HttpRequest::post(base, Vec::new()).with_body_source(body))
            .unwrap()
            .body,
    );
    assert!(
        seen.contains("multipart/form-data; boundary=B\r\n"),
        "{seen}"
    );
    assert!(
        seen.ends_with(
            "--B\r\nContent-Disposition: form-data; name=\"small\"\r\n\r\none\r\n\
         --B\r\nContent-Disposition: form-data; name=\"file\"\r\n\r\nabcde\r\n--B--\r\n"
        ),
        "{seen}"
    );
}

/// WinHTTP counts names without a dot, like `localhost`, as intranet, where it would log on by itself.
#[test]
fn the_windows_logon_is_never_offered() {
    for scheme in ["NTLM", "Negotiate"] {
        let (tx, seen) = channel();
        let base = serve(move |head, stream| {
            tx.send(head.to_ascii_lowercase()).unwrap();
            respond(
                stream,
                401,
                &format!("WWW-Authenticate: {scheme}\r\n"),
                b"no",
            );
        });
        let base = base.replace("127.0.0.1", "localhost");
        let resp = App::new().get(base).unwrap();
        assert_eq!((resp.status, resp.body.as_slice()), (401, &b"no"[..]));
        let heads: Vec<String> = seen.try_iter().collect();
        assert_eq!(heads.len(), 1, "{scheme}: {heads:?}");
        assert!(!heads[0].contains("\r\nauthorization:"), "{}", heads[0]);
    }
}

#[test]
fn connections_are_reused() {
    let connections = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&connections);
    let base = serve(move |_, stream| {
        count.fetch_add(1, Ordering::SeqCst);
        respond(stream, 200, "", b"one");
        while crate::support::read_http_req_head(stream).is_some() {
            respond(stream, 200, "", b"more");
        }
    });
    let mut app = App::new();
    let first = app.get(&base).unwrap().metrics.unwrap();
    let second = app.get(&base).unwrap().metrics.unwrap();
    assert_eq!(
        (first.reused_connection, second.reused_connection),
        (false, true)
    );
    assert_eq!(connections.load(Ordering::SeqCst), 1);
}

#[test]
fn chunked_and_compressed_bodies_are_decoded() {
    let base = serve(|head, stream| {
        assert!(
            head.to_ascii_lowercase()
                .contains("accept-encoding: br, gzip, deflate")
        );
        // "hello" in a gzip member, in two chunks.
        let gzip = [
            0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 3, 0xcb, 0x48, 0xcd, 0xc9, 0xc9, 7, 0, 0x86, 0xa6,
            0x10, 0x36, 5, 0, 0, 0,
        ];
        stream
            .write_all(
                b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nContent-Encoding: gzip\r\n\r\n",
            )
            .unwrap();
        for part in gzip.chunks(20) {
            write!(stream, "{:x}\r\n", part.len()).unwrap();
            stream.write_all(part).unwrap();
            stream.write_all(b"\r\n").unwrap();
        }
        stream.write_all(b"0\r\n\r\n").unwrap();
    });
    assert_eq!(App::new().get(base).unwrap().body, b"hello");
}

#[test]
fn a_body_cut_short_is_an_error() {
    let base = serve(|head, stream| {
        let framing: &[u8] = if head.starts_with("GET /fixed") {
            b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\nhalf"
        } else {
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n4\r\nhalf\r\n"
        };
        stream.write_all(framing).unwrap();
    });
    let mut app = App::new();
    for path in ["fixed", "chunked"] {
        if path == "chunked" && wine_lacks("a chunked body cut short trips an assertion") {
            return;
        }
        let result = app.get(format!("{base}/{path}"));
        assert!(result.is_err(), "{path}: {result:?}");
    }
}

#[test]
fn redirects_are_followed_by_the_client() {
    let other = serve(echo);
    let target = other.clone();
    let base = serve(move |head, stream| {
        let to = if head.starts_with("GET /away") || head.starts_with("POST /keep") {
            format!("Location: {target}/end\r\n")
        } else {
            "Location: /away\r\n".into()
        };
        let status = if head.starts_with("POST") { 307 } else { 302 };
        crate::read_body(head, stream);
        respond(stream, status, &to, b"ignored");
    });
    let mut app = App::new();
    let mut req = HttpRequest::get(format!("{base}/start"));
    let secrets = [
        "Authorization",
        "Cookie",
        "If-Range",
        "Range",
        "If-None-Match",
        "If-Modified-Since",
    ];
    req.headers = secrets.map(|name| header(name, "s3cret")).to_vec();
    let resp = app.send(req.clone()).unwrap();
    assert_eq!(resp.final_url, format!("{other}/end"));
    assert!(!text(resp.body).contains("s3cret"));

    req.redirect_policy_override = Some(HttpRedirectPolicy::Manual);
    let resp = app.send(req.clone()).unwrap();
    assert_eq!((resp.status, resp.header("location")), (302, Some("/away")));
    req.redirect_policy_override = Some(HttpRedirectPolicy::Follow { max_hops: 1 });
    assert_eq!(app.send(req), Err(NvModStatus::IoError));

    let mut post = HttpRequest::post(format!("{base}/keep"), b"again".to_vec());
    post.follow_redirects = true;
    let seen = text(app.send(post).unwrap().body);
    assert!(
        seen.starts_with("POST /end ") && seen.ends_with("again"),
        "{seen}"
    );
}

#[test]
fn plain_http_is_refused_unless_it_stays_on_this_machine() {
    let base = serve(echo);
    let with = |scheme_policy| {
        App::with(HttpSessionConfig {
            scheme_policy,
            ..platform()
        })
    };
    let denied = Err(NvModStatus::PermissionDenied);
    assert_eq!(with(HttpSchemePolicy::HttpsOnly).get(&base), denied);
    let mut local = with(HttpSchemePolicy::HttpsOrLoopbackHttp);
    assert_eq!(local.get(&base).unwrap().status, 200);
    assert_eq!(local.get("http://example.test/"), denied);
}

#[test]
fn time_limits_apply_to_every_phase() {
    if wine_lacks(CANCELS_IO) {
        return;
    }
    let base = serve(|head, stream| {
        if head.starts_with("GET /head") {
            wait_for_close(stream);
            return;
        }
        stream
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 1000\r\n\r\n")
            .unwrap();
        // Never silent for long, but never done either.
        while stream.write_all(b"x").is_ok() {
            std::thread::sleep(Duration::from_millis(50));
        }
    });
    let mut app = App::new();
    let mut timed = |path: &str, timeout_ms, read_timeout_ms| {
        let mut req = HttpRequest::get(format!("{base}/{path}"));
        (req.timeout_ms, req.read_timeout_ms) = (timeout_ms, read_timeout_ms);
        let started = Instant::now();
        assert_eq!(app.send(req), Err(NvModStatus::IoError));
        started.elapsed()
    };
    for elapsed in [
        timed("head", 400, 0),
        timed("body", 400, 0),
        timed("head", 0, 400),
    ] {
        assert!(
            (Duration::from_millis(390)..Duration::from_secs(4)).contains(&elapsed),
            "{elapsed:?}"
        );
    }
    // The limit on each wait does not add up.
    assert!(timed("body", 1500, 400) >= Duration::from_millis(1490));
}

#[test]
fn cancelling_and_closing_end_requests_at_once() {
    if wine_lacks(CANCELS_IO) {
        return;
    }
    let (tx, closed) = channel();
    let base = serve(move |_, stream| {
        tx.send("arrived").unwrap();
        tx.send(if wait_for_close(stream) {
            "closed"
        } else {
            "open"
        })
        .unwrap();
    });
    let mut app = App::new();
    for close_session in [false, true] {
        let (id, result) = app.start(HttpRequest::get(&base));
        assert_eq!(closed.recv_timeout(LONG), Ok("arrived"));
        if close_session {
            app.engine.close_session(app.session).unwrap();
        } else {
            app.engine.send_with_session_cancel(id);
        }
        assert_eq!(
            result.recv_timeout(Duration::from_secs(5)).unwrap(),
            Err(NvModStatus::Cancelled)
        );
        assert_eq!(closed.recv_timeout(LONG), Ok("closed"));
    }
    assert_eq!(app.get(&base), Err(NvModStatus::NotFound));
    assert_eq!(app.engine.close_session(0), Err(NvModStatus::InvalidArg));
}

#[test]
fn cookies_and_cache_belong_to_the_client() {
    let hits = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&hits);
    let base = serve(move |head, stream| {
        if head.starts_with("GET /set") {
            let cookies = "Set-Cookie: token=a=b==\r\nSet-Cookie: cart[id]={\"n\": 1}\r\nSet-Cookie: s=1; Secure\r\n";
            respond(stream, 200, cookies, b"");
        } else if head.starts_with("GET /cached") {
            count.fetch_add(1, Ordering::SeqCst);
            respond(stream, 200, "Cache-Control: max-age=60\r\n", b"kept");
        } else {
            echo(head, stream);
        }
    });
    let mut app = App::with(HttpSessionConfig {
        cookies: HttpCookieConfig {
            mode: HttpCookieMode::Ephemeral,
            storage_path: None,
        },
        cache: HttpCacheConfig {
            policy: HttpCachePolicy::UseProtocol,
            memory_capacity_bytes: 1 << 20,
            disk_capacity_bytes: 0,
            disk_path: None,
        },
        ..platform()
    });
    app.get(format!("{base}/set")).unwrap();
    let seen = text(app.get(format!("{base}/echo")).unwrap().body);
    assert!(
        seen.contains("ookie: token=a=b==; cart[id]={\"n\": 1}\r\n"),
        "{seen}"
    );
    for from_cache in [false, true] {
        let resp = app.get(format!("{base}/cached")).unwrap();
        assert_eq!(resp.body, b"kept");
        assert_eq!(resp.metrics.unwrap().from_cache, from_cache);
    }
    assert_eq!(hits.load(Ordering::SeqCst), 1);
}

#[test]
fn an_explicit_proxy_carries_requests_with_its_credentials() {
    let (tx, seen) = channel();
    let proxy = serve(move |head, stream| {
        tx.send(head.to_owned()).unwrap();
        if head.contains("Proxy-Authorization: Basic dXNlcjpzZWNyZXQ=") {
            respond(stream, 200, "", b"via proxy");
        } else {
            respond(
                stream,
                407,
                "Proxy-Authenticate: Basic realm=\"p\"\r\n",
                b"",
            );
        }
    });
    let direct = serve(echo);
    let manual = |user: Option<&str>| HttpSessionConfig {
        proxy: HttpProxyConfig::Manual {
            url: proxy.clone(),
            username: user.map(str::to_owned),
            password: user.map(|_| "secret".into()),
            bypass_hosts: Vec::new(),
        },
        ..platform()
    };
    let mut app = App::with(manual(Some("user")));
    let resp = app.get("http://api.example.test:8080/one?q=1").unwrap();
    assert_eq!(resp.body, b"via proxy");
    assert!(resp.metrics.unwrap().proxy_used);
    let head = seen.recv().unwrap();
    assert!(
        head.starts_with("GET http://api.example.test:8080/one?q=1 HTTP/1.1\r\n"),
        "{head}"
    );
    // Loopback is never proxied.
    if !wine_lacks("a single request can leave out the session's proxy") {
        let resp = app.get(&direct).unwrap();
        assert!(!resp.metrics.unwrap().proxy_used);
        assert_ne!(resp.body, b"via proxy");
    }
    let mut anonymous = App::with(manual(None));
    assert_eq!(
        anonymous.get("http://api.example.test/").unwrap().status,
        407
    );
}

/// `user:right`
const RIGHT: &str = "Basic dXNlcjpyaWdodA==";

#[test]
fn the_app_answers_an_origins_challenge() {
    let sink = EventSinkGuard::install();
    let base = serve(|head, stream| {
        crate::read_body(head, stream);
        if head
            .to_ascii_lowercase()
            .contains(&format!("\r\nauthorization: {RIGHT}\r\n").to_ascii_lowercase())
        {
            respond(stream, 200, "", b"welcome");
        } else {
            respond(
                stream,
                401,
                "WWW-Authenticate: Basic realm=\"the realm\"\r\n",
                b"who?",
            );
        }
    });
    let port: u16 = base.rsplit(':').next().unwrap().parse().unwrap();
    let mut app = App::new();
    let post = || HttpRequest::post(base.clone(), b"body".to_vec());
    let (result, asked) = app.answer(&sink, post(), |challenge| {
        login(
            "user",
            if challenge.previous_failure_count == 0 {
                "wrong"
            } else {
                "right"
            },
        )
    });
    assert_eq!(result.unwrap().body, b"welcome");
    let failures: Vec<_> = asked.iter().map(|c| c.previous_failure_count).collect();
    assert_eq!(failures, [0, 1]);
    assert_eq!(asked[0].kind, HttpAuthChallengeKind::Basic);
    assert_eq!((asked[0].host.as_str(), asked[0].port), ("127.0.0.1", port));
    assert_eq!(asked[0].realm.as_deref(), Some("the realm"));
    // The answer is remembered.
    let (result, asked) = app.answer(&sink, post(), |_| login("user", "wrong"));
    assert_eq!((result.unwrap().status, asked.len()), (200, 0));

    let reject = AuthChallengeDecision {
        decision: HttpAuthDecisionKind::Reject,
        ..login("", "")
    };
    let (result, _) = App::new().answer(&sink, post(), |_| reject.clone());
    let refusal = result.unwrap();
    assert_eq!(
        (refusal.status, refusal.body.as_slice()),
        (401, &b"who?"[..])
    );
}

#[test]
fn the_app_answers_a_proxys_challenge() {
    let sink = EventSinkGuard::install();
    let proxy = serve(|head, stream| {
        if head
            .to_ascii_lowercase()
            .contains(&format!("\r\nproxy-authorization: {RIGHT}\r\n").to_ascii_lowercase())
        {
            respond(stream, 200, "", b"via proxy");
        } else {
            respond(
                stream,
                407,
                "Proxy-Authenticate: Basic realm=\"p\"\r\n",
                b"",
            );
        }
    });
    let port: u16 = proxy.rsplit(':').next().unwrap().parse().unwrap();
    let mut app = App::with(HttpSessionConfig {
        proxy: HttpProxyConfig::Manual {
            url: proxy,
            username: None,
            password: None,
            bypass_hosts: Vec::new(),
        },
        ..platform()
    });
    for (url, questions) in [("http://a.example.test/", 1), ("http://b.example.test/", 0)] {
        let (result, asked) = app.answer(&sink, HttpRequest::get(url), |_| login("user", "right"));
        assert_eq!(result.unwrap().body, b"via proxy");
        assert_eq!(asked.len(), questions, "{url}");
        for challenge in asked {
            assert_eq!(challenge.kind, HttpAuthChallengeKind::Proxy);
            assert_eq!(
                (challenge.host.as_str(), challenge.port),
                ("127.0.0.1", port)
            );
        }
    }
}

#[test]
fn responses_without_a_body_end_at_their_head() {
    let base = serve(|head, stream| {
        let mut head = Some(head.to_owned());
        while let Some(request) = head {
            let response = if request.starts_with("HEAD") {
                "HTTP/1.1 200 X\r\nContent-Length: 1000\r\n\r\n"
            } else if request.contains("/304") {
                "HTTP/1.1 304 X\r\nContent-Length: 1000\r\n\r\n"
            } else {
                "HTTP/1.1 204 X\r\n\r\n"
            };
            stream.write_all(response.as_bytes()).unwrap();
            head = read_http_req_head(stream);
        }
    });
    let mut app = App::new();
    for round in 0..2 {
        for (method, path, status) in [
            (HttpMethod::Head, "head", 200),
            (HttpMethod::Get, "304", 304),
            (HttpMethod::Get, "204", 204),
        ] {
            let mut req = HttpRequest::get(format!("{base}/{path}"));
            req.method = method;
            let started = Instant::now();
            let resp = app.send(req).unwrap();
            assert_eq!((resp.status, resp.body.len()), (status, 0), "round {round}");
            assert!(
                started.elapsed() < Duration::from_secs(5),
                "waited for a body"
            );
        }
    }
}

#[test]
fn interim_responses_are_skipped() {
    if wine_lacks("interim responses may have headers, or none") {
        return;
    }
    let base = serve(|_, stream| {
        for interim in ["100 Continue\r\n", "103 Early Hints\r\nLink: </a>\r\n"] {
            let interim = format!("HTTP/1.1 {interim}\r\n");
            stream.write_all(interim.as_bytes()).unwrap();
        }
        respond(stream, 200, "X-Final: yes\r\n", b"final");
    });
    let resp = App::new().get(base).unwrap();
    assert_eq!(
        (resp.status, resp.header("x-final"), resp.header("link")),
        (200, Some("yes"), None)
    );
    assert_eq!(resp.body, b"final");
}

#[test]
fn bytes_beyond_the_announced_length_belong_to_nobody() {
    let base = serve(|_, stream| {
        stream
            .write_all(b"HTTP/1.1 200 X\r\nContent-Length: 4\r\n\r\nbodyHTTP/1.1 200 X\r\nX-Evil: 1\r\n\r\n")
            .unwrap();
        wait_for_close(stream);
    });
    let mut app = App::new();
    for _ in 0..3 {
        let resp = app.get(&base).unwrap();
        assert_eq!(
            (resp.body.as_slice(), resp.header("x-evil")),
            (&b"body"[..], None)
        );
    }
}

#[test]
fn beacons_are_bounded_and_sent() {
    let (tx, seen) = channel();
    let base = serve(move |head, stream| {
        tx.send(crate::read_body(head, stream)).unwrap();
        respond(stream, 204, "", b"");
    });
    let mut app = App::new();
    let mut hidden = HttpRequest::post(base.clone(), vec![0; 65_537]);
    assert_eq!(
        app.engine.send_beacon(app.session, hidden.clone()),
        Err(NvModStatus::InvalidArg)
    );
    hidden.body_source = Some(HttpBodySource::Empty);
    assert_eq!(
        app.engine.send_beacon(app.session, hidden),
        Err(NvModStatus::InvalidArg)
    );
    let bytes = HttpBodySource::Bytes(vec![7; 65_536]);
    let req = HttpRequest::post(base, Vec::new()).with_body_source(bytes);
    assert_eq!(app.engine.send_beacon(app.session, req), Ok(true));
    assert_eq!(seen.recv_timeout(LONG).unwrap().len(), 65_536);
}
