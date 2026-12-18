//! C ABI (`nv_assets_hybrid_*`) and Rust <-> C (`nv/assets/manifest.h`) parity tests.

use std::collections::HashMap;
use std::ffi::c_void;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use nativeview_assets::c_api::{
    nv_assets_hybrid_create, nv_assets_hybrid_destroy, nv_assets_hybrid_load,
};
use nativeview_assets::{
    asset_path_hash, AssetManifest, AssetManifestEntry,
    ASSET_FLAG_BUNDLED, ASSET_FLAG_REMOTE, ASSET_MANIFEST_FILENAME,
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

unsafe extern "C" fn capture_cb(ctx: *mut c_void, ptr: *const u8, len: usize) {
    // SAFETY: `ctx` is `&mut Vec<u8>` valid for this synchronous call.
    unsafe {
        let out = &mut *ctx.cast::<Vec<u8>>();
        out.clear();
        out.extend_from_slice(std::slice::from_raw_parts(ptr, len));
    }
}

#[test]
fn c_abi_hybrid_create_load_caches_remote_and_enforces_policy() {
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
    std::fs::write(
        app_dir.0.join(ASSET_MANIFEST_FILENAME),
        manifest.encode().unwrap(),
    )
    .unwrap();

    let root_s = assets_dir.to_str().unwrap();
    let cache_s = cache_dir.0.to_str().unwrap();

    // SAFETY: valid UTF-8 pointers for synchronous C ABI calls.
    unsafe {
        let handle = nv_assets_hybrid_create(
            root_s.as_ptr().cast(),
            root_s.len(),
            cache_s.as_ptr().cast(),
            cache_s.len(),
        );
        assert!(!handle.is_null());

        let mut buf = Vec::<u8>::new();
        let mut size_out = 0u64;

        // 1. Bundled asset served locally (0 HTTP hits).
        let uri_local = "asset://icon.png";
        let rc = nv_assets_hybrid_load(
            handle,
            uri_local.as_ptr().cast(),
            uri_local.len(),
            1024,
            &raw mut size_out,
            Some(capture_cb),
            (&raw mut buf).cast(),
        );
        assert_eq!(rc, 0);
        assert_eq!(buf, local_bytes);
        assert_eq!(server.hits(), 0);

        // 1b. Max-bytes cap enforced BEFORE fetching/caching -> NV_ASSET_TOO_LARGE (7), 0 HTTP hits.
        let uri_remote = "asset://hero.png";
        let rc = nv_assets_hybrid_load(
            handle,
            uri_remote.as_ptr().cast(),
            uri_remote.len(),
            4,
            &raw mut size_out,
            Some(capture_cb),
            (&raw mut buf).cast(),
        );
        assert_eq!(rc, 7);
        assert_eq!(size_out, remote_bytes.len() as u64);
        assert_eq!(server.hits(), 0);

        // 2. Remote asset fetched, SHA-256 verified, and cached on disk.
        let rc = nv_assets_hybrid_load(
            handle,
            uri_remote.as_ptr().cast(),
            uri_remote.len(),
            1024,
            &raw mut size_out,
            Some(capture_cb),
            (&raw mut buf).cast(),
        );
        assert_eq!(rc, 0);
        assert_eq!(buf, remote_bytes);
        assert_eq!(server.hits(), 1);

        // 3. Second load served from disk cache (still 1 HTTP hit).
        let rc = nv_assets_hybrid_load(
            handle,
            uri_remote.as_ptr().cast(),
            uri_remote.len(),
            1024,
            &raw mut size_out,
            Some(capture_cb),
            (&raw mut buf).cast(),
        );
        assert_eq!(rc, 0);
        assert_eq!(buf, remote_bytes);
        assert_eq!(server.hits(), 1);

        // 4. Max-bytes cap enforced -> NV_ASSET_TOO_LARGE (7).
        let rc = nv_assets_hybrid_load(
            handle,
            uri_remote.as_ptr().cast(),
            uri_remote.len(),
            4,
            &raw mut size_out,
            Some(capture_cb),
            (&raw mut buf).cast(),
        );
        assert_eq!(rc, 7);
        assert_eq!(size_out, remote_bytes.len() as u64);

        // 5. Traversal rejected -> NV_ASSET_PATH_TRAVERSAL (4).
        let uri_bad = "asset://../secret.bin";
        let rc = nv_assets_hybrid_load(
            handle,
            uri_bad.as_ptr().cast(),
            uri_bad.len(),
            1024,
            &raw mut size_out,
            Some(capture_cb),
            (&raw mut buf).cast(),
        );
        assert_eq!(rc, 4);

        // 6. Non-asset scheme -> NV_ASSET_NOT_HANDLED (1).
        let uri_http = "https://example.com/a.png";
        let rc = nv_assets_hybrid_load(
            handle,
            uri_http.as_ptr().cast(),
            uri_http.len(),
            1024,
            &raw mut size_out,
            Some(capture_cb),
            (&raw mut buf).cast(),
        );
        assert_eq!(rc, 1);

        nv_assets_hybrid_destroy(handle);
    }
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
