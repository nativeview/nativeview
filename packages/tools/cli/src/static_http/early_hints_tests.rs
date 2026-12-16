use std::collections::BTreeMap;
use std::fs;
use std::io::{Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::path::Path;
use std::sync::{Arc, RwLock};
use std::thread;

use nativeview_web_pack::manifest_json::encode_asset_manifest;
use nativeview_web_delivery::manifest::{ASSET_MANIFEST_SCHEMA_VERSION, AssetManifest, AssetRecord};

use super::{ServeMode, serve_with_mode};

struct RawHttpResponse {
    status_line: String,
    headers: Vec<(String, String)>,
    early_hints: Vec<Vec<(String, String)>>,
    body: Vec<u8>,
}

impl RawHttpResponse {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

fn spawn_release_server(root: &Path) -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind ephemeral port");
    let addr = listener.local_addr().expect("local_addr");
    let root = root.to_path_buf();
    let lock = Arc::new(RwLock::new(()));
    thread::spawn(move || {
        serve_with_mode(listener, root, Vec::new(), lock, None, ServeMode::Release);
    });
    addr
}

fn parse_header_block(raw: &[u8]) -> (String, Vec<(String, String)>) {
    let text = std::str::from_utf8(raw).expect("utf8 headers");
    let mut lines = text.split("\r\n");
    let status_line = lines.next().expect("status line").to_owned();
    let mut headers = Vec::new();
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            headers.push((k.trim().to_owned(), v.trim().to_owned()));
        }
    }
    (status_line, headers)
}

fn send_raw_request(addr: SocketAddr, request: &str) -> RawHttpResponse {
    let mut stream = TcpStream::connect(addr).expect("connect");
    stream.write_all(request.as_bytes()).expect("write request");
    let _ = stream.shutdown(Shutdown::Write);

    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).expect("read response");
    let mut cursor = 0usize;
    let mut early_hints = Vec::new();
    loop {
        let rem = &raw[cursor..];
        let split = rem
            .windows(4)
            .position(|w| w == b"\r\n\r\n")
            .expect("header/body separator");
        let (status_line, headers) = parse_header_block(&rem[..split]);
        cursor += split + 4;
        if status_line.starts_with("HTTP/1.1 103 ") {
            early_hints.push(headers);
            continue;
        }
        return RawHttpResponse {
            status_line,
            headers,
            early_hints,
            body: raw[cursor..].to_vec(),
        };
    }
}

fn setup_release_fixture(root: &Path) {
    fs::create_dir_all(root.join("assets")).expect("assets dir");
    fs::write(root.join("index.html"), "<!doctype html><html><body>ok</body></html>")
        .expect("index.html");
    fs::write(root.join("404.html"), "<!doctype html><html><body>not found</body></html>")
        .expect("404.html");
    fs::write(root.join("assets/app.112233445566.js"), "export default 1;\n").expect("js");
    let manifest = AssetManifest {
        schema_version: ASSET_MANIFEST_SCHEMA_VERSION,
        entry: AssetRecord {
            path: "assets/app.112233445566.js".to_owned(),
            hash: "112233445566".to_owned(),
            raw_bytes: 18,
            gz_bytes: None,
            br_bytes: None,
            integrity: None,
        },
        chunks: Vec::new(),
        wasm: None,
        wasm_chunks: BTreeMap::new(),
        assets: BTreeMap::new(),
        dictionaries: Vec::new(),
        fonts: Vec::new(),
    };
    fs::write(
        root.join("assets.manifest.json"),
        encode_asset_manifest(&manifest).expect("manifest json"),
    )
    .expect("manifest");
}

#[test]
fn early_hints_skipped_for_head_http09_http10_and_404_html_omits_link_header() {
    let tmp = tempfile::tempdir().expect("tempdir");
    setup_release_fixture(tmp.path());
    let addr = spawn_release_server(tmp.path());

    // 1. GET HTTP/1.1 on 200 OK HTML emits 103 Early Hints and final Link header.
    let get_11 = send_raw_request(addr, "GET / HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n");
    assert_eq!(get_11.status_line, "HTTP/1.1 200 OK");
    assert_eq!(get_11.early_hints.len(), 1);
    assert!(get_11.header("Link").is_some());

    // 2. HEAD HTTP/1.1 on 200 OK HTML must NOT emit 103 Early Hints (keeps final Link, empty body).
    let head_11 = send_raw_request(addr, "HEAD / HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n");
    assert_eq!(head_11.status_line, "HTTP/1.1 200 OK");
    assert!(head_11.early_hints.is_empty(), "HEAD must not emit 103 Early Hints");
    assert!(head_11.header("Link").is_some());
    assert!(head_11.body.is_empty());

    // 3. Versionless HTTP/0.9 (`GET /\r\n`) must NOT be treated as HTTP/1.1 and must NOT emit 103.
    let get_09 = send_raw_request(addr, "GET /\r\n\r\n");
    assert_eq!(get_09.status_line, "HTTP/1.1 200 OK");
    assert!(get_09.early_hints.is_empty(), "HTTP/0.9 must not emit 103 Early Hints");

    // 4. HTTP/1.0 must NOT emit 103 Early Hints.
    let get_10 = send_raw_request(addr, "GET / HTTP/1.0\r\nHost: 127.0.0.1\r\n\r\n");
    assert_eq!(get_10.status_line, "HTTP/1.1 200 OK");
    assert!(get_10.early_hints.is_empty(), "HTTP/1.0 must not emit 103 Early Hints");

    // 5. 404.html error response must NOT emit 103 Early Hints or Link preload headers.
    let not_found = send_raw_request(
        addr,
        "GET /does-not-exist HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
    );
    assert_eq!(not_found.status_line, "HTTP/1.1 404 Not Found");
    assert!(not_found.early_hints.is_empty(), "404.html must not emit 103 Early Hints");
    assert_eq!(not_found.header("Link"), None, "404.html must not emit Link preload headers");
}
