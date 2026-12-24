//! Integration tests for auto-manifest `HybridAssetSource` discovery, Web `asset_web_url_with_base`
//! remote vs bundled routing, and non-blocking `AsyncFontLoader` + `CoalescedWake`.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use nativeview_assets::{
    asset_web_url, asset_web_url_with_base, is_loopback_base_url,
    load_web_asset_manifest_bytes, register_assets_from_dir, set_web_asset_manifest,
    AssetManifest, AssetManifestEntry, AsyncFontLoader, AsyncFontStatus, BundleAssetSource,
    HybridAssetSource, RemoteAssetConfig, ASSET_FLAG_BUNDLED, ASSET_FLAG_REMOTE,
    ASSET_MANIFEST_FILENAME, HYBRID_ASSET_SOURCE_NAME, WEB_ASSET_BASE,
};
use nativeview_hash::{hex_lower, sha256_bytes};
use nativeview_resources::{AssetError, AssetSourceChain};

struct TempDir(PathBuf);

impl TempDir {
    fn new(prefix: &str) -> Self {
        static SEQ: AtomicUsize = AtomicUsize::new(1);
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "nv_assets_4b_{prefix}_{}_{n}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("create temp dir");
        Self(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct LoopbackServer {
    base_url: String,
    hits: Arc<AtomicUsize>,
    stop: Arc<AtomicBool>,
    handle: Option<thread::JoinHandle<()>>,
}

impl LoopbackServer {
    fn start(routes: HashMap<String, Vec<u8>>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        let addr = listener.local_addr().expect("local addr");
        listener.set_nonblocking(true).expect("nonblocking");
        let hits = Arc::new(AtomicUsize::new(0));
        let stop = Arc::new(AtomicBool::new(false));
        let hits_bg = Arc::clone(&hits);
        let stop_bg = Arc::clone(&stop);

        let handle = thread::spawn(move || {
            while !stop_bg.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                        let mut buf = [0u8; 4096];
                        let Ok(n) = stream.read(&mut buf) else {
                            continue;
                        };
                        if n == 0 {
                            continue;
                        }
                        hits_bg.fetch_add(1, Ordering::SeqCst);
                        let req_str = String::from_utf8_lossy(&buf[..n]);
                        let path = req_str
                            .lines()
                            .next()
                            .and_then(|line| line.split_whitespace().nth(1))
                            .unwrap_or("/");
                        if let Some(body) = routes.get(path) {
                            let header = format!(
                                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                body.len()
                            );
                            let _ = stream.write_all(header.as_bytes());
                            let _ = stream.write_all(body);
                        } else {
                            let resp =
                                b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                            let _ = stream.write_all(resp);
                        }
                        let _ = stream.flush();
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(5));
                    }
                    Err(_) => break,
                }
            }
        });

        Self {
            base_url: format!("http://127.0.0.1:{}/cdn", addr.port()),
            hits,
            stop,
            handle: Some(handle),
        }
    }

    fn hits(&self) -> usize {
        self.hits.load(Ordering::SeqCst)
    }
}

impl Drop for LoopbackServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

#[test]
fn loopback_base_url_detection_is_strict() {
    assert!(is_loopback_base_url("http://127.0.0.1:8080/cdn"));
    assert!(is_loopback_base_url("http://localhost:3000/assets"));
    assert!(is_loopback_base_url("HTTP://LOCALHOST/assets"));
    assert!(is_loopback_base_url("http://[::1]:9000/cdn"));
    assert!(is_loopback_base_url("https://127.0.0.1/cdn"));
    assert!(is_loopback_base_url("http://localhost?q=1"));
    assert!(is_loopback_base_url("http://[::1]#frag"));

    assert!(!is_loopback_base_url("https://cdn.example.com/assets"));
    assert!(!is_loopback_base_url("http://localhost.evil.com/assets"));
    assert!(!is_loopback_base_url("http://127.0.0.1.evil.com/assets"));
    assert!(!is_loopback_base_url("http://10.0.0.1/assets"));
    assert!(!is_loopback_base_url("http://169.254.169.254/latest"));
    assert!(!is_loopback_base_url("ftp://127.0.0.1/assets"));
    assert!(!is_loopback_base_url(""));
    // Userinfo '@' and trailing authority bypass regressions
    assert!(!is_loopback_base_url("http://localhost:80@attacker.com/x"));
    assert!(!is_loopback_base_url("http://127.0.0.1:80@attacker.com/x"));
    assert!(!is_loopback_base_url("http://[::1]@attacker.com/x"));
    assert!(!is_loopback_base_url("http://[::1].attacker.com/x"));
    assert!(!is_loopback_base_url("http://127.0.0.1:99999/x"));
    assert!(!is_loopback_base_url("http://localhost:abc/x"));
}

#[test]
fn register_assets_from_dir_auto_mounts_hybrid_manifest_beside_assets() {
    let local_bytes = b"bundled-logo".to_vec();
    let remote_bytes = b"remote-hero-image-bytes".to_vec();
    let local_sha = sha256_bytes(&local_bytes);
    let remote_sha = sha256_bytes(&remote_bytes);

    let mut routes = HashMap::new();
    routes.insert(
        format!("/cdn/{}/hero.png", hex_lower(&remote_sha)),
        remote_bytes.clone(),
    );
    let server = LoopbackServer::start(routes);

    let app_dir = TempDir::new("auto_hybrid");
    let assets_dir = app_dir.0.join("assets");
    let cache_dir = TempDir::new("auto_hybrid_cache");
    std::fs::create_dir_all(&assets_dir).unwrap();
    std::fs::write(assets_dir.join("logo.png"), &local_bytes).unwrap();

    let manifest = AssetManifest::new(
        &server.base_url,
        vec![
            AssetManifestEntry::new(
                "logo.png",
                local_sha,
                local_bytes.len() as u64,
                ASSET_FLAG_BUNDLED,
            )
            .unwrap(),
            AssetManifestEntry::new(
                "hero.png",
                remote_sha,
                remote_bytes.len() as u64,
                ASSET_FLAG_REMOTE,
            )
            .unwrap(),
        ],
    )
    .unwrap();
    // Write `assets.nvmanifest` beside `assets/`.
    std::fs::write(app_dir.0.join(ASSET_MANIFEST_FILENAME), manifest.encode().unwrap()).unwrap();

    let mounted = register_assets_from_dir(&assets_dir, Some(cache_dir.0.clone()));
    assert_eq!(mounted.name(), HYBRID_ASSET_SOURCE_NAME);

    let global = AssetSourceChain::global();
    let local = global.load("asset://logo.png").unwrap().unwrap();
    assert_eq!(&*local.bytes, local_bytes.as_slice());
    assert_eq!(server.hits(), 0);

    let remote = global.load("asset://hero.png").unwrap().unwrap();
    assert_eq!(&*remote.bytes, remote_bytes.as_slice());
    assert_eq!(server.hits(), 1);

    // Cleanup global chain so other tests stay isolated.
    assert!(global.unregister(HYBRID_ASSET_SOURCE_NAME));
}

#[test]
fn web_url_with_base_routes_remote_entries_to_cdn_and_bundled_to_assets() {
    let bundled_bytes = b"icon-bytes";
    let remote_bytes = b"remote-banner-bytes";
    let remote_sha = sha256_bytes(remote_bytes);
    let remote_hex = hex_lower(&remote_sha);

    let manifest = AssetManifest::new(
        "https://cdn.nativeview.dev/v1",
        vec![
            AssetManifestEntry::new(
                "icons/logo.png",
                sha256_bytes(bundled_bytes),
                bundled_bytes.len() as u64,
                ASSET_FLAG_BUNDLED,
            )
            .unwrap(),
            AssetManifestEntry::new(
                "media/hero banner.png",
                remote_sha,
                remote_bytes.len() as u64,
                ASSET_FLAG_REMOTE,
            )
            .unwrap(),
            AssetManifestEntry::new(
                "both/hybrid.png",
                sha256_bytes(b"both"),
                4,
                ASSET_FLAG_BUNDLED | ASSET_FLAG_REMOTE,
            )
            .unwrap(),
        ],
    )
    .unwrap();

    assert_eq!(
        asset_web_url_with_base("asset://icons/logo.png", WEB_ASSET_BASE, Some(&manifest))
            .unwrap()
            .unwrap(),
        "assets/icons/logo.png"
    );
    assert_eq!(
        asset_web_url_with_base("asset://both/hybrid.png", "static", Some(&manifest))
            .unwrap()
            .unwrap(),
        "static/both/hybrid.png"
    );
    assert_eq!(
        asset_web_url_with_base(
            "asset://media/hero%20banner.png",
            WEB_ASSET_BASE,
            Some(&manifest)
        )
        .unwrap()
        .unwrap(),
        format!("https://cdn.nativeview.dev/v1/{remote_hex}/media/hero%20banner.png")
    );
    assert_eq!(
        asset_web_url_with_base("asset://../secret.png", WEB_ASSET_BASE, Some(&manifest)),
        Some(Err(AssetError::PathTraversal))
    );

    // Global web manifest hook used by `ImageWebSystem` (`asset_web_url`).
    let encoded = manifest.encode().unwrap();
    load_web_asset_manifest_bytes(&encoded).unwrap();
    assert_eq!(
        asset_web_url("asset://media/hero%20banner.png").unwrap().unwrap(),
        format!("https://cdn.nativeview.dev/v1/{remote_hex}/media/hero%20banner.png")
    );
    assert_eq!(
        asset_web_url("asset://icons/logo.png").unwrap().unwrap(),
        "assets/icons/logo.png"
    );
    set_web_asset_manifest(None);
    assert_eq!(
        asset_web_url("asset://media/hero%20banner.png").unwrap().unwrap(),
        "assets/media/hero%20banner.png"
    );

    // Empty base_url with remote entries is rejected by AssetManifest::new; bundled-only stays local.
    assert!(AssetManifest::new(
        "",
        vec![AssetManifestEntry::new(
            "media/hero banner.png",
            remote_sha,
            remote_bytes.len() as u64,
            ASSET_FLAG_REMOTE,
        )
        .unwrap()],
    )
    .is_err());
    let empty_base = AssetManifest::new(
        "",
        vec![AssetManifestEntry::new(
            "icons/logo.png",
            sha256_bytes(bundled_bytes),
            bundled_bytes.len() as u64,
            ASSET_FLAG_BUNDLED,
        )
        .unwrap()],
    )
    .unwrap();
    assert_eq!(
        asset_web_url_with_base("asset://icons/logo.png", WEB_ASSET_BASE, Some(&empty_base))
            .unwrap()
            .unwrap(),
        "assets/icons/logo.png"
    );
}

#[test]
fn async_font_loader_fetches_remote_font_off_thread_registers_and_wakes() {
    let bundled_ttf = vec![0x00, 0x01, 0x00, 0x00, b'B', b'U', b'N', b'D'];
    let remote_ttf = vec![0x00, 0x01, 0x00, 0x00, b'R', b'E', b'M', b'O', b'T', b'E'];
    let bundled_sha = sha256_bytes(&bundled_ttf);
    let remote_sha = sha256_bytes(&remote_ttf);

    let mut routes = HashMap::new();
    routes.insert(
        format!("/cdn/{}/fonts/inter-remote.ttf", hex_lower(&remote_sha)),
        remote_ttf.clone(),
    );
    let server = LoopbackServer::start(routes);

    let bundle_dir = TempDir::new("font_bundle");
    let cache_dir = TempDir::new("font_cache");
    std::fs::create_dir_all(bundle_dir.0.join("fonts")).unwrap();
    std::fs::write(bundle_dir.0.join("fonts/local.ttf"), &bundled_ttf).unwrap();

    let manifest = Arc::new(
        AssetManifest::new(
            &server.base_url,
            vec![
                AssetManifestEntry::new(
                    "fonts/local.ttf",
                    bundled_sha,
                    bundled_ttf.len() as u64,
                    ASSET_FLAG_BUNDLED,
                )
                .unwrap(),
                AssetManifestEntry::new(
                    "fonts/inter-remote.ttf",
                    remote_sha,
                    remote_ttf.len() as u64,
                    ASSET_FLAG_REMOTE,
                )
                .unwrap(),
            ],
        )
        .unwrap(),
    );

    let hybrid = Arc::new(HybridAssetSource::new(
        BundleAssetSource::from_dir(&bundle_dir.0),
        manifest,
        RemoteAssetConfig::new(&cache_dir.0).with_allow_loopback(true),
    ));

    type Registered = Mutex<Vec<(String, Vec<u8>)>>;
    let registered: Arc<Registered> = Arc::default();
    let reg_clone = Arc::clone(&registered);
    let wakes = Arc::new(AtomicUsize::new(0));
    let wakes_clone = Arc::clone(&wakes);

    let loader = AsyncFontLoader::with_hybrid_source(
        hybrid,
        Arc::new(move |uri, bytes| {
            reg_clone.lock().unwrap().push((uri.to_owned(), bytes));
            true
        }),
    );
    loader.set_wake_sink(Some(Arc::new(move || {
        wakes_clone.fetch_add(1, Ordering::SeqCst);
    })));

    // 1. Bundled font takes local fast path immediately (no network, Loaded right away).
    assert_eq!(loader.request("asset://fonts/local.ttf"), AsyncFontStatus::Loaded);
    assert_eq!(server.hits(), 0);
    assert!(wakes.load(Ordering::SeqCst) >= 1);

    // Reset wake flag so we observe the async remote font wake cleanly.
    loader.clear_wake_pending();
    let wakes_before_remote = wakes.load(Ordering::SeqCst);

    // 2. Remote font returns Pending immediately (non-blocking) and deduplicates repeat requests.
    assert_eq!(
        loader.request("asset://fonts/inter-remote.ttf"),
        AsyncFontStatus::Pending
    );
    assert_eq!(
        loader.request("asset://fonts/inter-remote.ttf"),
        AsyncFontStatus::Pending
    );

    // 3. Drain worker pool: font fetched, SHA-256 verified, registered, and wake fired.
    loader.drain();
    assert_eq!(
        loader.status("asset://fonts/inter-remote.ttf"),
        Some(AsyncFontStatus::Loaded)
    );
    assert_eq!(server.hits(), 1);
    assert!(
        wakes.load(Ordering::SeqCst) > wakes_before_remote,
        "CoalescedWake sink must fire after background remote font registration"
    );

    // 4. Traversal / non-asset URIs fail immediately without touching network.
    assert_eq!(loader.request("asset://../etc/passwd"), AsyncFontStatus::Failed);
    assert_eq!(loader.request("https://evil.com/font.ttf"), AsyncFontStatus::Failed);

    let loaded_fonts = registered.lock().unwrap();
    assert_eq!(loaded_fonts.len(), 2);
    assert_eq!(loaded_fonts[0].1, bundled_ttf);
    assert_eq!(loaded_fonts[1].1, remote_ttf);
}
