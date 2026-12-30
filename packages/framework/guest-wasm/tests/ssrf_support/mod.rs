//! Shared session, socket and MP4 helpers for the loopback proxy tests.

use std::io::{BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::Arc;
use std::time::Duration;

use nativeview_abi::NvModStatus;
use nativeview_codec::{NvDecode, NvEncode};
use nativeview_guest_wasm::policy::{
    Capability, OriginPolicyConfig, OriginPolicyProxy, PermissionStore, PostReplyAction,
    ProxyAction, SVC_VIDEO,
};
use nativeview_video::VideoPlayerConfig;

pub fn policy(origin: &str, dev: bool) -> OriginPolicyProxy {
    policy_in(PermissionStore::in_memory(), origin, dev)
}

pub(super) fn policy_in(store: PermissionStore, origin: &str, dev: bool) -> OriginPolicyProxy {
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
        ProxyAction::Forward { req, post_reply } => Some(Ok((req.into_owned(), post_reply))),
        ProxyAction::Deny(status) => Some(Err(status)),
        ProxyAction::LocalReply { .. } | ProxyAction::CancelNotifications { .. } => None,
    }
    .expect("an external host call must be forwarded or denied")
}

pub fn forward(
    proxy: &OriginPolicyProxy,
    service: u32,
    method: u32,
    body: &[u8],
) -> (Vec<u8>, PostReplyAction) {
    try_forward(proxy, service, method, body).expect("expected a host call")
}

pub(super) fn split_route(route: &str) -> (&str, &str) {
    route
        .strip_prefix("http://")
        .expect("loopback HTTP route")
        .split_once('/')
        .expect("route authority and path")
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
    .expect("encode video player configuration")
}

/// Creates player `sid` for `source_uri` and returns its route address and path.
pub fn video_as(proxy: &OriginPolicyProxy, sid: u32, source_uri: String) -> (SocketAddr, String) {
    let (body, post) = forward(proxy, SVC_VIDEO, 2, &video_config(source_uri));
    let local = VideoPlayerConfig::decode_exact(&body)
        .expect("decode forwarded player configuration")
        .source_uri;
    let _ = proxy.apply_post_reply(&post, 0, &sid.to_le_bytes());
    let (addr, path) = split_route(&local);
    (addr.parse().expect("video proxy address"), format!("/{path}"))
}

pub fn video(proxy: &OriginPolicyProxy, source_uri: String) -> (SocketAddr, String) {
    video_as(proxy, 3, source_uri)
}

pub fn accept(listener: &TcpListener) -> (TcpStream, SocketAddr) {
    listener.set_nonblocking(true).expect("set nonblocking listener");
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    let (socket, addr) = loop {
        match listener.accept() {
            Err(e)
                if e.kind() == std::io::ErrorKind::WouldBlock
                    && std::time::Instant::now() < deadline =>
            {
                std::thread::sleep(Duration::from_millis(5));
            }
            result => break result.expect("upstream request missing"),
        }
    };
    socket.set_nonblocking(false).expect("set blocking upstream");
    socket.set_read_timeout(Some(Duration::from_secs(5))).expect("upstream read timeout");
    (socket, addr)
}

/// Reads one request head from an accepted upstream connection.
pub fn read_head(server: &TcpStream) -> String {
    let mut reader = BufReader::new(server);
    let mut head = String::new();
    while reader.read_line(&mut head).expect("read upstream headers") > 2 {}
    head
}

pub fn request(addr: SocketAddr, head: &str) -> BufReader<TcpStream> {
    let mut stream = TcpStream::connect(addr).expect("connect to loopback proxy");
    stream.set_read_timeout(Some(Duration::from_secs(5))).expect("client read timeout");
    write!(stream, "{head}\r\n\r\n").expect("send request headers");
    BufReader::new(stream)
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
