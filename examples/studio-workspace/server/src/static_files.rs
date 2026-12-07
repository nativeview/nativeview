//! Safe static asset responder for serving `hosts/web-shell` Studio WASM bundles alongside
//! `SyncLiveHttpService` over HTTPS/2 or the static-only loopback HTTP listener.

use core::convert::Infallible;
use core::future::Future;
use core::pin::Pin;
use std::collections::HashMap;
use std::io::Read as _;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use bytes::Bytes;
use http::header::{CACHE_CONTROL, CONTENT_LENGTH, CONTENT_TYPE};
use http::{Method, Request, Response, StatusCode};
use hyper::body::Incoming;
use hyper::service::Service;
use nativeview_http_hyper::HttpBody;
use tokio::sync::{RwLock, Semaphore};

/// Hard cap on any static file read into memory (64 MiB; covers debug WASM bundles with debuginfo).
pub(crate) const MAX_STATIC_FILE_BYTES: u64 = 64 * 1024 * 1024;
const MAX_CONCURRENT_STATIC_READS: usize = 4;
const MAX_IMMUTABLE_CACHE_ENTRIES: usize = 32;
const MAX_IMMUTABLE_CACHE_BYTES: usize = 128 * 1024 * 1024;

pub(crate) fn content_type_for_path(path: &Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()).unwrap_or("") {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "wasm" => "application/wasm",
        "css" => "text/css; charset=utf-8",
        "json" => "application/json; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "ico" => "image/x-icon",
        "txt" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

fn resolve_safe_rel(uri_path: &str) -> Option<PathBuf> {
    let trimmed = uri_path.trim_start_matches('/');
    let rel = if trimmed.is_empty() {
        "index.html"
    } else {
        trimmed
    };
    let mut out = PathBuf::new();
    for comp in Path::new(rel).components() {
        match comp {
            Component::Normal(seg) => out.push(seg),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    Some(out)
}

fn read_verified_file(
    canon_root: &Path,
    rel: &Path,
    max_bytes: u64,
) -> Option<(PathBuf, Bytes)> {
    let mut joined = canon_root.join(rel);
    if joined.is_dir() {
        joined.push("index.html");
    }
    let canon_path = std::fs::canonicalize(&joined).ok()?;
    if !canon_path.starts_with(canon_root) {
        return None;
    }
    // Open once and bound the read via `Read::take(max_bytes + 1)` so a file growing between
    // metadata check and read can never exceed the cap or cause a TOCTOU read of another inode.
    let file = std::fs::File::open(&canon_path).ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() || meta.len() > max_bytes {
        return None;
    }
    let cap_hint = meta.len().min(max_bytes) as usize;
    let mut buf = Vec::with_capacity(cap_hint);
    let limit = max_bytes.saturating_add(1);
    file.take(limit).read_to_end(&mut buf).ok()?;
    if (buf.len() as u64) > max_bytes {
        return None;
    }
    Some((canon_path, Bytes::from(buf)))
}

#[derive(Default)]
struct ImmutableCache {
    entries: HashMap<PathBuf, (Bytes, &'static str)>,
    total_bytes: usize,
}

/// Concurrency-bounded static file store with an O(1) `Bytes` refcount cache for immutable
/// `/pkg/*` bundles (excluding `manifest.json`).
pub(crate) struct StaticFileStore {
    web_dir: Arc<PathBuf>,
    read_permits: Semaphore,
    immutable_cache: RwLock<ImmutableCache>,
    max_file_bytes: u64,
}

impl StaticFileStore {
    pub(crate) fn new(web_dir: Arc<PathBuf>) -> Self {
        Self::with_max_bytes(web_dir, MAX_STATIC_FILE_BYTES)
    }

    pub(crate) fn with_max_bytes(web_dir: Arc<PathBuf>, max_file_bytes: u64) -> Self {
        Self {
            web_dir,
            read_permits: Semaphore::new(MAX_CONCURRENT_STATIC_READS),
            immutable_cache: RwLock::new(ImmutableCache::default()),
            max_file_bytes,
        }
    }

    pub(crate) async fn serve(&self, uri_path: &str) -> Option<Response<HttpBody>> {
        let rel = resolve_safe_rel(uri_path)?;
        let is_immutable = uri_path.contains("/pkg/") && !uri_path.ends_with("manifest.json");
        let cache_hdr = if is_immutable {
            "public, max-age=3600"
        } else {
            "no-cache"
        };

        if is_immutable {
            let guard = self.immutable_cache.read().await;
            if let Some((bytes, ct)) = guard.entries.get(&rel) {
                return build_ok_response(bytes.clone(), ct, cache_hdr);
            }
        }

        let _permit = self.read_permits.acquire().await.ok()?;
        let root = Arc::clone(&self.web_dir);
        let rel_for_io = rel.clone();
        let max_bytes = self.max_file_bytes;
        let (canon_path, bytes) =
            tokio::task::spawn_blocking(move || read_verified_file(&root, &rel_for_io, max_bytes))
                .await
                .ok()??;
        drop(_permit);

        let ct = content_type_for_path(&canon_path);
        if is_immutable {
            let mut guard = self.immutable_cache.write().await;
            if !guard.entries.contains_key(&rel)
                && guard.entries.len() < MAX_IMMUTABLE_CACHE_ENTRIES
                && guard.total_bytes.saturating_add(bytes.len()) <= MAX_IMMUTABLE_CACHE_BYTES
            {
                guard.total_bytes += bytes.len();
                guard.entries.insert(rel, (bytes.clone(), ct));
            }
        }
        build_ok_response(bytes, ct, cache_hdr)
    }
}

fn build_ok_response(bytes: Bytes, ct: &'static str, cache: &'static str) -> Option<Response<HttpBody>> {
    let len = bytes.len();
    Response::builder()
        .status(StatusCode::OK)
        .header(CONTENT_TYPE, ct)
        .header(CONTENT_LENGTH, len)
        .header(CACHE_CONTROL, cache)
        .body(HttpBody::full(bytes))
        .ok()
}

pub(crate) fn text_response(status: StatusCode, body: impl Into<String>) -> Response<HttpBody> {
    Response::builder()
        .status(status)
        .header(CONTENT_TYPE, "text/plain; charset=utf-8")
        .header(CACHE_CONTROL, "no-store")
        .body(HttpBody::full(Bytes::from(body.into())))
        .unwrap_or_else(|_| Response::new(HttpBody::full(Bytes::new())))
}

/// Static-only + `/health` service bound on plaintext loopback HTTP (`--web-dir`) so `/rooms/live`,
/// `/rooms/*` form actions, and `/rpc/*` stay strictly on the TLS 1.3 HTTP/2 listener.
#[derive(Clone)]
pub(crate) struct StudioStaticService {
    pub(crate) static_store: Arc<StaticFileStore>,
    pub(crate) room_name: Arc<String>,
}

impl Service<Request<Incoming>> for StudioStaticService {
    type Response = Response<HttpBody>;
    type Error = Infallible;
    type Future = Pin<Box<dyn Future<Output = Result<Self::Response, Self::Error>> + Send>>;

    fn call(&self, req: Request<Incoming>) -> Self::Future {
        let this = self.clone();
        Box::pin(async move {
            let path = req.uri().path();
            if req.method() == Method::GET && path == "/health" {
                return Ok(text_response(
                    StatusCode::OK,
                    format!("ok room={}\n", this.room_name),
                ));
            }
            if req.method() == Method::GET
                && let Some(resp) = this.static_store.serve(path).await
            {
                return Ok(resp);
            }
            Ok(text_response(StatusCode::NOT_FOUND, "not found\n"))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn static_reader_blocks_traversal_and_symlink_escape() {
        let base = std::env::temp_dir().join(format!(
            "nv-studio-static-test-{}",
            std::process::id()
        ));
        let root = base.join("web");
        let outside = base.join("secret.txt");
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&root).expect("create root");
        std::fs::write(root.join("index.html"), b"<html>ok</html>").expect("write index");
        std::fs::write(&outside, b"top-secret").expect("write outside");

        let canon_root = std::fs::canonicalize(&root).expect("canon root");
        assert!(resolve_safe_rel("/../secret.txt").is_none());
        let ok = read_verified_file(&canon_root, Path::new("index.html"), MAX_STATIC_FILE_BYTES)
            .expect("index ok");
        assert_eq!(ok.1.as_ref(), b"<html>ok</html>");
        assert!(
            read_verified_file(&canon_root, Path::new("index.html"), 4).is_none(),
            "files larger than the cap must be rejected"
        );

        #[cfg(unix)]
        {
            let link = root.join("escape.txt");
            std::os::unix::fs::symlink(&outside, &link).expect("create symlink");
            assert!(
                read_verified_file(&canon_root, Path::new("escape.txt"), MAX_STATIC_FILE_BYTES)
                    .is_none(),
                "symlink escaping canonicalized root must be rejected"
            );
        }
        let _ = std::fs::remove_dir_all(&base);
    }

    #[tokio::test]
    async fn static_store_caches_immutable_pkg_assets_and_enforces_cap() {
        let base = std::env::temp_dir().join(format!(
            "nv-studio-static-cache-test-{}",
            std::process::id()
        ));
        let pkg = base.join("pkg");
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&pkg).expect("create pkg");
        let wasm = pkg.join("bundle.wasm");
        std::fs::write(&wasm, b"\0asm\x01\0\0\0").expect("write wasm");
        std::fs::write(pkg.join("huge.bin"), vec![7u8; 64]).expect("write huge");

        let canon_root = Arc::new(std::fs::canonicalize(&base).expect("canon root"));
        let store = StaticFileStore::with_max_bytes(canon_root, 32);

        let r1 = store.serve("/pkg/bundle.wasm").await.expect("first serve");
        assert_eq!(r1.status(), StatusCode::OK);
        assert_eq!(
            r1.headers().get(CACHE_CONTROL).and_then(|v| v.to_str().ok()),
            Some("public, max-age=3600")
        );
        // Remove file on disk; second request must hit the immutable `Bytes` cache.
        std::fs::remove_file(&wasm).expect("remove wasm");
        let r2 = store.serve("/pkg/bundle.wasm").await.expect("cached serve");
        assert_eq!(r2.status(), StatusCode::OK);
        assert!(
            store.serve("/pkg/huge.bin").await.is_none(),
            "oversized file must be rejected by cap"
        );
        let _ = std::fs::remove_dir_all(&base);
    }
}
