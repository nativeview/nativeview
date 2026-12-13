use std::fs;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::Path;
use std::sync::{Arc, RwLock};
use std::thread;

use nativeview_tables::client_hints::{
    SSR_ACCEPT_CH_HEADER, SSR_CRITICAL_CH_HEADER, SSR_VARY_HEADER,
};
use nativeview_web_pack::dictionary::{available_dictionary_header, decode_dcb};
use nativeview_web_pack::wasm_opt::WasmOptOptions;
use nativeview_web_pack::{BundleInput, PackOptions, pack_web_bundle};

use super::*;

#[test]
fn paths_are_percent_decoded_contained_and_mounts_fall_back_to_the_root() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let (root, app) = (tmp.path().join("root"), tmp.path().join("app-assets"));
    fs::create_dir_all(root.join("assets")).expect("root");
    fs::create_dir_all(app.join("icons")).expect("app");
    fs::write(root.join("index.html"), "idx").expect("index");
    fs::write(root.join("assets/shell.png"), "shell").expect("shell asset");
    fs::write(app.join("icons/a b.png"), "app").expect("app asset");
    fs::write(tmp.path().join("secret.txt"), "secret").expect("secret");
    let mounts = vec![("/assets/".to_owned(), app.clone())];

    let hit = |p: &str| resolve_request(&root, &mounts, p);
    assert_eq!(hit("/assets/icons/a%20b.png"), ("200 OK", Some(app.join("icons/a b.png"))));
    assert_eq!(hit("/assets/shell.png"), ("200 OK", Some(root.join("assets/shell.png"))));
    assert_eq!(hit("/"), ("200 OK", Some(root.join("index.html"))));
    for escape in [
        "/assets/../secret.txt",
        "/assets/%2e%2e/secret.txt",
        "/assets/..%2Fsecret.txt",
        "/%2e%2e/secret.txt",
        "/assets/icons%2Fa%20b.png",
        "/assets/a%5Cb",
        "/assets/a%00b",
        "/assets/%zz",
        "/assets/%ff",
    ] {
        let (status, file) = hit(escape);
        assert_eq!(status, "404 Not Found", "{escape}");
        assert!(file.is_none(), "{escape}");
    }
    assert_eq!(resolve_static_file(&root, "/assets/missing.png").0, "404 Not Found");
}

#[test]
fn html_responses_emit_mdn_client_hints_headers() {
    let headers = format_response_headers("200 OK", "text/html; charset=utf-8", 128);
    assert!(headers.contains(&format!("Accept-CH: {SSR_ACCEPT_CH_HEADER}\r\n")));
    assert!(headers.contains(&format!("Critical-CH: {SSR_CRITICAL_CH_HEADER}\r\n")));
    assert!(headers.contains(&format!("Vary: {SSR_VARY_HEADER}\r\n")));
    assert!(headers.contains("Content-Length: 128\r\n"));
}

#[test]
fn machine_readable_docs_are_served_as_text() {
    assert_eq!(mime_type_for(Path::new("docs/modules.md")), "text/markdown; charset=utf-8");
    assert_eq!(mime_type_for(Path::new("llms-full.txt")), "text/plain; charset=utf-8");
    assert_eq!(mime_type_for(Path::new("docs/modules.json")), "application/json; charset=utf-8");
    assert_eq!(mime_type_for(Path::new("blob.bin")), "application/octet-stream");
}

#[test]
fn non_html_responses_omit_client_hints_headers() {
    for mime in [
        "application/javascript; charset=utf-8",
        "application/wasm",
        "text/css; charset=utf-8",
    ] {
        let headers = format_response_headers("200 OK", mime, 64);
        assert!(!headers.contains("Accept-CH:"));
        assert!(!headers.contains("Critical-CH:"));
        assert!(!headers.contains("Vary:"));
    }
}

struct HttpResponse {
    status_line: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl HttpResponse {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

fn spawn_test_server(root: &Path, mode: ServeMode) -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind ephemeral port");
    let addr = listener.local_addr().expect("local_addr");
    let root = root.to_path_buf();
    let lock = Arc::new(RwLock::new(()));
    thread::spawn(move || {
        serve_with_mode(listener, root, Vec::new(), lock, None, mode);
    });
    addr
}

fn send_http_get(addr: SocketAddr, path: &str, extra_headers: &[(&str, &str)]) -> HttpResponse {
    let mut stream = TcpStream::connect(addr).expect("connect");
    let mut req = format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1\r\n");
    for &(k, v) in extra_headers {
        req.push_str(&format!("{k}: {v}\r\n"));
    }
    req.push_str("Connection: close\r\n\r\n");
    stream.write_all(req.as_bytes()).expect("write request");

    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).expect("read response");
    let split = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .expect("header/body separator");
    let header_text = std::str::from_utf8(&raw[..split]).expect("utf8 headers");
    let mut lines = header_text.split("\r\n");
    let status_line = lines.next().expect("status line").to_owned();
    let mut headers = Vec::new();
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            headers.push((k.trim().to_owned(), v.trim().to_owned()));
        }
    }
    HttpResponse {
        status_line,
        headers,
        body: raw[split + 4..].to_vec(),
    }
}

fn synthetic_wasm(len: usize, seed: u64) -> Vec<u8> {
    let mut out = Vec::with_capacity(len);
    out.extend_from_slice(&[0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00]);
    let mut s = seed;
    while out.len() < len {
        s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        out.push((s >> 56) as u8);
    }
    out
}

#[test]
fn release_mode_serves_br_gz_dcb_304_immutable_use_as_dictionary_and_early_hints() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let src = tmp.path().join("src");
    let history = tmp.path().join("dict-history");
    let dist_v1 = tmp.path().join("dist-v1");
    let dist_v2 = tmp.path().join("dist-v2");
    fs::create_dir_all(&src).expect("mkdir src");

    let entry_js = src.join("app.js");
    fs::write(
        &entry_js,
        "export default function boot(){ return new URL('app_bg.wasm', import.meta.url); }\n",
    )
    .expect("write js");

    let wasm_src = src.join("app_bg.wasm");
    let v1_bytes = synthetic_wasm(24 * 1024, 0x1234_5678);
    fs::write(&wasm_src, &v1_bytes).expect("write v1 wasm");

    let make_opts = |out: PathBuf| {
        let mut opts = PackOptions::release(out);
        opts.wasm_opt = WasmOptOptions {
            sort_funcs: false,
            run_wasm_opt: false,
            strict_tools: false,
            ..Default::default()
        };
        opts.dictionary_history_dir = Some(history.clone());
        opts
    };

    let input = BundleInput::single_wasm_bindgen(entry_js, wasm_src.clone());
    pack_web_bundle(&input, &make_opts(dist_v1)).expect("pack v1");

    let mut v2_bytes = v1_bytes.clone();
    for (i, b) in v2_bytes[4096..4608].iter_mut().enumerate() {
        *b = b.wrapping_add((i as u8).wrapping_mul(9).wrapping_add(5));
    }
    fs::write(&wasm_src, &v2_bytes).expect("write v2 wasm");

    let packed = pack_web_bundle(&input, &make_opts(dist_v2.clone())).expect("pack v2");
    fs::write(
        dist_v2.join("index.html"),
        "<!doctype html><html><head><title>App</title></head><body>ok</body></html>\n",
    )
    .expect("write index.html");

    let addr = spawn_test_server(&dist_v2, ServeMode::Release);
    let wasm_path = format!("/{}", packed.manifest.wasm.as_ref().expect("wasm").path);
    let js_path = format!("/{}", packed.manifest.entry.path);
    let expected_link = packed.manifest.early_hints_link_header("/");
    let expected_uad = packed
        .manifest
        .use_as_dictionary_header("/")
        .expect("use-as-dictionary");

    // 1. HTML: must-revalidate, strong ETag, Early Hints Link, Vary, then 304 on If-None-Match.
    let html_resp = send_http_get(addr, "/", &[]);
    assert_eq!(html_resp.status_line, "HTTP/1.1 200 OK");
    assert_eq!(
        html_resp.header("Cache-Control"),
        Some("public, max-age=0, must-revalidate")
    );
    assert_eq!(html_resp.header("Link"), Some(expected_link.as_str()));
    assert!(
        html_resp
            .header("Vary")
            .is_some_and(|v| v.contains("Accept-Encoding") && v.contains("Available-Dictionary"))
    );
    let html_etag = html_resp.header("ETag").expect("html ETag").to_owned();
    assert!(html_etag.starts_with('"') && html_etag.ends_with('"'));

    let not_mod = send_http_get(addr, "/", &[("If-None-Match", &html_etag)]);
    assert_eq!(not_mod.status_line, "HTTP/1.1 304 Not Modified");
    assert!(not_mod.body.is_empty());
    assert_eq!(not_mod.header("ETag"), Some(html_etag.as_str()));
    assert_eq!(not_mod.header("Link"), Some(expected_link.as_str()));

    // 2. Hashed JS asset: immutable caching + .br + .gz + raw fallback.
    let js_br = send_http_get(addr, &js_path, &[("Accept-Encoding", "gzip, br")]);
    assert_eq!(js_br.status_line, "HTTP/1.1 200 OK");
    assert_eq!(js_br.header("Content-Encoding"), Some("br"));
    assert_eq!(
        js_br.header("Cache-Control"),
        Some("public, max-age=31536000, immutable")
    );
    assert_eq!(
        js_br.header("Vary"),
        Some("Accept-Encoding, Available-Dictionary")
    );
    assert_eq!(
        js_br.body,
        fs::read(dist_v2.join(format!("{}.br", packed.manifest.entry.path))).expect("js.br")
    );

    let js_gz = send_http_get(addr, &js_path, &[("Accept-Encoding", "gzip")]);
    assert_eq!(js_gz.status_line, "HTTP/1.1 200 OK");
    assert_eq!(js_gz.header("Content-Encoding"), Some("gzip"));
    assert_eq!(
        js_gz.body,
        fs::read(dist_v2.join(format!("{}.gz", packed.manifest.entry.path))).expect("js.gz")
    );

    let js_raw = send_http_get(addr, &js_path, &[]);
    assert_eq!(js_raw.status_line, "HTTP/1.1 200 OK");
    assert_eq!(js_raw.header("Content-Encoding"), None);
    assert_eq!(
        js_raw.body,
        fs::read(dist_v2.join(&packed.manifest.entry.path)).expect("raw js")
    );

    // 3. WASM with RFC 9842 `Accept-Encoding: dcb, br` + `Available-Dictionary` serves `.dcb`
    //    delta + `Use-As-Dictionary` header, and decompresses bit-exact to v2!
    let avail_dict = available_dictionary_header(&v1_bytes);
    let wasm_dcb = send_http_get(
        addr,
        &wasm_path,
        &[
            ("Accept-Encoding", "dcb, br, gzip"),
            ("Available-Dictionary", &avail_dict),
        ],
    );
    assert_eq!(wasm_dcb.status_line, "HTTP/1.1 200 OK");
    assert_eq!(wasm_dcb.header("Content-Encoding"), Some("dcb"));
    assert_eq!(
        wasm_dcb.header("Cache-Control"),
        Some("public, max-age=31536000, immutable")
    );
    assert_eq!(
        wasm_dcb.header("Use-As-Dictionary"),
        Some(expected_uad.as_str())
    );
    assert_eq!(
        wasm_dcb.header("Vary"),
        Some("Accept-Encoding, Available-Dictionary")
    );
    let decoded_v2 = decode_dcb(&wasm_dcb.body, &v1_bytes).expect("decode served .dcb");
    assert_eq!(decoded_v2, v2_bytes);

    // 4. WASM with unknown dictionary falls back cleanly to `.br`.
    let unknown_dict = available_dictionary_header(b"unknown-dict");
    let wasm_fallback_br = send_http_get(
        addr,
        &wasm_path,
        &[
            ("Accept-Encoding", "dcb, br"),
            ("Available-Dictionary", &unknown_dict),
        ],
    );
    assert_eq!(wasm_fallback_br.header("Content-Encoding"), Some("br"));
    assert_eq!(
        wasm_fallback_br.header("Use-As-Dictionary"),
        Some(expected_uad.as_str())
    );

    // 5. Dev mode stays `no-store` and raw.
    let dev_addr = spawn_test_server(&dist_v2, ServeMode::Dev);
    let dev_resp = send_http_get(dev_addr, &js_path, &[("Accept-Encoding", "br, gzip")]);
    assert_eq!(dev_resp.header("Cache-Control"), Some("no-store"));
    assert_eq!(dev_resp.header("Content-Encoding"), None);
}
