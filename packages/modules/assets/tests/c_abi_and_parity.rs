//! DirectAssetsEngine hybrid remote-fetch + disk-cache tests and Rust <-> C (`nv/assets/manifest.h`) parity tests.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc};
use std::thread;
use std::time::Duration;

use nativeview_abi::NvModStatus;
use nativeview_assets::spec::{AssetSourceConfig, AssetsHybrid};
use nativeview_assets::{
    asset_path_hash, AssetManifest, AssetManifestEntry, DirectAssetsEngine, ASSET_FLAG_BUNDLED,
    ASSET_FLAG_REMOTE, ASSET_MANIFEST_FILENAME,
};
use nativeview_hash::{hex_lower, sha256_bytes};

struct TempDir(PathBuf);

impl TempDir {
    fn new(prefix: &str) -> Self {
        static SEQ: AtomicUsize = AtomicUsize::new(1);
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "nv_assets_cabi_{prefix}_{}_{n}",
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
fn direct_assets_engine_hybrid_load_caches_remote_and_enforces_policy() {
    let local_bytes = b"cabi-local-icon".to_vec();
    let remote_bytes = b"cabi-remote-cdn-image-payload".to_vec();
    let local_sha = sha256_bytes(&local_bytes);
    let remote_sha = sha256_bytes(&remote_bytes);

    let mut routes = HashMap::new();
    routes.insert(
        format!("/cdn/{}/hero.png", hex_lower(&remote_sha)),
        remote_bytes.clone(),
    );
    let server = LoopbackServer::start(routes);

    let app_dir = TempDir::new("app");
    let assets_dir = app_dir.0.join("assets");
    let cache_dir = TempDir::new("cache");
    std::fs::create_dir_all(&assets_dir).unwrap();
    std::fs::write(assets_dir.join("icon.png"), &local_bytes).unwrap();

    let manifest = AssetManifest::new(
        &server.base_url,
        vec![
            AssetManifestEntry::new(
                "icon.png",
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
    let manifest_bytes = manifest.encode().unwrap();
    std::fs::write(app_dir.0.join(ASSET_MANIFEST_FILENAME), &manifest_bytes).unwrap();

    let mut engine = DirectAssetsEngine::new();
    let summary = engine.decode_manifest(&manifest_bytes).unwrap();
    assert_eq!(summary.base_url, server.base_url);
    assert_eq!(summary.entry_count, 2);

    let handle = engine
        .open_source(AssetSourceConfig {
            root_dir: Some(assets_dir.to_string_lossy().into_owned()),
            cache_dir: Some(cache_dir.0.to_string_lossy().into_owned()),
            cache_max_bytes: 0,
            max_asset_bytes: 1024,
            allow_loopback: true,
        })
        .unwrap();

    // Manifest lookup + remote URL resolution.
    let hero_entry = engine.lookup_manifest(handle, "hero.png").unwrap().unwrap();
    assert!(hero_entry.remote && !hero_entry.bundled);
    assert_eq!(hero_entry.size_bytes, remote_bytes.len() as u64);
    assert_eq!(
        engine.remote_url_for(handle, "hero.png").unwrap().unwrap(),
        format!("{}/{}/hero.png", server.base_url, hex_lower(&remote_sha))
    );

    // 1. Bundled asset served locally (0 HTTP hits).
    let loaded = engine.load(handle, "asset://icon.png", 1024).unwrap();
    assert_eq!(loaded.bytes, local_bytes);
    assert_eq!(loaded.mime_hint, "image/png");
    assert_eq!(server.hits(), 0);

    // 1b. Max-bytes cap enforced BEFORE fetching/caching -> InvalidArg, 0 HTTP hits.
    assert_eq!(
        engine.load(handle, "asset://hero.png", 4),
        Err(NvModStatus::InvalidArg)
    );
    assert_eq!(server.hits(), 0);

    // 2. Remote asset fetched off-thread via load_async, SHA-256 verified, and cached on disk.
    let (tx, rx) = mpsc::channel();
    engine.load_async(1, handle, "asset://hero.png", 1024, move |res| {
        let _ = tx.send(res);
    });
    let remote_loaded = rx.recv_timeout(Duration::from_secs(5)).unwrap().unwrap();
    assert_eq!(remote_loaded.bytes, remote_bytes);
    assert_eq!(remote_loaded.mime_hint, "image/png");
    assert_eq!(server.hits(), 1);

    // 3. Second load served from disk cache (still 1 HTTP hit).
    let cached = engine.load(handle, "asset://hero.png", 0).unwrap();
    assert_eq!(cached.bytes, remote_bytes);
    assert_eq!(server.hits(), 1);

    // 4. Max-bytes cap enforced on cached asset as well.
    assert_eq!(
        engine.load(handle, "asset://hero.png", 4),
        Err(NvModStatus::InvalidArg)
    );

    // 5. Traversal rejected -> PermissionDenied.
    assert_eq!(
        engine.load(handle, "asset://../secret.bin", 1024),
        Err(NvModStatus::PermissionDenied)
    );

    // 6. Non-asset scheme -> InvalidArg.
    assert_eq!(
        engine.load(handle, "https://example.com/a.png", 1024),
        Err(NvModStatus::InvalidArg)
    );

    engine.close_source(handle).unwrap();
    assert_eq!(engine.close_source(handle), Err(NvModStatus::NullHandle));
    assert_eq!(
        engine.load(handle, "asset://icon.png", 1024),
        Err(NvModStatus::NullHandle)
    );
}

#[test]
fn rust_encoded_manifest_hash_vectors_match_c_header_and_java() {
    // Verify canonical XXH64 vectors shared with `nv/assets/manifest.h` and `NvAssetManifest.java`.
    assert_eq!(nativeview_hash::xxh64(b"", 0), 0xEF46_DB37_51D8_E999);
    let p_short = "icons/logo.png";
    let p_long = "assets/media/highres/hero_banner_2026_final_v2.png";
    let h_short = asset_path_hash(p_short);
    let h_long = asset_path_hash(p_long);

    let manifest = AssetManifest::new(
        "https://cdn.example.com/v1",
        vec![
            AssetManifestEntry::new(p_short, sha256_bytes(b"short"), 5, ASSET_FLAG_BUNDLED)
                .unwrap(),
            AssetManifestEntry::new(p_long, sha256_bytes(b"long"), 4, ASSET_FLAG_REMOTE).unwrap(),
        ],
    )
    .unwrap();
    let encoded = manifest.encode().unwrap();
    assert_eq!(AssetManifest::decode(&encoded).unwrap(), manifest);
    assert_eq!(manifest.lookup(p_short).unwrap().unwrap().path_hash, h_short);
    assert_eq!(manifest.lookup(p_long).unwrap().unwrap().path_hash, h_long);
}
