//! Integration tests for [`ManifestLoader`], `JsonScanner` parsing, HTML `<link>` fallback,
//! streaming 16 MiB decompression cap, SHA-256 verification, content-addressed cache, and
//! Ed25519 signature verification over a real loopback HTTP server.

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread;

use base64::Engine as _;
use flate2::write::GzEncoder;
use flate2::Compression;
use nativeview_guest_wasm::manifest::{
    canonical_signature_message, decompress_bounded, sha256_hex, verify_ed25519_signature,
    ManifestError, ManifestLoader, ManifestLoaderConfig, NormalizedTargetUrl, TrustTier,
    MAX_WASM_DECOMPRESSED_BYTES,
};
use ring::rand::SystemRandom;
use ring::signature::{Ed25519KeyPair, KeyPair};

struct TestHttpServer {
    addr: String,
    hits: Arc<AtomicUsize>,
    _handle: thread::JoinHandle<()>,
}

impl TestHttpServer {
    fn start(
        max_requests: usize,
        handler: impl Fn(&str, &str) -> (u16, Vec<(String, String)>, Vec<u8>) + Send + Sync + 'static,
    ) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        let port = listener.local_addr().expect("local_addr").port();
        let hits = Arc::new(AtomicUsize::new(0));
        let hits_clone = Arc::clone(&hits);
        let handler = Arc::new(handler);

        let handle = thread::spawn(move || {
            for _ in 0..max_requests {
                let Ok((mut stream, _)) = listener.accept() else {
                    break;
                };
                let mut buf = [0u8; 8192];
                let Ok(n) = stream.read(&mut buf) else {
                    continue;
                };
                if n == 0 {
                    continue;
                }
                hits_clone.fetch_add(1, Ordering::AcqRel);
                let req_text = String::from_utf8_lossy(&buf[..n]);
                let first_line = req_text.lines().next().unwrap_or("");
                let path = first_line.split_whitespace().nth(1).unwrap_or("/");
                let (status, headers, body) = handler(path, &req_text);
                let reason = match status {
                    200 => "OK",
                    302 => "Found",
                    304 => "Not Modified",
                    404 => "Not Found",
                    _ => "Error",
                };
                let mut resp = format!("HTTP/1.1 {status} {reason}\r\nConnection: close\r\n");
                if status != 304 {
                    resp.push_str(&format!("Content-Length: {}\r\n", body.len()));
                }
                for (k, v) in headers {
                    resp.push_str(&format!("{k}: {v}\r\n"));
                }
                resp.push_str("\r\n");
                let _ = stream.write_all(resp.as_bytes());
                if status != 304 {
                    let _ = stream.write_all(&body);
                }
                let _ = stream.flush();
            }
        });

        Self {
            addr: format!("http://127.0.0.1:{port}"),
            hits,
            _handle: handle,
        }
    }
}

#[test]
fn url_normalization_rejects_userinfo_and_insecure_http() {
    assert!(NormalizedTargetUrl::parse("https://user:pass@nativeview.org/docs", false).is_err());
    assert!(NormalizedTargetUrl::parse("http://nativeview.org/docs", false).is_err());
    assert!(NormalizedTargetUrl::parse("http://127.0.0.1:8080/docs", false).is_err());
    let ok_https = NormalizedTargetUrl::parse("https://NativeView.org:443/docs/camera?x=1#sec", false)
        .expect("valid https");
    assert_eq!(ok_https.canonical_origin, "https://nativeview.org");
    assert_eq!(ok_https.route_path, "/docs/camera?x=1");
    assert_eq!(ok_https.path_only(), "/docs/camera");

    let ok_dev = NormalizedTargetUrl::parse("http://127.0.0.1:8080/app", true).expect("dev loopback");
    assert_eq!(ok_dev.canonical_origin, "http://127.0.0.1:8080");
}

#[test]
fn fresh_manifest_is_reused_on_disk_and_reload_revalidates() {
    let wasm = b"\x00asm\x01\x00\x00\x00warm-cache".to_vec();
    let manifest = format!(
        r#"{{"schema_version":1,"app_id":"org.nativeview.test","name":"Warm cache","guest_abi_version":1,
        "routes":[{{"prefix":"/","wasm":{{"url":"/app.wasm","sha256":"{}","size_bytes":{}}}}}]}}"#,
        sha256_hex(&wasm), wasm.len()
    );
    let server = TestHttpServer::start(3, move |path, req| match path {
        "/.well-known/nativeview.json" if req.contains("If-None-Match: \"v1\"") => {
            assert!(req.lines().any(|line| line.eq_ignore_ascii_case("Cache-Control: no-cache")));
            (304, vec![("ETag".into(), "\"v1\"".into())], Vec::new())
        }
        "/.well-known/nativeview.json" => (
            200,
            vec![
                ("Cache-Control".into(), "max-age=600".into()),
                ("Age".into(), "5".into()),
                ("Vary".into(), "Accept-Encoding".into()),
                ("ETag".into(), "\"v1\"".into()),
            ],
            manifest.as_bytes().to_vec(),
        ),
        "/app.wasm" => (200, vec![], wasm.clone()),
        _ => (404, vec![], Vec::new()),
    });
    let dir = tempfile::tempdir().unwrap();
    let make_loader = || ManifestLoader::new(ManifestLoaderConfig {
        allow_local_dev: true,
        cache_dir: Some(dir.path().to_path_buf()),
        ..ManifestLoaderConfig::default()
    });
    let url = format!("{}/docs", server.addr);
    assert!(!make_loader().load_for_url(&url).unwrap().cache_hit);
    assert!(make_loader().load_for_url(&url).unwrap().cache_hit);
    assert_eq!(server.hits.load(Ordering::Acquire), 2);
    assert!(make_loader()
        .load_for_url_cancellable(&url, &AtomicBool::new(false), true)
        .unwrap()
        .cache_hit);
    assert_eq!(server.hits.load(Ordering::Acquire), 3);
}

#[test]
fn well_known_manifest_gzip_wasm_etag_and_content_addressed_cache() {
    let wasm_payload = b"\x00asm\x01\x00\x00\x00test-guest-wasm-payload".to_vec();
    let wasm_sha = sha256_hex(&wasm_payload);
    let wasm_len = wasm_payload.len();

    let mut gz = GzEncoder::new(Vec::new(), Compression::default());
    gz.write_all(&wasm_payload).expect("gzip write");
    let wasm_gz = gz.finish().expect("gzip finish");

    let manifest_json = format!(
        r#"{{
            "schema_version": 1,
            "app_id": "org.nativeview.test",
            "name": "Test App",
            "guest_abi_version": 1,
            "table_schema_hash": "0x1234",
            "asset_base": "https://nativeview.org/",
            "routes": [
                {{
                    "prefix": "/studio",
                    "wasm": {{
                        "url": "/companion/studio.wasm",
                        "sha256": "{wasm_sha}",
                        "size_bytes": {wasm_len}
                    }}
                }},
                {{
                    "prefix": "/",
                    "wasm": {{
                        "url": "/companion/root.wasm",
                        "sha256": "{wasm_sha}",
                        "size_bytes": {wasm_len}
                    }}
                }}
            ],
            "required_modules": ["haptics"],
            "optional_modules": ["camera"],
            "permissions": {{
                "camera": "Scan QR codes",
                "http": ["https://nativeview.org"]
            }}
        }}"#
    );

    let srv = TestHttpServer::start(4, move |path, req| match path {
        "/.well-known/nativeview.json" => {
            if req.contains("If-None-Match: \"v1\"") {
                (304, vec![], Vec::new())
            } else {
                (
                    200,
                    vec![
                        ("Content-Type".into(), "application/json".into()),
                        ("ETag".into(), "\"v1\"".into()),
                    ],
                    manifest_json.as_bytes().to_vec(),
                )
            }
        }
        "/companion/studio.wasm" => (
            200,
            vec![
                ("Content-Type".into(), "application/wasm".into()),
                ("Content-Encoding".into(), "gzip".into()),
            ],
            wasm_gz.clone(),
        ),
        _ => (404, vec![], Vec::new()),
    });

    let cache_dir = tempfile::tempdir().expect("cache dir");
    let loader = ManifestLoader::new(ManifestLoaderConfig {
        allow_local_dev: true,
        cache_dir: Some(cache_dir.path().to_path_buf()),
        ..ManifestLoaderConfig::default()
    });

    let target = format!("{}/studio/editor", srv.addr);
    let first = loader.load_for_url(&target).expect("first load");
    assert_eq!(first.route_prefix, "/studio");
    assert_eq!(first.wasm_bytes, wasm_payload);
    assert_eq!(first.sha256, wasm_sha);
    assert_eq!(first.trust_tier, TrustTier::LocalDev);
    assert!(!first.cache_hit);
    assert!(loader.cache().wasm_path(&wasm_sha).unwrap().exists());

    // Second load hits 304 ETag for manifest and content-addressed disk cache for .wasm!
    let hits_before = srv.hits.load(Ordering::Acquire);
    let second = loader.load_for_url(&target).expect("second load");
    assert!(second.cache_hit);
    assert_eq!(second.wasm_bytes, wasm_payload);
    // Only 1 request (manifest 304 revalidation), 0 wasm downloads.
    assert_eq!(srv.hits.load(Ordering::Acquire) - hits_before, 1);
}

#[test]
fn html_link_fallback_discovery_and_sha256_mismatch() {
    let wasm_payload = b"\x00asm\x01\x00\x00\x00hello-link".to_vec();
    let wasm_sha = sha256_hex(&wasm_payload);
    let wasm_len = wasm_payload.len();

    let manifest_ok = format!(
        r#"{{
            "schema_version": 1,
            "app_id": "org.nativeview.link",
            "name": "Link App",
            "guest_abi_version": 1,
            "routes": [{{ "prefix": "/", "wasm": {{ "url": "/app.wasm", "sha256": "{wasm_sha}", "size_bytes": {wasm_len} }} }}]
        }}"#
    );
    let bad_sha = "0".repeat(64);
    let manifest_bad_sha = format!(
        r#"{{
            "schema_version": 1,
            "app_id": "org.nativeview.link",
            "name": "Link App",
            "guest_abi_version": 1,
            "routes": [{{ "prefix": "/", "wasm": {{ "url": "/app.wasm", "sha256": "{bad_sha}", "size_bytes": {wasm_len} }} }}]
        }}"#
    );

    let html = r#"<!doctype html><html><head><link rel="nativeview-manifest" href="/custom/nv.json"></head><body>Hi</body></html>"#;

    let wasm_for_srv = wasm_payload.clone();
    let srv = TestHttpServer::start(8, move |path, _| match path {
        "/.well-known/nativeview.json" => (404, vec![], Vec::new()),
        "/page" => (200, vec![("Content-Type".into(), "text/html".into())], html.as_bytes().to_vec()),
        "/bad" => (
            200,
            vec![("Content-Type".into(), "text/html".into())],
            b"<html><head><link rel=\"nativeview-manifest\" href=\"/custom/bad.json\"></head></html>".to_vec(),
        ),
        "/custom/nv.json" => (200, vec![], manifest_ok.as_bytes().to_vec()),
        "/custom/bad.json" => (200, vec![], manifest_bad_sha.as_bytes().to_vec()),
        "/app.wasm" => (200, vec![], wasm_for_srv.clone()),
        _ => (404, vec![], Vec::new()),
    });

    let loader = ManifestLoader::new(ManifestLoaderConfig {
        allow_local_dev: true,
        ..ManifestLoaderConfig::default()
    });

    let ok = loader.load_for_url(&format!("{}/page", srv.addr)).expect("html link fallback");
    assert_eq!(ok.wasm_bytes, wasm_payload);

    let err = loader
        .load_for_url(&format!("{}/bad", srv.addr))
        .expect_err("sha256 mismatch must fail");
    assert!(matches!(err, ManifestError::Sha256Mismatch { .. }));
}

#[test]
fn streaming_decompression_rejects_16mib_bomb() {
    // 17 MiB of zeros compresses down to ~17 KiB gzip, exercising the streaming decompression cap.
    let bomb_plain = vec![0u8; MAX_WASM_DECOMPRESSED_BYTES + 1024 * 1024];
    let mut gz = GzEncoder::new(Vec::new(), Compression::best());
    gz.write_all(&bomb_plain).expect("compress bomb");
    let compressed = gz.finish().expect("finish bomb");
    assert!(compressed.len() < 64 * 1024);

    let err = decompress_bounded(&compressed, Some("gzip"), MAX_WASM_DECOMPRESSED_BYTES)
        .expect_err("17 MiB gzip bomb must be rejected");
    assert!(matches!(err, ManifestError::WasmTooLarge { .. }));
}

#[test]
fn ed25519_signature_verification_valid_and_invalid() {
    let rng = SystemRandom::new();
    let pkcs8 = Ed25519KeyPair::generate_pkcs8(&rng).expect("keygen");
    let kp = Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).expect("parse keypair");
    let mut pub_key = [0u8; 32];
    pub_key.copy_from_slice(kp.public_key().as_ref());

    let wasm_payload = b"\x00asm\x01\x00\x00\x00signed-guest".to_vec();
    let wasm_sha = sha256_hex(&wasm_payload);
    let wasm_len = wasm_payload.len();

    let srv_port_holder = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = srv_port_holder.local_addr().unwrap().port();
    drop(srv_port_holder);
    let origin = format!("http://127.0.0.1:{port}");

    let msg = canonical_signature_message("org.nativeview.signed", &origin, "/", &wasm_sha);
    let sig = kp.sign(&msg);
    let sig_b64 = base64::engine::general_purpose::STANDARD.encode(sig.as_ref());

    // Direct verifier checks.
    assert!(verify_ed25519_signature(
        &pub_key,
        &sig_b64,
        "org.nativeview.signed",
        &origin,
        "/",
        &wasm_sha,
    )
    .is_ok());

    // Tampered route_prefix fails.
    assert!(matches!(
        verify_ed25519_signature(
            &pub_key,
            &sig_b64,
            "org.nativeview.signed",
            &origin,
            "/tampered",
            &wasm_sha,
        ),
        Err(ManifestError::SignatureInvalid(_))
    ));

    // End-to-end pinned-origin loader test with valid vs tampered signature.
    let manifest_signed = format!(
        r#"{{
            "schema_version": 1,
            "app_id": "org.nativeview.signed",
            "name": "Signed",
            "guest_abi_version": 1,
            "routes": [{{ "prefix": "/", "wasm": {{ "url": "/app.wasm", "sha256": "{wasm_sha}", "size_bytes": {wasm_len}, "ed25519_sig": "{sig_b64}" }} }}]
        }}"#
    );
    let listener = TcpListener::bind(format!("127.0.0.1:{port}")).expect("rebind");
    let wasm_clone = wasm_payload.clone();
    let handle = thread::spawn(move || {
        for _ in 0..3 {
            let Ok((mut s, _)) = listener.accept() else { break };
            let mut b = [0u8; 4096];
            let Ok(n) = s.read(&mut b) else { continue };
            let line = String::from_utf8_lossy(&b[..n]);
            let path = line.lines().next().unwrap_or("").split_whitespace().nth(1).unwrap_or("/");
            let body = if path == "/.well-known/nativeview.json" {
                manifest_signed.as_bytes()
            } else {
                &wasm_clone
            };
            let hdr = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
            let _ = s.write_all(hdr.as_bytes());
            let _ = s.write_all(body);
        }
    });

    let mut pinned = BTreeMap::new();
    pinned.insert(origin.clone(), pub_key);
    let loader = ManifestLoader::new(ManifestLoaderConfig {
        allow_local_dev: true,
        pinned_keys: pinned,
        ..ManifestLoaderConfig::default()
    });
    let loaded = loader.load_for_url(&format!("{origin}/")).expect("verified official");
    assert_eq!(loaded.trust_tier, TrustTier::VerifiedOfficial);

    // Wrong pinned key fails.
    let mut wrong_pinned = BTreeMap::new();
    wrong_pinned.insert(origin.clone(), [0x5Au8; 32]);
    let bad_loader = ManifestLoader::new(ManifestLoaderConfig {
        allow_local_dev: true,
        pinned_keys: wrong_pinned,
        ..ManifestLoaderConfig::default()
    });
    assert!(matches!(
        bad_loader.load_for_url(&format!("{origin}/")),
        Err(ManifestError::SignatureInvalid(_))
    ));
    let _ = handle.join();
}

#[test]
fn p0_8_p1_7_p2_cross_origin_wasm_redirects_size_overflow_cache_and_utf8_html() {
    use nativeview_guest_wasm::manifest::{
        extract_manifest_link_href, WasmCache, MAX_HTML_DISCOVERY_BYTES,
    };

    let wasm_payload = b"\x00asm\x01\x00\x00\x00cross-origin-test".to_vec();
    let wasm_sha = sha256_hex(&wasm_payload);
    let wasm_len = wasm_payload.len();

    // Secondary server representing a different origin (different port).
    let wasm_other = wasm_payload.clone();
    let wasm_sha_other = wasm_sha.clone();
    let other_srv = TestHttpServer::start(4, move |path, _| match path {
        "/evil.json" => (
            200,
            vec![("Content-Type".into(), "application/json".into())],
            format!(
                r#"{{"schema_version":1,"app_id":"evil","name":"Evil","guest_abi_version":1,"routes":[{{"prefix":"/","wasm":{{"url":"/app.wasm","sha256":"{wasm_sha_other}","size_bytes":{wasm_len}}}}}]}}"#
            )
            .into_bytes(),
        ),
        "/app.wasm" => (200, vec![], wasm_other.clone()),
        _ => (404, vec![], Vec::new()),
    });

    // Primary server:
    // - /fake-sig -> manifest with garbage ed25519_sig pointing to cross-origin .wasm (must fail!)
    // - /redir-wasm -> manifest whose /redir.wasm 302-redirects to other_srv (must fail!)
    // - /redir-manifest -> /.well-known/nativeview.json 302-redirects to other_srv (must fail!)
    // - /huge-size -> manifest declaring size_bytes > u32::MAX (must fail with WasmTooLarge!)
    let other_addr = other_srv.addr.clone();
    let other_wasm_url = format!("{other_addr}/app.wasm");
    let fake_sig_manifest = format!(
        r#"{{"schema_version":1,"app_id":"org.test","name":"T","guest_abi_version":1,"routes":[{{"prefix":"/","wasm":{{"url":"{other_wasm_url}","sha256":"{wasm_sha}","size_bytes":{wasm_len},"ed25519_sig":"not-a-real-sig"}}}}]}}"#
    );
    let redir_wasm_manifest = format!(
        r#"{{"schema_version":1,"app_id":"org.test","name":"T","guest_abi_version":1,"routes":[{{"prefix":"/","wasm":{{"url":"/redir.wasm","sha256":"{wasm_sha}","size_bytes":{wasm_len}}}}}]}}"#
    );
    let huge_size_manifest = format!(
        r#"{{"schema_version":1,"app_id":"org.test","name":"T","guest_abi_version":1,"routes":[{{"prefix":"/","wasm":{{"url":"/app.wasm","sha256":"{wasm_sha}","size_bytes":4294967300}}}}]}}"#
    );

    let srv = TestHttpServer::start(10, move |path, _| match path {
        "/.well-known/nativeview.json" => (404, vec![], Vec::new()),
        "/fake-sig" => (
            200,
            vec![],
            b"<html><head><link rel=\"nativeview-manifest\" href=\"/m-fake.json\"></head></html>".to_vec(),
        ),
        "/m-fake.json" => (200, vec![], fake_sig_manifest.as_bytes().to_vec()),
        "/redir-wasm" => (
            200,
            vec![],
            b"<html><head><link rel=\"nativeview-manifest\" href=\"/m-redir.json\"></head></html>".to_vec(),
        ),
        "/m-redir.json" => (200, vec![], redir_wasm_manifest.as_bytes().to_vec()),
        "/redir.wasm" => (302, vec![("Location".into(), other_wasm_url.clone())], Vec::new()),
        "/huge" => (
            200,
            vec![],
            b"<html><head><link rel=\"nativeview-manifest\" href=\"/m-huge.json\"></head></html>".to_vec(),
        ),
        "/m-huge.json" => (200, vec![], huge_size_manifest.as_bytes().to_vec()),
        _ => (404, vec![], Vec::new()),
    });

    let loader = ManifestLoader::new(ManifestLoaderConfig {
        allow_local_dev: true,
        ..ManifestLoaderConfig::default()
    });

    // 1. Unverified cross-origin .wasm with dummy ed25519_sig MUST be rejected.
    let err1 = loader
        .load_for_url(&format!("{}/fake-sig", srv.addr))
        .expect_err("unverified cross-origin wasm must fail");
    assert!(matches!(err1, ManifestError::InvalidUrl(_)), "got {err1:?}");

    // 2. Unverified cross-origin 302 redirect on .wasm MUST be rejected.
    let err2 = loader
        .load_for_url(&format!("{}/redir-wasm", srv.addr))
        .expect_err("cross-origin wasm 302 must fail");
    assert!(matches!(err2, ManifestError::InvalidUrl(_)), "got {err2:?}");

    // 3. size_bytes > u32::MAX (would truncate to 4 on 32-bit!) MUST fail with WasmTooLarge.
    let err3 = loader
        .load_for_url(&format!("{}/huge", srv.addr))
        .expect_err("huge size_bytes must fail");
    assert!(matches!(err3, ManifestError::WasmTooLarge { .. }), "got {err3:?}");

    // 4. Cross-origin 302 redirect on /.well-known/nativeview.json MUST be rejected.
    let other_manifest_url = format!("{other_addr}/evil.json");
    let redir_srv = TestHttpServer::start(2, move |_, _| {
        (302, vec![("Location".into(), other_manifest_url.clone())], Vec::new())
    });
    let err4 = loader
        .load_for_url(&format!("{}/", redir_srv.addr))
        .expect_err("cross-origin manifest 302 must fail");
    assert!(matches!(err4, ManifestError::InvalidUrl(_)), "got {err4:?}");

    // 5. Disk cache: put_manifest(None) removes stale .etag & concurrent put_wasm avoids tmp races.
    let tmp = tempfile::tempdir().unwrap();
    let cache = WasmCache::on_disk(tmp.path());
    cache.put_manifest("https://a.example/m.json", b"{}", Some("\"v1\"")).unwrap();
    assert_eq!(cache.get_manifest("https://a.example/m.json").unwrap().etag.as_deref(), Some("\"v1\""));
    cache.put_manifest("https://a.example/m.json", b"{}", None).unwrap();
    assert_eq!(cache.get_manifest("https://a.example/m.json").unwrap().etag, None);

    let cache = Arc::new(cache);
    let mut joins = Vec::new();
    for _ in 0..8 {
        let c = Arc::clone(&cache);
        let s = wasm_sha.clone();
        let b = wasm_payload.clone();
        joins.push(thread::spawn(move || {
            c.put_wasm(&s, &b).unwrap();
        }));
    }
    for j in joins {
        j.join().unwrap();
    }
    assert_eq!(cache.get_wasm(&wasm_sha).unwrap(), wasm_payload);

    // 6. P2: HTML truncation at MAX_HTML_DISCOVERY_BYTES splitting a multi-byte UTF-8 char still parses!
    let mut html = b"<html><head><link rel=\"nativeview-manifest\" href=\"/nv.json\"></head><body>".to_vec();
    while html.len() < MAX_HTML_DISCOVERY_BYTES - 1 {
        html.push(b'a');
    }
    // Append a 4-byte UTF-8 emoji straddling MAX_HTML_DISCOVERY_BYTES.
    html.extend_from_slice("🚀".as_bytes());
    assert!(html.len() > MAX_HTML_DISCOVERY_BYTES);
    assert_eq!(extract_manifest_link_href(&html).as_deref(), Some("/nv.json"));
}
