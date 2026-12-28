//! Shared session, socket and MP4 helpers for the loopback proxy tests.
#![allow(dead_code)]

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use base64::{Engine, engine::general_purpose::STANDARD};
use nativeview_abi::NvModStatus;
use nativeview_codec::{NvDecode, NvEncode};
use nativeview_guest_wasm::policy::{
    Capability, OriginPolicyConfig, OriginPolicyProxy, PermissionStore, PostReplyAction,
    ProxyAction, SVC_VIDEO, SVC_WEBVIEW,
};
use nativeview_video::VideoPlayerConfig;
use nativeview_webview::WebViewConfig;

pub fn policy(origin: &str, dev: bool) -> OriginPolicyProxy {
    policy_in(PermissionStore::in_memory(), origin, dev)
}

/// A guest whose sandbox lives below `root`, so it can play `file://` media.
pub fn policy_with_root(root: &Path, origin: &str) -> OriginPolicyProxy {
    policy_in(PermissionStore::with_data_root(root), origin, false)
}

fn policy_in(store: PermissionStore, origin: &str, dev: bool) -> OriginPolicyProxy {
    let store = Arc::new(store);
    let mut config = OriginPolicyConfig::new(origin);
    config.allow_local_dev = dev;
    let proxy = OriginPolicyProxy::new(config, store.clone());
    store.grant(proxy.origin_id(), Capability::WebView);
    proxy
}

pub fn try_forward(
    proxy: &OriginPolicyProxy,
    service: u32,
    method: u32,
    body: &[u8],
) -> Result<(Vec<u8>, PostReplyAction), NvModStatus> {
    match proxy.evaluate_call(service, method, body) {
        ProxyAction::Forward { req, post_reply } => Ok((req.into_owned(), post_reply)),
        ProxyAction::Deny(status) => Err(status),
        _ => panic!("unexpected proxy action"),
    }
}

pub fn forward(
    proxy: &OriginPolicyProxy,
    service: u32,
    method: u32,
    body: &[u8],
) -> (Vec<u8>, PostReplyAction) {
    try_forward(proxy, service, method, body).expect("expected a host call")
}

/// Closes `sid` and confirms it the way a host reply does.
pub fn close(proxy: &OriginPolicyProxy, service: u32, sid: u32) {
    let (_, post) = forward(proxy, service, 3, &sid.to_le_bytes());
    let _ = proxy.apply_post_reply(&post, NvModStatus::Ok.as_i32(), &[]);
}

pub fn browser_config() -> Vec<u8> {
    WebViewConfig {
        initial_url: "about:blank".into(),
        allows_back_forward: true,
        javascript_enabled: true,
        user_agent: None,
        data_partition: Some("spoofed".into()),
        ephemeral: false,
    }
    .encode_to_vec()
    .unwrap()
}

pub fn browser(proxy: &OriginPolicyProxy) -> (SocketAddr, String, PostReplyAction) {
    let (body, post) = forward(proxy, SVC_WEBVIEW, 2, &browser_config());
    let config = WebViewConfig::decode_exact(&body).unwrap();
    assert!(config.ephemeral);
    let route = config.data_partition.unwrap();
    let (login, address) = route.strip_prefix("http://").unwrap().split_once('@').unwrap();
    let (address, rest) = address.split_once('/').unwrap();
    let (realm, partition) = rest.split_once('/').unwrap();
    assert!(!login.contains(realm));
    assert_eq!(partition, proxy.origin_id().as_hex());
    let address: SocketAddr = address.parse().unwrap();
    assert!(address.ip().is_loopback());
    (address, STANDARD.encode(login), post)
}

pub fn video_config(source_uri: String) -> Vec<u8> {
    VideoPlayerConfig {
        source_uri,
        autoplay: true,
        muted: false,
        looping: false,
        allow_background_audio: false,
        volume: 1.0,
        playback_rate: 1.0,
        progress_interval_ms: 0,
    }
    .encode_to_vec()
    .unwrap()
}

/// Creates player `sid` for `source_uri` and returns its route address and path.
pub fn video_as(proxy: &OriginPolicyProxy, sid: u32, source_uri: String) -> (SocketAddr, String) {
    let (body, post) = forward(proxy, SVC_VIDEO, 2, &video_config(source_uri));
    let local = VideoPlayerConfig::decode_exact(&body).unwrap().source_uri;
    let _ = proxy.apply_post_reply(&post, 0, &sid.to_le_bytes());
    let (addr, path) = local.strip_prefix("http://").unwrap().split_once('/').unwrap();
    (addr.parse().unwrap(), format!("/{path}"))
}

pub fn video(proxy: &OriginPolicyProxy, source_uri: String) -> (SocketAddr, String) {
    video_as(proxy, 3, source_uri)
}

pub fn accept(listener: &TcpListener) -> (TcpStream, SocketAddr) {
    listener.set_nonblocking(true).unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    loop {
        match listener.accept() {
            Ok((socket, addr)) => {
                socket.set_nonblocking(false).unwrap();
                socket.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
                return (socket, addr);
            }
            Err(e)
                if e.kind() == std::io::ErrorKind::WouldBlock
                    && std::time::Instant::now() < deadline =>
            {
                std::thread::sleep(Duration::from_millis(5));
            }
            Err(error) => panic!("upstream request missing: {error}"),
        }
    }
}

/// Reads one request head from an accepted upstream connection.
pub fn read_head(server: &TcpStream) -> String {
    let mut reader = BufReader::new(server);
    let mut head = String::new();
    while reader.read_line(&mut head).unwrap() > 2 {}
    head
}

pub fn request(addr: SocketAddr, head: &str) -> BufReader<TcpStream> {
    let mut stream = TcpStream::connect(addr).unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    write!(stream, "{head}\r\n\r\n").unwrap();
    BufReader::new(stream)
}

pub fn response(mut stream: BufReader<TcpStream>) -> String {
    let mut bytes = String::new();
    stream.read_to_string(&mut bytes).unwrap();
    bytes
}

/// The status line of one ranged probe of a player route.
pub fn probe(addr: SocketAddr, path: &str) -> String {
    let mut line = String::new();
    request(addr, &format!("GET {path} HTTP/1.1\r\nHost: {addr}\r\nRange: bytes=0-0"))
        .read_line(&mut line)
        .unwrap();
    line
}

pub fn connect(addr: SocketAddr, auth: &str, target: &str) -> BufReader<TcpStream> {
    request(
        addr,
        &format!("CONNECT {target} HTTP/1.1\r\nHost: {target}\r\nProxy-Authorization: Basic {auth}"),
    )
}

pub fn mp4_box(kind: &[u8; 4], bytes: &[u8]) -> Vec<u8> {
    let len = (8 + bytes.len()) as u32;
    [&len.to_be_bytes()[..], kind, bytes].concat()
}

/// `ftyp`, a local-track `moov` and the header of an `mdat` holding `media` bytes.
pub fn movie_prefix(media: usize) -> Vec<u8> {
    let mut body = b"\0\0\0\0\0\0\0\x01\0\0\0\x0curl \0\0\0\x01".to_vec();
    for kind in [b"dref", b"dinf", b"minf", b"mdia", b"trak", b"moov"] {
        body = mp4_box(kind, &body);
    }
    let mdat = [&((8 + media) as u32).to_be_bytes()[..], b"mdat"].concat();
    [mp4_box(b"ftyp", b"isom\0\0\0\0"), body, mdat].concat()
}

pub fn movie() -> Vec<u8> {
    [movie_prefix(6), b"sample".to_vec()].concat()
}
