//! Unit and local loopback HTTP integration tests for binary `assets.nvmanifest` (`NVAM0001`),
//! bounded [`AssetDiskCache`], [`RemoteAssetSource`], and [`HybridAssetSource`].

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use nativeview_assets::{
    asset_path_hash, format_sha256_hex, sha256_bytes, AssetDiskCache, AssetManifest,
    AssetManifestEntry, AssetManifestError, BundleAssetSource, HybridAssetSource,
    RemoteAssetConfig, RemoteAssetSource, ASSET_FLAG_BUNDLED, ASSET_FLAG_REMOTE,
    ASSET_MANIFEST_ENTRY_STRIDE, ASSET_MANIFEST_HEADER_LEN, ASSET_MANIFEST_MAGIC,
};
use nativeview_resources::{AssetError, AssetSource};

struct TempDir(PathBuf);

impl TempDir {
    fn new(prefix: &str) -> Self {
        static SEQ: AtomicUsize = AtomicUsize::new(1);
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "nv_assets_{prefix}_{}_{n}",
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
            base_url: format!("http://127.0.0.1:{}/assets", addr.port()),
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
fn manifest_round_trip_lookup_and_url_derivation() {
    let logo = b"png-logo-bytes";
    let video = b"mp4-hero-bytes-0123456789";
    let spaced = b"spaced asset content";

    let e1 = AssetManifestEntry::new(
        "icons/logo.png",
        sha256_bytes(logo),
        logo.len() as u64,
        ASSET_FLAG_BUNDLED,
    )
    .unwrap();
    let e2 = AssetManifestEntry::new(
        "media/hero.mp4",
        sha256_bytes(video),
        video.len() as u64,
        ASSET_FLAG_REMOTE,
    )
    .unwrap();
    let e3 = AssetManifestEntry::new(
        "docs/a b.txt",
        sha256_bytes(spaced),
        spaced.len() as u64,
        ASSET_FLAG_BUNDLED | ASSET_FLAG_REMOTE,
    )
    .unwrap();

    let manifest = AssetManifest::new("https://cdn.example.com/assets/", vec![e2.clone(), e1.clone(), e3.clone()])
        .unwrap();
    assert_eq!(manifest.base_url(), "https://cdn.example.com/assets");

    let encoded = manifest.encode().unwrap();
    assert_eq!(&encoded[0..8], ASSET_MANIFEST_MAGIC);
    // Verify frozen 32-byte header + 8-byte-aligned 64-byte entry table + trailing string pool.
    let entry_count = u32::from_le_bytes(encoded[8..12].try_into().unwrap()) as usize;
    let base_url_len = u32::from_le_bytes(encoded[12..16].try_into().unwrap()) as usize;
    let entries_offset = u32::from_le_bytes(encoded[16..20].try_into().unwrap()) as usize;
    let string_pool_offset = u32::from_le_bytes(encoded[20..24].try_into().unwrap()) as usize;
    let string_pool_len = u32::from_le_bytes(encoded[24..28].try_into().unwrap()) as usize;
    let reserved = u32::from_le_bytes(encoded[28..32].try_into().unwrap());
    assert_eq!(entry_count, 3);
    assert_eq!(base_url_len, "https://cdn.example.com/assets".len());
    assert_eq!(entries_offset % 8, 0);
    assert!(entries_offset >= ASSET_MANIFEST_HEADER_LEN + base_url_len);
    assert_eq!(string_pool_offset % 8, 0);
    assert_eq!(string_pool_offset, entries_offset + entry_count * ASSET_MANIFEST_ENTRY_STRIDE);
    assert_eq!(encoded.len(), string_pool_offset + string_pool_len);
    assert_eq!(reserved, 0);
    // Deterministic encoding: re-encoding produces byte-identical output.
    assert_eq!(encoded, manifest.encode().unwrap());

    let decoded = AssetManifest::decode(&encoded).unwrap();
    assert_eq!(decoded, manifest);

    let found_logo = decoded.lookup("icons/logo.png").unwrap().unwrap();
    assert!(found_logo.is_bundled());
    assert!(!found_logo.is_remote());
    assert_eq!(found_logo.path_hash, asset_path_hash("icons/logo.png"));
    assert_eq!(decoded.remote_url_for("icons/logo.png").unwrap(), None);

    let found_video = decoded.lookup("media/hero.mp4").unwrap().unwrap();
    assert!(!found_video.is_bundled());
    assert!(found_video.is_remote());
    assert_eq!(
        decoded.remote_url(found_video),
        format!(
            "https://cdn.example.com/assets/{}/media/hero.mp4",
            format_sha256_hex(&sha256_bytes(video))
        )
    );
    assert_eq!(
        decoded.remote_url_for("docs/a b.txt").unwrap().as_deref(),
        Some(
            format!(
                "https://cdn.example.com/assets/{}/docs/a%20b.txt",
                format_sha256_hex(&sha256_bytes(spaced))
            )
            .as_str()
        )
    );
    assert_eq!(decoded.lookup("missing.png").unwrap(), None);
}

#[test]
fn manifest_rejects_corrupt_truncated_and_traversal_inputs() {
    let e = AssetManifestEntry::new("ok/file.bin", sha256_bytes(b"ok"), 2, ASSET_FLAG_REMOTE)
        .unwrap();
    let manifest = AssetManifest::new("https://cdn.example.com", vec![e]).unwrap();
    let encoded = manifest.encode().unwrap();

    // Bad magic
    let mut bad_magic = encoded.clone();
    bad_magic[0] = b'X';
    assert_eq!(AssetManifest::decode(&bad_magic), Err(AssetManifestError::InvalidMagic));

    // Non-zero header reserved field
    let mut bad_reserved = encoded.clone();
    bad_reserved[28..32].copy_from_slice(&1u32.to_le_bytes());
    assert!(matches!(
        AssetManifest::decode(&bad_reserved),
        Err(AssetManifestError::InvalidLayout(_))
    ));

    // Non-zero entry pad field
    let entries_offset = u32::from_le_bytes(encoded[16..20].try_into().unwrap()) as usize;
    let mut bad_pad = encoded.clone();
    bad_pad[entries_offset + 60..entries_offset + 64].copy_from_slice(&1u32.to_le_bytes());
    assert!(matches!(
        AssetManifest::decode(&bad_pad),
        Err(AssetManifestError::InvalidLayout(_))
    ));

    // Truncated buffers at every prefix
    for cut in [0, 4, 31, encoded.len() - 1] {
        assert_eq!(AssetManifest::decode(&encoded[..cut]), Err(AssetManifestError::Truncated));
    }

    // Trailing garbage
    let mut trailing = encoded.clone();
    trailing.push(0xAA);
    assert_eq!(AssetManifest::decode(&trailing), Err(AssetManifestError::TrailingBytes(1)));

    // Path traversal and leading slash rejected on construction & lookup
    assert!(matches!(
        AssetManifestEntry::new("../secret.txt", [0u8; 32], 1, ASSET_FLAG_REMOTE),
        Err(AssetManifestError::InvalidPath(_))
    ));
    assert!(matches!(
        AssetManifestEntry::new("/abs.txt", [0u8; 32], 1, ASSET_FLAG_REMOTE),
        Err(AssetManifestError::InvalidPath(_))
    ));
    assert!(matches!(
        manifest.lookup("../secret.txt"),
        Err(AssetManifestError::InvalidPath(_))
    ));
    assert!(matches!(
        manifest.lookup("/leading.txt"),
        Err(AssetManifestError::InvalidPath(_))
    ));
}

#[test]
fn remote_source_fetches_verifies_sha256_and_hits_disk_cache() {
    let payload = b"hello remote nativeview asset payload!".to_vec();
    let digest = sha256_bytes(&payload);
    let hex = format_sha256_hex(&digest);

    let mut routes = HashMap::new();
    routes.insert(format!("/assets/{hex}/images/hero.png"), payload.clone());
    let server = LoopbackServer::start(routes);

    let entry =
        AssetManifestEntry::new("images/hero.png", digest, payload.len() as u64, ASSET_FLAG_REMOTE)
            .unwrap();
    let manifest = Arc::new(AssetManifest::new(&server.base_url, vec![entry]).unwrap());
    let cache_dir = TempDir::new("remote_hit");

    let source = RemoteAssetSource::new(
        manifest,
        RemoteAssetConfig::new(&cache_dir.0).with_allow_loopback(true),
    );

    // First fetch: cache miss -> HTTP GET -> SHA-256 verified -> cached on disk.
    let first = source.load("asset://images/hero.png").unwrap().unwrap();
    assert_eq!(&*first.bytes, payload.as_slice());
    assert_eq!(server.hits(), 1);
    assert_eq!(source.cache().len(), 1);

    // Second fetch: served from disk cache with ZERO HTTP calls.
    let second = source.load("asset://images/hero.png").unwrap().unwrap();
    assert_eq!(&*second.bytes, payload.as_slice());
    assert_eq!(server.hits(), 1);
}

#[test]
fn remote_source_rejects_tampered_bytes_and_never_caches() {
    let expected = b"authentic bytes".to_vec();
    let tampered = b"tampered! bytes".to_vec();
    let digest = sha256_bytes(&expected);
    let hex = format_sha256_hex(&digest);

    let mut routes = HashMap::new();
    routes.insert(format!("/assets/{hex}/data/config.bin"), tampered);
    let server = LoopbackServer::start(routes);

    let entry = AssetManifestEntry::new(
        "data/config.bin",
        digest,
        expected.len() as u64,
        ASSET_FLAG_REMOTE,
    )
    .unwrap();
    let manifest = Arc::new(AssetManifest::new(&server.base_url, vec![entry]).unwrap());
    let cache_dir = TempDir::new("remote_tamper");

    let source = RemoteAssetSource::new(
        manifest,
        RemoteAssetConfig::new(&cache_dir.0).with_allow_loopback(true),
    );

    let err = source.load("asset://data/config.bin").unwrap().unwrap_err();
    assert!(matches!(err, AssetError::Io(ref msg) if msg.contains("sha256")));
    assert_eq!(source.cache().len(), 0);
    assert!(!cache_dir.0.join(&hex).exists());
}

#[test]
fn remote_source_enforces_ssrf_by_default() {
    let payload = b"loopback-secret".to_vec();
    let digest = sha256_bytes(&payload);
    let hex = format_sha256_hex(&digest);

    let mut routes = HashMap::new();
    routes.insert(format!("/assets/{hex}/secret.bin"), payload.clone());
    let server = LoopbackServer::start(routes);

    let entry =
        AssetManifestEntry::new("secret.bin", digest, payload.len() as u64, ASSET_FLAG_REMOTE)
            .unwrap();
    let manifest = Arc::new(AssetManifest::new(&server.base_url, vec![entry]).unwrap());
    let cache_dir = TempDir::new("remote_ssrf");

    // Default config has allow_loopback = false (SsrfPolicy::BlockNonGlobal + HttpsOnly).
    let source = RemoteAssetSource::new(manifest, RemoteAssetConfig::new(&cache_dir.0));
    let err = source.load("asset://secret.bin").unwrap().unwrap_err();
    assert!(matches!(err, AssetError::Io(_)));
    assert_eq!(server.hits(), 0);
}

#[test]
fn remote_source_evicts_lru_entries_when_exceeding_budget() {
    let a = vec![b'A'; 40];
    let b = vec![b'B'; 40];
    let c = vec![b'C'; 40];
    let da = sha256_bytes(&a);
    let db = sha256_bytes(&b);
    let dc = sha256_bytes(&c);

    let mut routes = HashMap::new();
    routes.insert(format!("/assets/{}/a.bin", format_sha256_hex(&da)), a.clone());
    routes.insert(format!("/assets/{}/b.bin", format_sha256_hex(&db)), b.clone());
    routes.insert(format!("/assets/{}/c.bin", format_sha256_hex(&dc)), c.clone());
    let server = LoopbackServer::start(routes);

    let manifest = Arc::new(
        AssetManifest::new(
            &server.base_url,
            vec![
                AssetManifestEntry::new("a.bin", da, 40, ASSET_FLAG_REMOTE).unwrap(),
                AssetManifestEntry::new("b.bin", db, 40, ASSET_FLAG_REMOTE).unwrap(),
                AssetManifestEntry::new("c.bin", dc, 40, ASSET_FLAG_REMOTE).unwrap(),
            ],
        )
        .unwrap(),
    );
    let cache_dir = TempDir::new("remote_evict");
    // Budget fits 2 entries (80 bytes), so inserting 3rd must evict the LRU entry.
    let source = RemoteAssetSource::new(
        manifest,
        RemoteAssetConfig::new(&cache_dir.0)
            .with_allow_loopback(true)
            .with_cache_max_bytes(80),
    );

    assert_eq!(&*source.load("asset://a.bin").unwrap().unwrap().bytes, a.as_slice());
    assert_eq!(&*source.load("asset://b.bin").unwrap().unwrap().bytes, b.as_slice());
    // Touch a.bin so b.bin becomes LRU.
    assert_eq!(&*source.load("asset://a.bin").unwrap().unwrap().bytes, a.as_slice());
    assert_eq!(server.hits(), 2);

    // Fetch c.bin -> evicts b.bin, keeps a.bin and c.bin.
    assert_eq!(&*source.load("asset://c.bin").unwrap().unwrap().bytes, c.as_slice());
    assert_eq!(server.hits(), 3);
    assert!(source.cache().total_bytes() <= 80);
    assert!(cache_dir.0.join(format_sha256_hex(&da)).exists());
    assert!(!cache_dir.0.join(format_sha256_hex(&db)).exists());
    assert!(cache_dir.0.join(format_sha256_hex(&dc)).exists());
}

#[test]
fn hybrid_source_serves_bundled_locally_and_remote_from_network() {
    let local_bytes = b"bundled-icon-svg".to_vec();
    let remote_bytes = b"remote-hero-banner-bytes".to_vec();
    let local_sha = sha256_bytes(&local_bytes);
    let remote_sha = sha256_bytes(&remote_bytes);

    let mut routes = HashMap::new();
    routes.insert(
        format!("/assets/{}/media/banner.png", format_sha256_hex(&remote_sha)),
        remote_bytes.clone(),
    );
    let server = LoopbackServer::start(routes);

    let bundle_dir = TempDir::new("hybrid_bundle");
    std::fs::create_dir_all(bundle_dir.0.join("icons")).unwrap();
    std::fs::write(bundle_dir.0.join("icons/logo.svg"), &local_bytes).unwrap();
    let cache_dir = TempDir::new("hybrid_cache");

    let manifest = Arc::new(
        AssetManifest::new(
            &server.base_url,
            vec![
                AssetManifestEntry::new(
                    "icons/logo.svg",
                    local_sha,
                    local_bytes.len() as u64,
                    ASSET_FLAG_BUNDLED,
                )
                .unwrap(),
                AssetManifestEntry::new(
                    "media/banner.png",
                    remote_sha,
                    remote_bytes.len() as u64,
                    ASSET_FLAG_REMOTE,
                )
                .unwrap(),
            ],
        )
        .unwrap(),
    );

    let hybrid = HybridAssetSource::new(
        BundleAssetSource::from_dir(&bundle_dir.0),
        manifest,
        RemoteAssetConfig::new(&cache_dir.0).with_allow_loopback(true),
    );

    // Bundled asset -> served locally with ZERO network calls.
    let icon = hybrid.load("asset://icons/logo.svg").unwrap().unwrap();
    assert_eq!(&*icon.bytes, local_bytes.as_slice());
    assert_eq!(server.hits(), 0);

    // Remote-only asset -> fetched from server, then cached on second load.
    let banner1 = hybrid.load("asset://media/banner.png").unwrap().unwrap();
    assert_eq!(&*banner1.bytes, remote_bytes.as_slice());
    assert_eq!(server.hits(), 1);

    let banner2 = hybrid.load("asset://media/banner.png").unwrap().unwrap();
    assert_eq!(&*banner2.bytes, remote_bytes.as_slice());
    assert_eq!(server.hits(), 1);

    // Traversal still rejected.
    assert_eq!(hybrid.load("asset://../etc/passwd"), Some(Err(AssetError::PathTraversal)));
}

#[test]
fn manifest_validates_base_url_on_new_and_decode() {
    let remote = AssetManifestEntry::new("a.bin", sha256_bytes(b"a"), 1, ASSET_FLAG_REMOTE).unwrap();
    let bundled =
        AssetManifestEntry::new("b.bin", sha256_bytes(b"b"), 1, ASSET_FLAG_BUNDLED).unwrap();

    // Empty base_url is allowed for bundled-only manifests, rejected when any entry is REMOTE.
    assert!(AssetManifest::new("", vec![bundled.clone()]).is_ok());
    assert!(matches!(
        AssetManifest::new("", vec![remote.clone()]),
        Err(AssetManifestError::InvalidBaseUrl(_))
    ));

    // Invalid characters / schemes / hosts rejected on new().
    for bad in [
        "https://cdn.example.com/assets?token=1",
        "https://cdn.example.com/assets#frag",
        "https://user@cdn.example.com/assets",
        "https://cdn.example.com/has space",
        "https://cdn.example.com/ctrl\nline",
        "ftp://cdn.example.com/assets",
        "https:///no-host",
    ] {
        assert!(
            matches!(
                AssetManifest::new(bad, vec![remote.clone()]),
                Err(AssetManifestError::InvalidBaseUrl(_))
            ),
            "expected InvalidBaseUrl for {bad:?}"
        );
    }

    // Trailing '/' in raw binary buffer is rejected on decode().
    let valid = AssetManifest::new("https://cdn.example.com/a", vec![remote]).unwrap();
    let mut raw = valid.encode().unwrap();
    // Overwrite last char 'a' of base_url ("https://cdn.example.com/a") with '/'.
    let base_url_len = u32::from_le_bytes(raw[12..16].try_into().unwrap()) as usize;
    raw[ASSET_MANIFEST_HEADER_LEN + base_url_len - 1] = b'/';
    assert!(matches!(
        AssetManifest::decode(&raw),
        Err(AssetManifestError::InvalidBaseUrl(_))
    ));
}

#[test]
fn remote_source_allow_loopback_still_rejects_plaintext_non_loopback_http() {
    let payload = b"non-loopback-plaintext".to_vec();
    let digest = sha256_bytes(&payload);
    let entry =
        AssetManifestEntry::new("logo.png", digest, payload.len() as u64, ASSET_FLAG_REMOTE)
            .unwrap();
    let manifest = Arc::new(AssetManifest::new("http://example.com/assets", vec![entry]).unwrap());
    let cache_dir = TempDir::new("remote_non_loopback_http");

    let source = RemoteAssetSource::new(
        manifest,
        RemoteAssetConfig::new(&cache_dir.0).with_allow_loopback(true),
    );
    let err = source.load("asset://logo.png").unwrap().unwrap_err();
    assert!(
        matches!(err, AssetError::Io(ref msg) if msg.contains("loopback")),
        "expected scheme/loopback rejection, got {err:?}"
    );
}

#[test]
fn disk_cache_sweeps_stale_tmp_files_on_load() {
    let cache_dir = TempDir::new("cache_sweep_tmp");
    let stale_tmp = cache_dir.0.join(".tmp.deadbeef.99999999.1");
    std::fs::write(&stale_tmp, b"partial-write").unwrap();
    assert!(stale_tmp.exists());

    let cache = AssetDiskCache::new(&cache_dir.0, 1024);
    assert_eq!(cache.len(), 0);
    assert!(!stale_tmp.exists(), "stale .tmp.* file should be swept on ensure_loaded");
}
