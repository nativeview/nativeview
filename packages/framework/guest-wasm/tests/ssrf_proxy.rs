//! Exercise the real session boundary and loopback sockets without external network access.
mod ssrf_support;

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::Path;
use std::time::Duration;

use base64::{Engine, engine::general_purpose::STANDARD};
use nativeview_abi::NvModStatus;
use nativeview_codec::{NvDecode, NvEncode};
use nativeview_guest_wasm::policy::{
    OriginPolicyProxy, PermissionStore, PostReplyAction, ProxyAction, SVC_VIDEO, SVC_WEBVIEW,
};
use nativeview_webview::WebViewConfig;
use ssrf_support::*;

/// A guest whose sandbox lives below `root`, so it can play `file://` media.
fn policy_with_root(root: &Path, origin: &str) -> OriginPolicyProxy {
    policy_in(PermissionStore::with_data_root(root), origin, false)
}

/// Closes `sid` and confirms it the way a host reply does.
fn close(proxy: &OriginPolicyProxy, service: u32, sid: u32) {
    let (_, post) = forward(proxy, service, 3, &sid.to_le_bytes());
    let _ = proxy.apply_post_reply(&post, NvModStatus::Ok.as_i32(), &[]);
}

fn browser_config() -> Vec<u8> {
    WebViewConfig {
        initial_url: "about:blank".into(),
        allows_back_forward: true,
        javascript_enabled: true,
        user_agent: None,
        data_partition: Some("spoofed".into()),
        ephemeral: false,
    }
    .encode_to_vec()
    .expect("encode WebView configuration")
}

fn browser(proxy: &OriginPolicyProxy) -> (SocketAddr, String, PostReplyAction) {
    let (body, post) = forward(proxy, SVC_WEBVIEW, 2, &browser_config());
    let config = WebViewConfig::decode_exact(&body).expect("decode forwarded WebView configuration");
    assert!(config.ephemeral);
    let route = config.data_partition.expect("missing WebView partition");
    let (authority, rest) = split_route(&route);
    let (login, address) = authority.split_once('@').expect("proxy credentials");
    let (realm, partition) = rest.split_once('/').expect("realm and partition");
    assert!(!login.contains(realm));
    assert_eq!(partition, proxy.origin_id().as_hex());
    let address: SocketAddr = address.parse().expect("WebView proxy address");
    assert!(address.ip().is_loopback());
    (address, STANDARD.encode(login), post)
}

fn response(mut stream: BufReader<TcpStream>) -> String {
    let mut bytes = String::new();
    stream.read_to_string(&mut bytes).expect("read proxy response");
    bytes
}

/// Read through EOF so a subsequent close can release the snapshot immediately.
fn probe(addr: SocketAddr, path: &str) -> String {
    response(request(addr, &format!("GET {path} HTTP/1.1\r\nHost: {addr}\r\nRange: bytes=0-0")))
}

fn connect(addr: SocketAddr, auth: &str, target: &str) -> BufReader<TcpStream> {
    request(
        addr,
        &format!("CONNECT {target} HTTP/1.1\r\nHost: {target}\r\nProxy-Authorization: Basic {auth}"),
    )
}

fn movie() -> Vec<u8> {
    [movie_prefix(6), b"sample".to_vec()].concat()
}

#[test]
fn webview_requires_session_auth_and_checks_dns_before_connecting() {
    let policy = policy("https://example.org", false);
    let trap = TcpListener::bind("127.0.0.1:0").unwrap();
    trap.set_nonblocking(true).unwrap();
    let port = trap.local_addr().unwrap().port();
    let (addr, auth, post) = browser(&policy);
    let (_, other, _pending) = browser(&policy);
    assert_ne!(auth, other);
    let _ = policy.apply_post_reply(&post, 0, &9u32.to_le_bytes());
    assert!(response(connect(addr, &other, "localhost:443")).starts_with("HTTP/1.1 407"));
    for host in [
        "localhost",
        "127.0.0.1",
        "169.254.169.254",
        "10.1.2.3",
        "100.64.0.1",
        "[::1]",
        "[::ffff:127.0.0.1]",
        "[64:ff9b::7f00:1]",
        "[fd00::1]",
    ] {
        let reply = response(connect(addr, &auth, &format!("{host}:{port}")));
        assert!(reply.starts_with("HTTP/1.1 403"), "{host} {reply}");
    }
    assert_eq!(trap.accept().unwrap_err().kind(), std::io::ErrorKind::WouldBlock);
    policy.advance_reload_gen();
    assert!(TcpStream::connect(addr).is_err());
}

#[test]
fn tunnel_preserves_bytes_and_close_interrupts_both_directions() {
    let upstream = TcpListener::bind("127.0.0.1:0").unwrap();
    let policy = policy(&format!("http://{}", upstream.local_addr().unwrap()), true);
    let (addr, auth, post) = browser(&policy);
    let _ = policy.apply_post_reply(&post, 0, &1u32.to_le_bytes());
    let blocked = TcpListener::bind("127.0.0.1:0").unwrap();
    let blocked = blocked.local_addr().unwrap().to_string();
    assert!(response(connect(addr, &auth, &blocked)).starts_with("HTTP/1.1 403"));
    let mut client = connect(addr, &auth, &upstream.local_addr().unwrap().to_string());
    let mut line = String::new();
    client.read_line(&mut line).unwrap();
    assert!(line.starts_with("HTTP/1.1 200"), "{line}");
    assert_eq!(client.read_line(&mut line).unwrap(), 2);
    let (mut server, _) = upstream.accept().unwrap();
    server.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    client.get_mut().write_all(b"client").unwrap();
    let mut bytes = [0; 6];
    server.read_exact(&mut bytes).unwrap();
    assert_eq!(&bytes, b"client");
    server.write_all(b"server").unwrap();
    client.read_exact(&mut bytes).unwrap();
    assert_eq!(&bytes, b"server");
    close(&policy, SVC_WEBVIEW, 1);
    assert!(TcpStream::connect(addr).is_err());
    assert_eq!(server.read(&mut bytes).unwrap(), 0);
    assert_eq!(client.read(&mut bytes).unwrap(), 0);
}

#[test]
fn cancelled_and_failed_sessions_release_even_when_reply_handles_survive() {
    let policy = policy("https://example.org", false);
    let (a, _, cancelled) = browser(&policy);
    policy.abandon_call(&cancelled);
    assert!(TcpStream::connect(a).is_err());
    let (b, _, failed) = browser(&policy);
    let _ = policy.apply_post_reply(&failed, -1, &[]);
    assert!(TcpStream::connect(b).is_err());
    let (c, _, stale) = browser(&policy);
    policy.advance_reload_gen();
    assert!(TcpStream::connect(c).is_err());
    let _ = policy.apply_post_reply(&stale, 0, &1u32.to_le_bytes());
    assert!(matches!(
        policy.evaluate_call(SVC_WEBVIEW, 6, &1u32.to_le_bytes()),
        ProxyAction::Deny(_)
    ));
}

#[test]
fn close_needs_an_exact_session_id_and_the_hosts_confirmation() {
    let policy = policy("https://example.org", false);
    let (addr, _, post) = browser(&policy);
    let _ = policy.apply_post_reply(&post, 0, &4u32.to_le_bytes());
    for malformed in [&[4u8, 0, 0][..], &[4, 0, 0, 0, 0]] {
        assert_eq!(try_forward(&policy, SVC_WEBVIEW, 3, malformed).unwrap_err(), NvModStatus::Codec);
    }
    // A host that could not close the WebView still runs it: the route stays.
    let (_, closing) = forward(&policy, SVC_WEBVIEW, 3, &4u32.to_le_bytes());
    let _ = policy.apply_post_reply(&closing, NvModStatus::InternalError.as_i32(), &[]);
    assert!(TcpStream::connect(addr).is_ok());
    assert!(try_forward(&policy, SVC_WEBVIEW, 6, &4u32.to_le_bytes()).is_ok());
    // A host that no longer knows the session has released it too.
    let (_, closing) = forward(&policy, SVC_WEBVIEW, 3, &4u32.to_le_bytes());
    let _ = policy.apply_post_reply(&closing, NvModStatus::NotFound.as_i32(), &[]);
    assert!(TcpStream::connect(addr).is_err());
    assert_eq!(
        try_forward(&policy, SVC_WEBVIEW, 3, &4u32.to_le_bytes()).unwrap_err(),
        NvModStatus::PermissionDenied
    );
}

#[test]
fn routes_listeners_and_sessions_are_capped_per_guest() {
    let policy = policy("https://example.org", false);
    let media = || video_config("https://example.org/a.mp4".into());
    for sid in 1..=8 {
        video_as(&policy, sid, "https://example.org/a.mp4".into());
    }
    assert_eq!(try_forward(&policy, SVC_VIDEO, 2, &media()).unwrap_err(), NvModStatus::PermissionDenied);
    for sid in 101..=108 {
        let (_, _, post) = browser(&policy);
        let _ = policy.apply_post_reply(&post, 0, &u32::to_le_bytes(sid));
    }
    let browser = browser_config();
    assert_eq!(try_forward(&policy, SVC_WEBVIEW, 2, &browser).unwrap_err(), NvModStatus::PermissionDenied);
    // Players without a source hold no listener but still count as sessions.
    let empty = video_config(String::new());
    for sid in 201..=248 {
        let (req, post) = forward(&policy, SVC_VIDEO, 2, &empty);
        assert_eq!(req, empty);
        let _ = policy.apply_post_reply(&post, 0, &u32::to_le_bytes(sid));
    }
    assert_eq!(try_forward(&policy, SVC_VIDEO, 2, &empty).unwrap_err(), NvModStatus::PermissionDenied);
    assert!(try_forward(&policy, SVC_VIDEO, 5, &201u32.to_le_bytes()).is_ok());
    close(&policy, SVC_VIDEO, 1);
    assert!(try_forward(&policy, SVC_VIDEO, 2, &media()).is_ok());
}

#[test]
fn snapshots_are_capped_per_guest_and_a_full_quota_is_retried() {
    const MEDIA: usize = 15 * 1024 * 1024;
    let root = tempfile::tempdir().unwrap();
    let policy = policy_with_root(root.path(), "https://example.org");
    let tmp = root.path().join("origins").join(policy.origin_id().as_hex()).join("tmp");
    std::fs::create_dir_all(&tmp).unwrap();
    let file = tmp.join("movie.mp4");
    std::fs::write(&file, [movie_prefix(MEDIA), vec![7; MEDIA]].concat()).unwrap();
    let uri = nativeview_resources::file_uri_for_path(file.to_str().unwrap(), cfg!(windows));
    let routes: Vec<_> = (1..=5).map(|sid| video_as(&policy, sid, uri.clone())).collect();
    let assert_served = |(addr, path): &(SocketAddr, String)| {
        let reply = probe(*addr, path);
        assert!(reply.starts_with("HTTP/1.1 206"), "{reply:?}");
        assert!(reply.ends_with("\r\n\r\n\0"), "missing first movie byte: {reply:?}");
    };
    for route in &routes[..4] {
        assert_served(route);
    }
    let (addr, path) = &routes[4];
    assert!(probe(*addr, path).starts_with("HTTP/1.1 507"));
    // The snapshot file is unlinked: nothing in the guest's sandbox names it.
    assert_eq!(std::fs::read_dir(&tmp).unwrap().count(), 1);
    close(&policy, SVC_VIDEO, 1);
    assert_served(&routes[4]);
}

#[test]
fn media_route_is_opaque_and_does_not_expose_a_redirect_to_the_player() {
    let origin = TcpListener::bind("127.0.0.1:0").unwrap();
    let authority = origin.local_addr().unwrap();
    let base = format!("http://{authority}");
    let policy = policy(&base, true);
    let (addr, path) = video(&policy, format!("{base}/asset?private"));
    assert_ne!(addr, authority);
    assert!(!path.contains("private"));
    assert!(
        response(request(addr, &format!("GET /invalid HTTP/1.1\r\nHost: {addr}")))
            .starts_with("HTTP/1.1 403")
    );
    let client = request(addr, &format!("GET {path} HTTP/1.1\r\nHost: {addr}"));
    let (mut server, _) = accept(&origin);
    let head = read_head(&server);
    assert!(head.starts_with("GET /asset?private HTTP/1.1\r\n"));
    assert!(head.contains(&format!("Host: {authority}\r\n")));
    write!(
        server,
        "HTTP/1.1 302 Found\r\nLocation: http://169.254.169.254/a\r\nContent-Length: 0\r\n\r\n"
    )
    .unwrap();
    let reply = response(client);
    assert!(reply.starts_with("HTTP/1.1 403"), "{reply}");
    assert!(!reply.contains("Location"));
    close(&policy, SVC_VIDEO, 3);
    assert!(TcpStream::connect(addr).is_err());
}

#[test]
fn failed_upstream_is_retried_but_a_policy_verdict_is_final() {
    let origin = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", origin.local_addr().unwrap());
    let policy = policy(&base, true);
    let (addr, path) = video(&policy, format!("{base}/asset"));
    let serve = |status: &str, body: &[u8]| {
        let client = request(addr, &format!("GET {path} HTTP/1.1\r\nHost: {addr}\r\nRange: bytes=0-3"));
        let (mut server, _) = accept(&origin);
        read_head(&server);
        write!(server, "HTTP/1.1 {status}\r\nContent-Length: {}\r\n\r\n", body.len()).unwrap();
        server.write_all(body).unwrap();
        response(client)
    };
    assert!(serve("503 Service Unavailable", b"").starts_with("HTTP/1.1 502"));
    assert!(serve("200 OK", &movie()).starts_with("HTTP/1.1 206"));
    let (addr, path) = video_as(&policy, 5, format!("{base}/manifest"));
    let client = request(addr, &format!("GET {path} HTTP/1.1\r\nHost: {addr}"));
    let (mut server, _) = accept(&origin);
    read_head(&server);
    write!(server, "HTTP/1.1 200 OK\r\nContent-Length: 8\r\n\r\n#EXTM3U\n").unwrap();
    assert!(response(client).starts_with("HTTP/1.1 403"));
    // The verdict is cached: the origin is not asked again.
    assert!(response(request(addr, &format!("GET {path} HTTP/1.1\r\nHost: {addr}"))).starts_with("HTTP/1.1 403"));
    origin.set_nonblocking(true).unwrap();
    assert_eq!(origin.accept().unwrap_err().kind(), std::io::ErrorKind::WouldBlock);
}

#[test]
fn player_probes_seeks_source_replacement_and_manifest_rejection() {
    let origin = TcpListener::bind("127.0.0.1:0").unwrap();
    let authority = origin.local_addr().unwrap();
    let base = format!("http://{authority}");
    let policy = policy(&base, true);
    let (addr, path) = video(&policy, format!("{base}/asset"));
    let probe = request(addr, &format!("GET {path} HTTP/1.1\r\nHost: {addr}\r\nRange: bytes=0-1"));
    let (mut server, _) = accept(&origin);
    read_head(&server);
    let bytes = movie();
    write!(
        server,
        "HTTP/1.1 200 OK\r\nContent-Type: video/mp4\r\nContent-Length: {}\r\n\r\n",
        bytes.len()
    )
    .unwrap();
    server.write_all(&bytes).unwrap();
    let first = response(probe);
    assert!(first.contains(&format!("Content-Range: bytes 0-1/{}", bytes.len())), "{first}");
    assert!(first.ends_with("\r\n\r\n\0\0"));
    for (range, expected) in [("-6", "sample"), ("4-7", "ftyp")] {
        let reply = response(request(
            addr,
            &format!("GET {path} HTTP/1.1\r\nHost: {addr}\r\nRange: bytes={range}"),
        ));
        assert!(reply.ends_with(expected), "{reply}");
    }
    let invalid = response(request(
        addr,
        &format!("GET {path} HTTP/1.1\r\nHost: {addr}\r\nRange: bytes=999999-"),
    ));
    assert!(invalid.starts_with("HTTP/1.1 416"));
    let change = (3u32, format!("{base}/next")).encode_to_vec().unwrap();
    let (req, post) = forward(&policy, SVC_VIDEO, 4, &change);
    let (sid, uri) = <(u32, String)>::decode_exact(&req).unwrap();
    assert_eq!(sid, 3);
    let (next, key) = split_route(&uri);
    let next = next.parse().unwrap();
    let _ = policy.apply_post_reply(&post, 0, &[]);
    assert!(TcpStream::connect(addr).is_err());
    let client = request(next, &format!("GET /{key} HTTP/1.1\r\nHost: {next}"));
    let (mut server, _) = accept(&origin);
    read_head(&server);
    let manifest = "#EXTM3U\nhttp://127.0.0.1/private\n";
    write!(
        server,
        "HTTP/1.1 200 OK\r\nContent-Type: video/mp4\r\nContent-Length: {}\r\n\r\n{manifest}",
        manifest.len()
    )
    .unwrap();
    assert!(response(client).starts_with("HTTP/1.1 403"));
    drop(policy);
    assert!(TcpStream::connect(next).is_err());
}
