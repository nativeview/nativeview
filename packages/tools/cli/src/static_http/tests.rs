use std::fs;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::Path;
use std::sync::{Arc, RwLock};
use std::thread;

use nativeview_tables::client_hints::{
    SSR_ACCEPT_CH_HEADER, SSR_CRITICAL_CH_HEADER, SSR_VARY_HEADER,
};
use nativeview_web_pack::manifest_json::encode_asset_manifest;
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
    early_hints: Vec<Vec<(String, String)>>,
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
    send_http_get_with_version(addr, "HTTP/1.1", path, extra_headers)
}

fn send_http_get_with_version(
    addr: SocketAddr,
    version: &str,
    path: &str,
    extra_headers: &[(&str, &str)],
) -> HttpResponse {
    let mut stream = TcpStream::connect(addr).expect("connect");
    let mut req = format!("GET {path} {version}\r\nHost: 127.0.0.1\r\n");
    for &(k, v) in extra_headers {
        req.push_str(&format!("{k}: {v}\r\n"));
    }
    req.push_str("Connection: close\r\n\r\n");
    stream.write_all(req.as_bytes()).expect("write request");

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
        return HttpResponse {
            status_line,
            headers,
            early_hints,
            body: raw[cursor..].to_vec(),
        };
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

    // 1. HTML: 103 Early Hints interim response before 200 OK, must-revalidate, strong ETag,
    //    Early Hints Link, Vary, then clean 304 (no 103) on If-None-Match, and no 103 on HTTP/1.0.
    let html_resp = send_http_get(addr, "/", &[]);
    assert_eq!(html_resp.status_line, "HTTP/1.1 200 OK");
    assert_eq!(html_resp.early_hints.len(), 1, "expected 103 Early Hints before 200 OK");
    assert_eq!(
        html_resp.early_hints[0]
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case("link"))
            .map(|(_, v)| v.as_str()),
        Some(expected_link.as_str())
    );
    assert_eq!(html_resp.header("Cache-Control"), Some("public, max-age=0, must-revalidate"));
    assert_eq!(html_resp.header("Link"), Some(expected_link.as_str()));
    assert!(html_resp
        .header("Vary")
        .is_some_and(|v| v.contains("Accept-Encoding") && v.contains("Available-Dictionary")));
    let html_etag = html_resp.header("ETag").expect("html ETag").to_owned();
    assert!(html_etag.starts_with('"') && html_etag.ends_with('"'));

    let http10_resp = send_http_get_with_version(addr, "HTTP/1.0", "/", &[]);
    assert_eq!(http10_resp.status_line, "HTTP/1.1 200 OK");
    assert!(http10_resp.early_hints.is_empty(), "HTTP/1.0 must not receive 103 Early Hints");

    let not_mod = send_http_get(addr, "/", &[("If-None-Match", &html_etag)]);
    assert_eq!(not_mod.status_line, "HTTP/1.1 304 Not Modified");
    assert!(not_mod.early_hints.is_empty(), "304 must not emit 103 Early Hints");
    assert!(not_mod.body.is_empty());
    assert_eq!(not_mod.header("Content-Length"), None);
    assert_eq!(not_mod.header("ETag"), Some(html_etag.as_str()));
    assert_eq!(not_mod.header("Link"), Some(expected_link.as_str()));

    // 2. Hashed JS asset: immutable caching + .br + .gz + raw fallback (no 103 Early Hints).
    let js_br = send_http_get(addr, &js_path, &[("Accept-Encoding", "gzip, br")]);
    assert_eq!(js_br.status_line, "HTTP/1.1 200 OK");
    assert!(js_br.early_hints.is_empty());
    assert_eq!(js_br.header("Content-Encoding"), Some("br"));
    assert_eq!(js_br.header("Cache-Control"), Some("public, max-age=31536000, immutable"));
    assert_eq!(js_br.header("Vary"), Some("Accept-Encoding, Available-Dictionary"));
    assert_eq!(js_br.body, fs::read(dist_v2.join(format!("{}.br", packed.manifest.entry.path))).expect("js.br"));

    let js_gz = send_http_get(addr, &js_path, &[("Accept-Encoding", "gzip")]);
    assert_eq!(js_gz.status_line, "HTTP/1.1 200 OK");
    assert_eq!(js_gz.header("Content-Encoding"), Some("gzip"));
    assert_eq!(js_gz.body, fs::read(dist_v2.join(format!("{}.gz", packed.manifest.entry.path))).expect("js.gz"));

    let js_raw = send_http_get(addr, &js_path, &[]);
    assert_eq!(js_raw.status_line, "HTTP/1.1 200 OK");
    assert_eq!(js_raw.header("Content-Encoding"), None);
    assert_eq!(js_raw.body, fs::read(dist_v2.join(&packed.manifest.entry.path)).expect("raw js"));

    // 3. WASM with RFC 9842 `Accept-Encoding: dcb, br` + `Available-Dictionary` serves `.dcb`
    //    delta + `Use-As-Dictionary` header, and decompresses bit-exact to v2!
    let avail_dict = available_dictionary_header(&v1_bytes);
    let wasm_dcb = send_http_get(
        addr,
        &wasm_path,
        &[("Accept-Encoding", "dcb, br, gzip"), ("Available-Dictionary", &avail_dict)],
    );
    assert_eq!(wasm_dcb.status_line, "HTTP/1.1 200 OK");
    assert_eq!(wasm_dcb.header("Content-Encoding"), Some("dcb"));
    assert_eq!(wasm_dcb.header("Cache-Control"), Some("public, max-age=31536000, immutable"));
    assert_eq!(wasm_dcb.header("Use-As-Dictionary"), Some(expected_uad.as_str()));
    assert_eq!(wasm_dcb.header("Vary"), Some("Accept-Encoding, Available-Dictionary"));
    let decoded_v2 = decode_dcb(&wasm_dcb.body, &v1_bytes).expect("decode served .dcb");
    assert_eq!(decoded_v2, v2_bytes);

    // 4. WASM with unknown dictionary falls back cleanly to `.br`.
    let unknown_dict = available_dictionary_header(b"unknown-dict");
    let wasm_fallback_br = send_http_get(
        addr,
        &wasm_path,
        &[("Accept-Encoding", "dcb, br"), ("Available-Dictionary", &unknown_dict)],
    );
    assert_eq!(wasm_fallback_br.header("Content-Encoding"), Some("br"));
    assert_eq!(wasm_fallback_br.header("Use-As-Dictionary"), Some(expected_uad.as_str()));

    // 5. Dev mode stays `no-store` and raw.
    let dev_addr = spawn_test_server(&dist_v2, ServeMode::Dev);
    let dev_resp = send_http_get(dev_addr, &js_path, &[("Accept-Encoding", "br, gzip")]);
    assert_eq!(dev_resp.header("Cache-Control"), Some("no-store"));
    assert_eq!(dev_resp.header("Content-Encoding"), None);
}

fn make_test_manifest(
    entry_path: &str,
    wasm_path: &str,
    wasm_hash: &str,
    wasm_raw_len: usize,
    dict_sha256: String,
    dcb_path: String,
    dcb_bytes: u64,
) -> nativeview_web_delivery::manifest::AssetManifest {
    use nativeview_web_delivery::manifest::{AssetManifest, AssetRecord, DictionaryRecord};
    AssetManifest {
        schema_version: 1,
        entry: AssetRecord {
            path: entry_path.to_owned(),
            hash: "112233445566".to_owned(),
            raw_bytes: 10,
            gz_bytes: None,
            br_bytes: None,
            integrity: None,
        },
        chunks: Vec::new(),
        wasm: Some(AssetRecord {
            path: wasm_path.to_owned(),
            hash: wasm_hash.to_owned(),
            raw_bytes: wasm_raw_len as u64,
            gz_bytes: None,
            br_bytes: None,
            integrity: None,
        }),
        wasm_chunks: std::collections::BTreeMap::new(),
        assets: std::collections::BTreeMap::new(),
        dictionaries: vec![DictionaryRecord { dict_sha256, dcb_path, dcb_bytes }],
        fonts: Vec::new(),
    }
}

#[test]
fn dcb_path_traversal_is_rejected_and_falls_back_cleanly() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path().join("dist");
    fs::create_dir_all(root.join("assets")).expect("mkdir assets");
    fs::write(tmp.path().join("secret.txt"), b"TOP-SECRET-OUTSIDE-ROOT").expect("secret");

    let wasm_raw = synthetic_wasm(1024, 0x55);
    let wasm_br = nativeview_web_pack::compress::compress_brotli(&wasm_raw, 6).expect("br");
    let wasm_rel = "assets/app.aabbccddeeff.wasm";
    fs::write(root.join(wasm_rel), &wasm_raw).expect("wasm");
    fs::write(root.join(format!("{wasm_rel}.br")), &wasm_br).expect("wasm.br");

    let dict_bytes = b"prior-wasm-dict";
    let dict_sha = nativeview_web_pack::dictionary::sha256_hex(dict_bytes);
    let avail_dict = available_dictionary_header(dict_bytes);

    let addr = spawn_test_server(&root, ServeMode::Release);
    for evil_path in ["/etc/passwd", "../../secret.txt", "../secret.txt", "assets/../../secret.txt"]
    {
        let manifest = make_test_manifest(
            "assets/app.112233445566.js",
            wasm_rel,
            "aabbccddeeff",
            wasm_raw.len(),
            dict_sha.clone(),
            evil_path.to_owned(),
            99,
        );
        fs::write(root.join("assets.manifest.json"), encode_asset_manifest(&manifest).expect("json"))
            .expect("write manifest");

        let resp = send_http_get(
            addr,
            &format!("/{wasm_rel}"),
            &[
                ("Accept-Encoding", "dcb, br"),
                ("Available-Dictionary", &avail_dict),
            ],
        );
        assert_eq!(resp.status_line, "HTTP/1.1 200 OK", "evil={evil_path}");
        assert_eq!(
            resp.header("Content-Encoding"),
            Some("br"),
            "traversal {evil_path} must fall back to br"
        );
        assert_eq!(resp.body, wasm_br);
    }
}

#[test]
fn release_http_handles_repeated_headers_qvalues_duplicate_dict_and_crlf_sanitization() {
    use release::{CandidateEncoding, encoding_qvalue, parse_rfc9110_qvalue, ranked_encodings};

    // Strict RFC 9110 qvalue parsing.
    assert_eq!(parse_rfc9110_qvalue("0"), Some(0));
    assert_eq!(parse_rfc9110_qvalue("0.000"), Some(0));
    assert_eq!(parse_rfc9110_qvalue("0.5"), Some(500));
    assert_eq!(parse_rfc9110_qvalue("0.025"), Some(25));
    assert_eq!(parse_rfc9110_qvalue("1"), Some(1000));
    assert_eq!(parse_rfc9110_qvalue("1.000"), Some(1000));
    for bad in ["NaN", "abc", "-0.5", "1.5", "1.001", "0.1234", "inf", ""] {
        assert_eq!(parse_rfc9110_qvalue(bad), None, "bad qvalue: {bad}");
    }

    // Explicit q=0 overrides duplicate listing; invalid qvalues are rejected; ranking honors q then dcb > br > gzip.
    assert_eq!(encoding_qvalue("br, br;q=0", "br"), None);
    assert_eq!(encoding_qvalue("br;q=0, br;q=1", "br"), None);
    assert_eq!(encoding_qvalue("br;q=NaN, br;q=abc", "br"), None);
    assert_eq!(
        ranked_encodings("gzip;q=1.0, br;q=0.5, dcb;q=0.2"),
        vec![CandidateEncoding::Gzip, CandidateEncoding::Br, CandidateEncoding::Dcb]
    );
    assert_eq!(
        ranked_encodings("gzip;q=0.8, br;q=0.8, dcb;q=0.8"),
        vec![CandidateEncoding::Dcb, CandidateEncoding::Br, CandidateEncoding::Gzip]
    );

    // Live HTTP test: repeated Accept-Encoding / If-None-Match, duplicate Available-Dictionary,
    // RFC 8941 Item parameters on Available-Dictionary, q-value preference, and CRLF manifest payloads.
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path().join("dist");
    fs::create_dir_all(root.join("assets")).expect("mkdir");
    fs::write(root.join("index.html"), "<!doctype html><html><body>hi</body></html>").expect("html");

    let dict_bytes = b"dict-v1";
    let wasm_raw = synthetic_wasm(2048, 0x77);
    let wasm_br = nativeview_web_pack::compress::compress_brotli(&wasm_raw, 6).expect("br");
    let wasm_gz = nativeview_web_pack::compress::compress_gzip(&wasm_raw, 6).expect("gz");
    let (wasm_dcb, dict_sha) = nativeview_web_pack::dictionary::encode_dcb(&wasm_raw, dict_bytes, 6)
        .expect("dcb");

    let wasm_rel = "assets/app.aabbccddeeff.wasm";
    let dcb_rel = "assets/app.aabbccddeeff.1234567890ab.dcb";
    fs::write(root.join(wasm_rel), &wasm_raw).expect("wasm");
    fs::write(root.join(format!("{wasm_rel}.br")), &wasm_br).expect("br");
    fs::write(root.join(format!("{wasm_rel}.gz")), &wasm_gz).expect("gz");
    fs::write(root.join(dcb_rel), &wasm_dcb).expect("dcb");

    let manifest = make_test_manifest(
        "assets/evil\r\nX-Injected: pwn.js",
        wasm_rel,
        "aabb\r\nX-Bad: 1",
        wasm_raw.len(),
        dict_sha,
        dcb_rel.to_owned(),
        wasm_dcb.len() as u64,
    );
    fs::write(root.join("assets.manifest.json"), encode_asset_manifest(&manifest).expect("json"))
        .expect("manifest");

    let addr = spawn_test_server(&root, ServeMode::Release);
    let avail = available_dictionary_header(dict_bytes);

    // 1. CRLF payloads in manifest never inject raw HTTP/1.1 headers.
    let html_resp = send_http_get(addr, "/", &[]);
    assert_eq!(html_resp.header("X-Injected"), None);
    let html_etag = html_resp.header("ETag").expect("etag").to_owned();

    // 2. Repeated If-None-Match headers are combined (second line matches -> 304 without Content-Length).
    let inm_resp = send_http_get(
        addr,
        "/",
        &[("If-None-Match", "\"other\""), ("If-None-Match", &html_etag)],
    );
    assert_eq!(inm_resp.status_line, "HTTP/1.1 304 Not Modified");
    assert_eq!(inm_resp.header("Content-Length"), None);

    // 3. Repeated Accept-Encoding headers combine; gzip;q=1 beats br;q=0.5.
    let q_resp = send_http_get(
        addr,
        &format!("/{wasm_rel}"),
        &[
            ("Accept-Encoding", "br;q=0.5"),
            ("Accept-Encoding", "gzip;q=1.0"),
        ],
    );
    assert_eq!(q_resp.header("Content-Encoding"), Some("gzip"));
    assert_eq!(q_resp.header("X-Bad"), None);
    assert_eq!(q_resp.header("Use-As-Dictionary"), None);

    // 4. Duplicate Available-Dictionary headers are rejected -> falls back to br.
    let dup_dict = send_http_get(
        addr,
        &format!("/{wasm_rel}"),
        &[
            ("Accept-Encoding", "dcb, br"),
            ("Available-Dictionary", &avail),
            ("Available-Dictionary", &avail),
        ],
    );
    assert_eq!(dup_dict.header("Content-Encoding"), Some("br"));

    // 5. Available-Dictionary with RFC 8941 Item parameters (`;foo=bar`) is accepted.
    let param_dict = send_http_get(
        addr,
        &format!("/{wasm_rel}"),
        &[
            ("Accept-Encoding", "dcb, br"),
            ("Available-Dictionary", &format!("{avail};foo=bar")),
        ],
    );
    assert_eq!(param_dict.header("Content-Encoding"), Some("dcb"));

    // 6. Explicit br;q=0 across repeated Accept-Encoding rejects br and serves raw.
    let q0_resp = send_http_get(
        addr,
        &format!("/{wasm_rel}"),
        &[
            ("Accept-Encoding", "br"),
            ("Accept-Encoding", "br;q=0"),
        ],
    );
    assert_eq!(q0_resp.header("Content-Encoding"), None);
}

#[test]
fn release_mode_resolves_nested_bundle_manifests_for_web_shell_layout() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let src = tmp.path().join("src");
    let history = tmp.path().join("dict-history");
    let root = tmp.path().join("web-shell");
    let bundle_v1 = tmp.path().join("studio-v1");
    let bundle_dir = root.join("pkg/studio");
    fs::create_dir_all(&src).expect("mkdir src");
    fs::create_dir_all(&bundle_dir).expect("mkdir bundle");
    fs::write(
        root.join("index.html"),
        "<!doctype html><html><head><title>Shell</title></head><body>ok</body></html>\n",
    )
    .expect("write shell index.html");

    let entry_js = src.join("nativeview_web_shell.js");
    fs::write(
        &entry_js,
        "export default function boot(){ return new URL('nativeview_web_shell_bg.wasm', import.meta.url); }\n",
    )
    .expect("write js");

    let wasm_src = src.join("nativeview_web_shell_bg.wasm");
    let v1_bytes = synthetic_wasm(16 * 1024, 0x3333_4444);
    fs::write(&wasm_src, &v1_bytes).expect("write v1 wasm");

    let make_opts = |out: PathBuf| {
        let mut opts = PackOptions::release(out);
        opts.assets_subdir = "dist".to_owned();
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
    pack_web_bundle(&input, &make_opts(bundle_v1)).expect("pack v1");

    let mut v2_bytes = v1_bytes.clone();
    for (i, b) in v2_bytes[2048..2560].iter_mut().enumerate() {
        *b = b.wrapping_add((i as u8).wrapping_mul(7).wrapping_add(3));
    }
    fs::write(&wasm_src, &v2_bytes).expect("write v2 wasm");

    let packed = pack_web_bundle(&input, &make_opts(bundle_dir.clone())).expect("pack v2");
    fs::write(bundle_dir.join("manifest.json"), "{}\n").expect("write shell manifest");

    let addr = spawn_test_server(&root, ServeMode::Release);
    let js_url = format!("/pkg/studio/{}", packed.manifest.entry.path);
    let wasm_url = format!("/pkg/studio/{}", packed.manifest.wasm.as_ref().expect("wasm").path);
    let expected_uad = packed
        .manifest
        .use_as_dictionary_header("/pkg/studio")
        .expect("subpath use-as-dictionary");

    // 1. Root HTML revalidates with strong ETag.
    let html = send_http_get(addr, "/", &[]);
    assert_eq!(html.status_line, "HTTP/1.1 200 OK");
    assert_eq!(html.header("Cache-Control"), Some("public, max-age=0, must-revalidate"));
    assert!(html.header("ETag").is_some());

    // 2. Bundle manifest revalidates (not marked immutable).
    let manifest_resp = send_http_get(addr, "/pkg/studio/manifest.json", &[]);
    assert_eq!(manifest_resp.status_line, "HTTP/1.1 200 OK");
    assert_eq!(
        manifest_resp.header("Cache-Control"),
        Some("public, max-age=0, must-revalidate")
    );

    // 3. Nested hashed JS under pkg/studio/dist/ gets immutable caching + brotli.
    let js_resp = send_http_get(addr, &js_url, &[("Accept-Encoding", "br, gzip")]);
    assert_eq!(js_resp.status_line, "HTTP/1.1 200 OK");
    assert_eq!(js_resp.header("Content-Encoding"), Some("br"));
    assert_eq!(
        js_resp.header("Cache-Control"),
        Some("public, max-age=31536000, immutable")
    );

    // 4. Nested hashed WASM gets immutable caching, subpath Use-As-Dictionary, and .dcb delta.
    let avail = available_dictionary_header(&v1_bytes);
    let wasm_dcb = send_http_get(
        addr,
        &wasm_url,
        &[
            ("Accept-Encoding", "dcb, br"),
            ("Available-Dictionary", &avail),
        ],
    );
    assert_eq!(wasm_dcb.status_line, "HTTP/1.1 200 OK");
    assert_eq!(wasm_dcb.header("Content-Encoding"), Some("dcb"));
    assert_eq!(
        wasm_dcb.header("Cache-Control"),
        Some("public, max-age=31536000, immutable")
    );
    assert_eq!(wasm_dcb.header("Use-As-Dictionary"), Some(expected_uad.as_str()));
    assert_eq!(decode_dcb(&wasm_dcb.body, &v1_bytes).expect("decode dcb"), v2_bytes);
}
