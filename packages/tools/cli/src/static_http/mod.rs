//! Minimal stdlib static HTTP/1.1 file server shared by `cargo nv docs dev`, `nv dev`, and
//! `nv serve [--release]` (percent-decoded, `..`-safe paths, directory-index resolution, optional
//! `404.html`, prefix mounts, dev `no-store` mode, and `--release` production caching, strong
//! `ETag`/`304 Not Modified`, Early Hints `Link`, `Use-As-Dictionary`, and `.dcb`/`.br`/`.gz`
//! content negotiation).

mod release;
#[cfg(test)]
mod early_hints_tests;
#[cfg(test)]
mod tests;

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};
use std::thread;
use std::time::Duration;

use nativeview_web_delivery::client_hints::{
    SSR_ACCEPT_CH_HEADER, SSR_CRITICAL_CH_HEADER, SSR_VARY_HEADER,
};

use release::{RequestHeaders, write_release_response};

/// Operating mode for the static HTTP file server.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ServeMode {
    /// Development mode: `Cache-Control: no-store`, raw bytes, no precompressed negotiation.
    #[default]
    Dev,
    /// Production-faithful mode (`nv serve --release`): `immutable`/`must-revalidate` caching,
    /// strong `ETag`/`304`, `Link` Early Hints, `Use-As-Dictionary`, and `.dcb`/`.br`/`.gz`.
    Release,
}

/// Maps a request target (`/path?query`) and its `Host` header to a `302` location, or `None` to
/// serve the file.
pub(crate) type RedirectFn = dyn Fn(&str, Option<&str>) -> Option<String> + Send + Sync;
pub(crate) type Redirect = Arc<RedirectFn>;

/// Redirects `/` (preserving query parameters) to `/<web_index>` when an app uses a custom index
/// filename (e.g. `app.html` instead of `index.html`).
pub(crate) fn custom_index_redirect(web_index: &str) -> Option<Redirect> {
    (web_index != "index.html").then(|| {
        let target_index = format!("/{web_index}");
        Arc::new(move |req_target: &str, _host: Option<&str>| {
            let (path_only, query) = match req_target.split_once('?') {
                Some((p, q)) => (p, Some(q)),
                None => (req_target, None),
            };
            if path_only == "/" {
                Some(match query {
                    Some(q) => format!("{target_index}?{q}"),
                    None => target_index.clone(),
                })
            } else {
                None
            }
        }) as Redirect
    })
}

/// A URL path prefix (`/assets/`) served from a directory outside the root; a miss falls back to
/// the root.
pub(crate) type Mount = (String, PathBuf);

/// Serves `root` on `listener` forever in dev (`no-store`) mode, one thread per connection.
pub(crate) fn serve(
    listener: TcpListener,
    root: PathBuf,
    rebuild_lock: Arc<RwLock<()>>,
    redirect: Option<Redirect>,
) {
    serve_with_mode(listener, root, Vec::new(), rebuild_lock, redirect, ServeMode::Dev);
}

/// `nv serve <dir> [--release]`: serves `dir` on `bind:port` until interrupted.
pub(crate) fn cmd_serve(dir: PathBuf, bind: &str, port: u16, release: bool) {
    if !dir.is_dir() {
        eprintln!("error: not a directory: {}", dir.display());
        std::process::exit(2);
    }
    let listener = match TcpListener::bind((bind, port)) {
        Ok(l) => l,
        Err(err) => {
            eprintln!("error: cannot bind {bind}:{port}: {err}");
            std::process::exit(1);
        }
    };
    let mode = if release { ServeMode::Release } else { ServeMode::Dev };
    let mode_label = if release { " [release]" } else { "" };
    println!("Serving {} at http://{bind}:{port}/{mode_label}", dir.display());
    serve_with_mode(listener, dir, Vec::new(), Arc::new(RwLock::new(())), None, mode);
}

/// [`serve`] with `mounts` checked before `root`.
pub(crate) fn serve_mounted(
    listener: TcpListener,
    root: PathBuf,
    mounts: Vec<Mount>,
    rebuild_lock: Arc<RwLock<()>>,
    redirect: Option<Redirect>,
) {
    serve_with_mode(listener, root, mounts, rebuild_lock, redirect, ServeMode::Dev);
}

/// Serves `root` + `mounts` on `listener` in the requested [`ServeMode`].
pub(crate) fn serve_with_mode(
    listener: TcpListener,
    root: PathBuf,
    mounts: Vec<Mount>,
    rebuild_lock: Arc<RwLock<()>>,
    redirect: Option<Redirect>,
    mode: ServeMode,
) {
    let mounts = Arc::new(mounts);
    for incoming in listener.incoming() {
        let Ok(stream) = incoming else { continue };
        let root = root.clone();
        let mounts = Arc::clone(&mounts);
        let lock = Arc::clone(&rebuild_lock);
        let redirect = redirect.clone();
        thread::spawn(move || {
            let _ = handle_connection(stream, &root, &mounts, &lock, redirect.as_deref(), mode);
        });
    }
}

/// Resolves `req_path` in the first mount whose prefix it starts with (a hit only), else under
/// `root` ([`resolve_static_file`]).
pub(crate) fn resolve_request(
    root: &Path,
    mounts: &[Mount],
    req_path: &str,
) -> (&'static str, Option<PathBuf>) {
    for (prefix, dir) in mounts {
        if let Some(rest) = req_path.strip_prefix(prefix.as_str())
            && let ("200 OK", Some(file)) = resolve_static_file(dir, rest)
        {
            return ("200 OK", Some(file));
        }
    }
    resolve_static_file(root, req_path)
}

pub(crate) fn handle_connection(
    mut stream: TcpStream,
    root: &Path,
    mounts: &[Mount],
    rebuild_lock: &RwLock<()>,
    redirect: Option<&RedirectFn>,
    mode: ServeMode,
) -> std::io::Result<()> {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut request_line = String::new();
    if reader.read_line(&mut request_line)? == 0 {
        return Ok(());
    }
    let mut req_headers = RequestHeaders::default();
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line)? == 0 || line.trim_end().is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            let name = name.trim();
            let value = value.trim();
            if name.eq_ignore_ascii_case("host") {
                req_headers.host = Some(value.to_owned());
            } else if name.eq_ignore_ascii_case("accept-encoding") {
                if !value.is_empty() {
                    match &mut req_headers.accept_encoding {
                        Some(existing) => {
                            existing.push_str(", ");
                            existing.push_str(value);
                        }
                        None => req_headers.accept_encoding = Some(value.to_owned()),
                    }
                }
            } else if name.eq_ignore_ascii_case("available-dictionary") {
                if req_headers.available_dictionary.is_some() {
                    req_headers.available_dictionary_duplicate = true;
                } else {
                    req_headers.available_dictionary = Some(value.to_owned());
                }
            } else if name.eq_ignore_ascii_case("if-none-match") && !value.is_empty() {
                match &mut req_headers.if_none_match {
                    Some(existing) => {
                        existing.push_str(", ");
                        existing.push_str(value);
                    }
                    None => req_headers.if_none_match = Some(value.to_owned()),
                }
            }
        }
    }
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("GET");
    let target = parts.next().unwrap_or("/");
    let is_head = method.eq_ignore_ascii_case("HEAD");
    let is_http_1_1 = parts
        .next()
        .is_some_and(|v| v.eq_ignore_ascii_case("HTTP/1.1"));

    if let Some(location) = redirect.and_then(|r| r(target, req_headers.host.as_deref()))
        && !nativeview_web_delivery::manifest::contains_header_control_chars(&location)
    {
        let header = format!(
            "HTTP/1.1 302 Found\r\nLocation: {location}\r\nContent-Length: 0\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n"
        );
        return stream.write_all(header.as_bytes());
    }

    let path_only = target.split('?').next().unwrap_or("/");
    let _read_guard = rebuild_lock.read();
    let (status, file_path) = resolve_request(root, mounts, path_only);

    if mode == ServeMode::Release {
        return write_release_response(
            &mut stream,
            root,
            path_only,
            status,
            file_path.as_deref(),
            &req_headers,
            is_head,
            is_http_1_1,
        );
    }

    match file_path.and_then(|p| fs::read(&p).ok().map(|body| (p, body))) {
        Some((resolved, body)) => {
            let mime = mime_type_for(&resolved);
            let header = format_response_headers(status, mime, body.len());
            stream.write_all(header.as_bytes())?;
            if !is_head {
                stream.write_all(&body)?;
            }
            Ok(())
        }
        None => write_not_found(&mut stream, is_head),
    }
}

pub(super) fn write_not_found(stream: &mut TcpStream, is_head: bool) -> std::io::Result<()> {
    let body = b"Not Found";
    let header = format!(
        "HTTP/1.1 404 Not Found\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(header.as_bytes())?;
    if !is_head {
        stream.write_all(body)?;
    }
    Ok(())
}

/// Resolves `req_path` under `root` (percent-decoding each segment; ignoring `.`/`..` segments;
/// a segment that is malformed or decodes to a separator, NUL, `.` or `..` is a miss), falling
/// back to the directory's `index.html` and then `root/404.html`.
pub(crate) fn resolve_static_file(root: &Path, req_path: &str) -> (&'static str, Option<PathBuf>) {
    let mut rel = PathBuf::new();
    let mut valid = true;
    for seg in req_path.trim_start_matches('/').split('/') {
        if seg.is_empty() || seg == "." || seg == ".." {
            continue;
        }
        match nativeview_resources::percent_decode_path(seg) {
            Ok(decoded) if !decoded.contains(['/', '\\']) && decoded != "." && decoded != ".." => {
                rel.push(decoded)
            }
            _ => valid = false,
        }
    }
    if !valid {
        let fallback_404 = root.join("404.html");
        return ("404 Not Found", fallback_404.is_file().then_some(fallback_404));
    }

    let direct = root.join(&rel);
    if direct.is_file() {
        return ("200 OK", Some(direct));
    }
    let dir_index = direct.join("index.html");
    if dir_index.is_file() {
        return ("200 OK", Some(dir_index));
    }
    let fallback_404 = root.join("404.html");
    if fallback_404.is_file() {
        return ("404 Not Found", Some(fallback_404));
    }
    ("404 Not Found", None)
}

pub(crate) fn format_response_headers(status: &str, mime: &str, content_len: usize) -> String {
    if mime.starts_with("text/html") {
        format!(
            "HTTP/1.1 {status}\r\nContent-Type: {mime}\r\nContent-Length: {content_len}\r\nAccept-CH: {SSR_ACCEPT_CH_HEADER}\r\nCritical-CH: {SSR_CRITICAL_CH_HEADER}\r\nVary: {SSR_VARY_HEADER}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n"
        )
    } else {
        format!(
            "HTTP/1.1 {status}\r\nContent-Type: {mime}\r\nContent-Length: {content_len}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n"
        )
    }
}

pub(crate) fn mime_type_for(path: &Path) -> &'static str {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return "application/octet-stream";
    };
    if ext.eq_ignore_ascii_case("html") {
        "text/html; charset=utf-8"
    } else if ext.eq_ignore_ascii_case("js") || ext.eq_ignore_ascii_case("mjs") {
        "application/javascript; charset=utf-8"
    } else if ext.eq_ignore_ascii_case("wasm") {
        "application/wasm"
    } else if ext.eq_ignore_ascii_case("css") {
        "text/css; charset=utf-8"
    } else if ext.eq_ignore_ascii_case("json") || ext.eq_ignore_ascii_case("webmanifest") {
        "application/json; charset=utf-8"
    } else if ext.eq_ignore_ascii_case("xml") {
        "application/xml; charset=utf-8"
    } else if ext.eq_ignore_ascii_case("svg") {
        "image/svg+xml"
    } else if ext.eq_ignore_ascii_case("png") {
        "image/png"
    } else if ext.eq_ignore_ascii_case("md") {
        "text/markdown; charset=utf-8"
    } else if ext.eq_ignore_ascii_case("txt") {
        "text/plain; charset=utf-8"
    } else {
        "application/octet-stream"
    }
}
