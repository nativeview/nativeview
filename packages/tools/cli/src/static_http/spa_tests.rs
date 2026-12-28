use std::fs;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::{Arc, RwLock};
use std::thread;

use super::{ensure_html_base_href, serve_spa};

fn spawn_spa_server(root: PathBuf, spa_entry: PathBuf) -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind ephemeral port");
    let addr = listener.local_addr().expect("local_addr");
    let lock = Arc::new(RwLock::new(()));
    thread::spawn(move || {
        serve_spa(listener, root, lock, None, Some(spa_entry));
    });
    addr
}

fn http_get(addr: SocketAddr, target: &str) -> (String, String, Vec<u8>) {
    let mut stream = TcpStream::connect(addr).expect("connect");
    write!(stream, "GET {target} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
        .expect("write request");
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).expect("read response");
    let split = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .expect("header terminator");
    let headers = String::from_utf8(raw[..split].to_vec()).expect("utf8 headers");
    let status = headers.lines().next().unwrap_or("").to_owned();
    let body = raw[split + 4..].to_vec();
    (status, headers, body)
}

#[test]
fn spa_fallback_injects_base_href_and_serves_nested_routes_with_real_assets() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path().to_path_buf();
    fs::create_dir_all(root.join("pkg")).expect("mkdir pkg");
    let index = root.join("index.html");
    fs::write(
        &index,
        "<!doctype html><html><head><title>App</title></head><body><script type=\"module\">import init from \"./pkg/demo_app.js\";init();</script></body></html>",
    )
    .expect("write index.html");
    fs::write(root.join("pkg/demo_app.js"), "export default function init() {}\n")
        .expect("write js");
    fs::write(root.join("pkg/demo_app_bg.wasm"), b"\0asm\x01\0\0\0").expect("write wasm");

    let addr = spawn_spa_server(root, index);

    // 1. Nested SPA route gets 200 OK with `<base href="/">` so `./pkg/demo_app.js` resolves to `/pkg/demo_app.js`.
    let (status, _, body) = http_get(addr, "/docs/modules/camera");
    assert_eq!(status, "HTTP/1.1 200 OK");
    let html = String::from_utf8(body).expect("utf8 html");
    assert!(html.contains("<base href=\"/\">"), "missing base href: {html}");
    assert!(html.contains("./pkg/demo_app.js"), "{html}");

    // 2. Dotted API document route (e.g. `struct.Camera`) also gets SPA fallback + `<base href="/">`.
    let (status, _, body) = http_get(addr, "/docs/api/nativeview-camera/struct.Camera");
    assert_eq!(status, "HTTP/1.1 200 OK");
    let html = String::from_utf8(body).expect("utf8 html");
    assert!(html.contains("<base href=\"/\">"), "{html}");

    // 3. Real root-resolved JS and WASM assets serve with proper MIME types.
    let (status, headers, body) = http_get(addr, "/pkg/demo_app.js");
    assert_eq!(status, "HTTP/1.1 200 OK");
    assert!(headers.contains("application/javascript"), "{headers}");
    assert!(String::from_utf8_lossy(&body).contains("export default function init"));

    let (status, headers, body) = http_get(addr, "/pkg/demo_app_bg.wasm");
    assert_eq!(status, "HTTP/1.1 200 OK");
    assert!(headers.contains("application/wasm"), "{headers}");
    assert_eq!(body, b"\0asm\x01\0\0\0");

    // 4. Missing static asset under a nested path returns 404 (never falls back to HTML).
    let (status, _, _) = http_get(addr, "/docs/modules/pkg/demo_app.js");
    assert_eq!(status, "HTTP/1.1 404 Not Found");
}

#[test]
fn spa_fallback_preserves_existing_base_and_supports_subpath_entries() {
    let existing = "<!doctype html><html><head><base href=\"/custom/\"><title>App</title></head><body></body></html>";
    assert_eq!(ensure_html_base_href(existing, "/"), existing);

    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path().to_path_buf();
    fs::create_dir_all(root.join("app/pkg")).expect("mkdir app/pkg");
    let entry = root.join("app/index.html");
    fs::write(&entry, "<!doctype html><html><head><title>Sub</title></head><body></body></html>")
        .expect("write sub index");
    let addr = spawn_spa_server(root, entry);

    let (status, _, body) = http_get(addr, "/app/settings/profile");
    assert_eq!(status, "HTTP/1.1 200 OK");
    let html = String::from_utf8(body).expect("utf8 html");
    assert!(html.contains("<base href=\"/app/\">"), "{html}");
}

#[test]
fn subpath_preview_deployment_resolves_nested_spa_route_and_relative_assets() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path().to_path_buf();
    fs::create_dir_all(root.join("preview/pkg")).expect("mkdir preview/pkg");
    let entry = root.join("preview/index.html");
    // Portable scaffolded/packed HTML with NO hardcoded `<base href="/">` and relative `./pkg/...`.
    fs::write(
        &entry,
        "<!doctype html><html><head><title>Preview</title></head><body><script type=\"module\">import init from \"./pkg/demo_app.js\";init();</script></body></html>",
    )
    .expect("write preview index");
    fs::write(root.join("preview/pkg/demo_app.js"), "export default function init() {}\n")
        .expect("write preview js");

    let addr = spawn_spa_server(root, entry);

    let (status, _, body) = http_get(addr, "/preview/docs/modules/camera");
    assert_eq!(status, "HTTP/1.1 200 OK");
    let html = String::from_utf8(body).expect("utf8 html");
    assert!(
        html.contains("<base href=\"/preview/\">"),
        "nested subpath SPA route must get its deployment-prefix base href: {html}"
    );
    assert!(html.contains("./pkg/demo_app.js"), "{html}");

    let (status, headers, _) = http_get(addr, "/preview/pkg/demo_app.js");
    assert_eq!(status, "HTTP/1.1 200 OK");
    assert!(headers.contains("application/javascript"), "{headers}");

    let (status, _, _) = http_get(addr, "/preview/docs/modules/pkg/demo_app.js");
    assert_eq!(status, "HTTP/1.1 404 Not Found");
}
