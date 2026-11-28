//! Safe static asset responder for serving `hosts/web-shell` Studio WASM bundles alongside
//! `SyncLiveHttpService` over the same HTTPS/2 origin.

use std::path::{Component, Path, PathBuf};

use bytes::Bytes;
use http::header::{CACHE_CONTROL, CONTENT_LENGTH, CONTENT_TYPE};
use http::{Response, StatusCode};
use nve_http_hyper::HttpBody;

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

fn resolve_safe_path(root: &Path, uri_path: &str) -> Option<PathBuf> {
    let trimmed = uri_path.trim_start_matches('/');
    let rel = if trimmed.is_empty() {
        "index.html"
    } else {
        trimmed
    };
    let mut joined = PathBuf::from(root);
    for comp in Path::new(rel).components() {
        match comp {
            Component::Normal(seg) => joined.push(seg),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    if joined.is_dir() {
        joined.push("index.html");
    }
    Some(joined)
}

pub(crate) async fn serve_static_file(root: &Path, uri_path: &str) -> Option<Response<HttpBody>> {
    let file_path = resolve_safe_path(root, uri_path)?;
    let ct = content_type_for_path(&file_path);
    let bytes = tokio::task::spawn_blocking(move || std::fs::read(&file_path))
        .await
        .ok()?
        .ok()?;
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
