use super::*;
use std::io::{BufRead, BufReader, Read};
use std::sync::atomic::AtomicUsize;
use std::time::Instant;

fn login(uri: &str) -> String {
    let login = uri.strip_prefix("http://").unwrap().split_once('@').unwrap().0;
    STANDARD.encode(login)
}

fn connect(listener: &Listener, auth: &str, target: &str) -> BufReader<TcpStream> {
    let mut client = TcpStream::connect(listener.addr).unwrap();
    client.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
    write!(
        client,
        "CONNECT {target} HTTP/1.1\r\nHost: {target}\r\nProxy-Authorization: Basic {auth}\r\n\r\n"
    )
    .unwrap();
    BufReader::new(client)
}

fn loopback(_: &str, port: u16) -> io::Result<Vec<SocketAddr>> {
    Ok(vec![SocketAddr::from((Ipv4Addr::LOCALHOST, port))])
}

/// A development origin on `port`, reached through its `https://` tunnel.
fn dev(port: u16) -> Option<ParsedUrl> {
    Some(nativeview_http::parse_url(&format!("http://127.0.0.1:{port}"), 200).unwrap())
}

#[cfg(unix)]
#[test]
fn drop_joins_even_if_a_child_inherited_the_stop_writer() -> io::Result<()> {
    let (listener, _) = Listener::browser("o", None, loopback, Arc::default(), IDLE)?;
    let addr = listener.addr;
    let inherited = listener.stop_accept.as_ref().unwrap().try_clone()?;
    // Keep a second writer open until drop returns, with a failsafe for a stuck join.
    let (release, held) = std::sync::mpsc::channel::<()>();
    let child = thread::spawn(move || {
        let _ = held.recv_timeout(Duration::from_millis(500));
        drop(inherited);
    });
    let start = Instant::now();
    drop(listener);
    let elapsed = start.elapsed();
    drop(release);
    child.join().unwrap();
    assert!(elapsed < Duration::from_millis(50), "join waited {elapsed:?}");
    assert!(TcpStream::connect(addr).is_err());
    Ok(())
}

#[test]
fn mixed_answers_are_rejected_before_first_dial_and_rebinding_is_rechecked() {
    static LOOKUPS: AtomicUsize = AtomicUsize::new(0);
    fn answers(name: &str, port: u16) -> io::Result<Vec<SocketAddr>> {
        assert_eq!(name, "media.example");
        let allowed = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
        let blocked = SocketAddr::from(([169, 254, 169, 254], port));
        Ok(match LOOKUPS.fetch_add(1, Ordering::Relaxed) {
            0 => vec![allowed],
            1 => vec![blocked],
            _ => vec![allowed, blocked],
        })
    }
    let origin = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let port = origin.local_addr().unwrap().port();
    let dev = Some(nativeview_http::parse_url(&format!("https://media.example:{port}"), 200).unwrap());
    let (listener, uri) = Listener::browser("origin", dev, answers, Arc::default(), IDLE).unwrap();
    let auth = login(&uri);
    for (count, status) in [(1, "200"), (2, "403"), (3, "403")] {
        let mut line = String::new();
        connect(&listener, &auth, &format!("media.example:{port}")).read_line(&mut line).unwrap();
        assert!(line.starts_with(&format!("HTTP/1.1 {status} ")), "{line}");
        assert_eq!(LOOKUPS.load(Ordering::Relaxed), count);
        if count == 1 {
            origin.accept().unwrap();
        }
    }
    origin.set_nonblocking(true).unwrap();
    assert_eq!(origin.accept().unwrap_err().kind(), io::ErrorKind::WouldBlock);
}

#[test]
fn development_origin_matches_its_tls_tunnel_by_host_and_port_only() {
    let origin = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let port = origin.local_addr().unwrap().port();
    let other = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let (listener, uri) = Listener::browser("o", dev(port), loopback, Arc::default(), IDLE).unwrap();
    let auth = login(&uri);
    let mut line = String::new();
    connect(&listener, &auth, &format!("127.0.0.1:{port}")).read_line(&mut line).unwrap();
    assert!(line.starts_with("HTTP/1.1 200 "), "{line}");
    line.clear();
    let other = other.local_addr().unwrap().port();
    connect(&listener, &auth, &format!("127.0.0.1:{other}")).read_line(&mut line).unwrap();
    assert!(line.starts_with("HTTP/1.1 403 "), "{line}");
}

#[test]
fn one_way_stream_outlives_the_read_interval_and_both_idle_closes() {
    let origin = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let port = origin.local_addr().unwrap().port();
    let idle = Duration::from_millis(400);
    let (listener, uri) = Listener::browser("o", dev(port), loopback, Arc::default(), idle).unwrap();
    let mut client = connect(&listener, &login(&uri), &format!("127.0.0.1:{port}"));
    let mut line = String::new();
    client.read_line(&mut line).unwrap();
    client.read_line(&mut line).unwrap();
    assert!(line.starts_with("HTTP/1.1 200 "), "{line}");
    let (mut server, _) = origin.accept().unwrap();
    // The request direction stays silent for three idle windows while the server streams.
    let streamed = thread::spawn(move || {
        for _ in 0..12 {
            server.write_all(b"e").unwrap();
            thread::sleep(Duration::from_millis(100));
        }
        server
    });
    let mut events = [0u8; 12];
    client.read_exact(&mut events).unwrap();
    assert_eq!(&events, b"eeeeeeeeeeee");
    let _server = streamed.join().unwrap();
    let quiet = Instant::now();
    assert_eq!(client.read(&mut events).unwrap(), 0);
    assert!(quiet.elapsed() >= idle - Duration::from_millis(150), "{:?}", quiet.elapsed());
}

#[test]
fn guest_worker_budget_spans_listeners_and_refuses_extra_connections() {
    let quota = Arc::new(Quota::default());
    let routes: Vec<_> = (0..3)
        .map(|_| Listener::browser("o", None, loopback, quota.clone(), IDLE).unwrap().0)
        .collect();
    // Silent clients park a worker each in head parsing.
    let mut parked: Vec<_> = routes[..2]
        .iter()
        .flat_map(|route| (0..MAX_CLIENTS).map(|_| TcpStream::connect(route.addr).unwrap()))
        .collect();
    let deadline = Instant::now() + Duration::from_secs(5);
    while quota.usage().1 < quota::MAX_WORKERS {
        assert!(Instant::now() < deadline, "workers did not start: {:?}", quota.usage());
        thread::sleep(Duration::from_millis(5));
    }
    let mut refused = TcpStream::connect(routes[2].addr).unwrap();
    refused.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
    assert_eq!(refused.read(&mut [0; 1]).unwrap_or(0), 0);
    // Completing a request must make a slot available by the time the peer sees EOF.
    let mut client = parked.pop().unwrap();
    client.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
    client.write_all(b"GET / HTTP/1.1\r\nHost: localhost\r\n\r\n").unwrap();
    let mut reply = String::new();
    client.read_to_string(&mut reply).unwrap();
    assert!(reply.starts_with("HTTP/1.1 407 "), "{reply}");
    assert_eq!(quota.usage().1, quota::MAX_WORKERS - 1);
    drop(parked);
    drop(routes);
    while quota.usage().1 != 0 {
        assert!(Instant::now() < deadline + Duration::from_secs(5), "workers leaked");
        thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn ambiguous_framing_or_authorities_fail_closed() {
    for headers in [
        "Host: a:443\r\nHost: b:443",
        "Host: a:443\r\nTransfer-Encoding: chunked",
        "Host: a:443\r\nContent-Length: 1",
        "Host: a:443\r\n bad: yes",
        "Host: a:443\r\nProxy-Authorization: one\r\nproxy-authorization: two",
        "Host: other:443",
        "Host: a:443\r\nBad Header: yes",
    ] {
        let head = format!("CONNECT a:443 HTTP/1.1\r\n{headers}");
        assert!(request::Request::parse(&head).and_then(|req| req.authority()).is_none());
    }
    for target in [
        "a", "a:0", "b@a:443", "a:443/path:443", "a?x:443", "a:65536", "a:25", "a:22", "a:6697",
        "a:10080",
    ] {
        let head = format!("CONNECT {target} HTTP/1.1\r\nHost: {target}");
        assert!(request::Request::parse(&head).unwrap().authority().is_none(), "{target}");
    }
    for port in [443, 8443, 80, 3000] {
        let head = format!("CONNECT a:{port} HTTP/1.1\r\nHost: a:{port}");
        assert!(request::Request::parse(&head).unwrap().authority().is_some(), "{port}");
    }
}

#[test]
#[cfg(target_os = "macos")]
fn webkit_uses_authenticated_route_before_resolving_guest_name() {
    // Opt in from a coordinated macOS run that also owns the SwiftPM output.
    if std::env::var_os("NV_VERIFY_GUEST_WEBKIT").is_none() {
        return;
    }
    static RESOLVED: AtomicBool = AtomicBool::new(false);
    fn answer(host: &str, port: u16) -> io::Result<Vec<SocketAddr>> {
        if host == "guest-loopback.invalid" {
            RESOLVED.store(true, Ordering::Release);
        }
        Ok(vec![SocketAddr::from((Ipv4Addr::LOCALHOST, port))])
    }
    let trap = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let (_listener, uri) = Listener::browser("guest", None, answer, Arc::default(), IDLE).unwrap();
    let status = std::process::Command::new("swift")
        .args(["test", "--package-path", "../../modules/webview", "--filter", "ProxyTests"])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .env("NV_TEST_WEBVIEW_ROUTE", uri)
        .env("NV_TEST_WEBVIEW_PORT", trap.local_addr().unwrap().port().to_string())
        .status()
        .unwrap();
    assert!(status.success());
    assert!(RESOLVED.load(Ordering::Acquire), "WebKit did not reach the authenticated proxy");
    // Loopback names, IP literals and WebSockets went to the proxy too, which refused them:
    // nothing reached the local listener.
    trap.set_nonblocking(true).unwrap();
    assert_eq!(trap.accept().unwrap_err().kind(), io::ErrorKind::WouldBlock);
}
