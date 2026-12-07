//! Safe static asset responder for serving `hosts/web-shell` Studio WASM bundles alongside
//! `SyncLiveHttpService` over HTTPS/2 or the static-only loopback HTTP listener.

use core::convert::Infallible;
use core::future::Future;
use core::pin::Pin;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use bytes::Bytes;
use http::header::{CACHE_CONTROL, CONTENT_LENGTH, CONTENT_TYPE};
use http::{Method, Request, Response, StatusCode};
use hyper::body::Incoming;
use hyper::service::Service;
use nativeview_http_hyper::HttpBody;

/// Hard cap on any static file read into memory (64 MiB; covers debug WASM bundles with debuginfo).
pub(crate) const MAX_STATIC_FILE_BYTES: u64 = 64 * 1024 * 1024;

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

fn read_verified_file(canon_root: &Path, rel: &Path) -> Option<(PathBuf, Vec<u8>)> {
    let mut joined = canon_root.join(rel);
    if joined.is_dir() {
        joined.push("index.html");
    }
    let canon_path = std::fs::canonicalize(&joined).ok()?;
    if !canon_path.starts_with(canon_root) {
        return None;
    }
    let meta = std::fs::metadata(&canon_path).ok()?;
    if !meta.is_file() || meta.len() > MAX_STATIC_FILE_BYTES {
        return None;
    }
    let bytes = std::fs::read(&canon_path).ok()?;
    Some((canon_path, bytes))
}

pub(crate) async fn serve_static_file(
    canon_root: Arc<PathBuf>,
    uri_path: &str,
) -> Option<Response<HttpBody>> {
    let rel = resolve_safe_rel(uri_path)?;
    let (canon_path, bytes) =
        tokio::task::spawn_blocking(move || read_verified_file(&canon_root, &rel))
            .await
            .ok()??;
    let ct = content_type_for_path(&canon_path);
    let cache = if uri_path.contains("/pkg/") && !uri_path.ends_with("manifest.json") {
        "public, max-age=3600"
    } else {
        "no-cache"
    };
    let len = bytes.len();
    Response::builder()
        .status(StatusCode::OK)
        .header(CONTENT_TYPE, ct)
        .header(CONTENT_LENGTH, len)
        .header(CACHE_CONTROL, cache)
        .body(HttpBody::full(Bytes::from(bytes)))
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
    pub(crate) web_dir: Arc<PathBuf>,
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
                && let Some(resp) = serve_static_file(Arc::clone(&this.web_dir), path).await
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
        let ok = read_verified_file(&canon_root, Path::new("index.html")).expect("index ok");
        assert_eq!(ok.1, b"<html>ok</html>");

        #[cfg(unix)]
        {
            let link = root.join("escape.txt");
            std::os::unix::fs::symlink(&outside, &link).expect("create symlink");
            assert!(
                read_verified_file(&canon_root, Path::new("escape.txt")).is_none(),
                "symlink escaping canonicalized root must be rejected"
            );
        }
        let _ = std::fs::remove_dir_all(&base);
    }
}
