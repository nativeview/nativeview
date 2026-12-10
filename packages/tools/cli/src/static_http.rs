//! Minimal stdlib static HTTP/1.1 file server shared by `cargo nv docs dev` and `nv dev`
//! (percent-decoded, `..`-safe paths, directory-index resolution, optional `404.html`, prefix
//! mounts of other directories, `no-store` caching and an optional redirect hook evaluated per
//! request).

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};
use std::thread;
use std::time::Duration;

use nativeview_tables::client_hints::{
    SSR_ACCEPT_CH_HEADER, SSR_CRITICAL_CH_HEADER, SSR_VARY_HEADER,
};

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

/// Serves `root` on `listener` forever, one thread per connection. Requests hold a read lock on
/// `rebuild_lock` so a writer can swap files atomically.
pub(crate) fn serve(
    listener: TcpListener,
    root: PathBuf,
    rebuild_lock: Arc<RwLock<()>>,
    redirect: Option<Redirect>,
) {
    serve_mounted(listener, root, Vec::new(), rebuild_lock, redirect);
}

/// `nv serve <dir>`: serves `dir` on `bind:port` until interrupted.
pub(crate) fn cmd_serve(dir: PathBuf, bind: &str, port: u16) {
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
    println!("Serving {} at http://{bind}:{port}/", dir.display());
    serve(listener, dir, Arc::new(RwLock::new(())), None);
}

/// [`serve`] with `mounts` checked before `root`.
pub(crate) fn serve_mounted(
    listener: TcpListener,
    root: PathBuf,
    mounts: Vec<Mount>,
    rebuild_lock: Arc<RwLock<()>>,
    redirect: Option<Redirect>,
) {
    let mounts = Arc::new(mounts);
    for incoming in listener.incoming() {
        let Ok(stream) = incoming else { continue };
        let root = root.clone();
        let mounts = Arc::clone(&mounts);
        let lock = Arc::clone(&rebuild_lock);
        let redirect = redirect.clone();
        thread::spawn(move || {
            let _ = handle_connection(stream, &root, &mounts, &lock, redirect.as_deref());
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

fn handle_connection(
    mut stream: TcpStream,
    root: &Path,
    mounts: &[Mount],
    rebuild_lock: &RwLock<()>,
    redirect: Option<&RedirectFn>,
) -> std::io::Result<()> {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut request_line = String::new();
    if reader.read_line(&mut request_line)? == 0 {
        return Ok(());
    }
    let mut host = None;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line)? == 0 || line.trim_end().is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':')
            && name.trim().eq_ignore_ascii_case("host")
        {
            host = Some(value.trim().to_owned());
        }
    }
    let target = request_line.split_whitespace().nth(1).unwrap_or("/");

    if let Some(location) = redirect.and_then(|r| r(target, host.as_deref())) {
        let header = format!(
            "HTTP/1.1 302 Found\r\nLocation: {location}\r\nContent-Length: 0\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n"
        );
        return stream.write_all(header.as_bytes());
    }

    let path_only = target.split('?').next().unwrap_or("/");
    let _read_guard = rebuild_lock.read();
    let (status, file_path) = resolve_request(root, mounts, path_only);
    match file_path.and_then(|p| fs::read(&p).ok().map(|body| (p, body))) {
        Some((resolved, body)) => {
            let mime = mime_type_for(&resolved);
            let header = format_response_headers(status, mime, body.len());
            stream.write_all(header.as_bytes())?;
            stream.write_all(&body)
        }
        None => {
            let body = b"Not Found";
            let header = format!(
                "HTTP/1.1 404 Not Found\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            stream.write_all(header.as_bytes())?;
            stream.write_all(body)
        }
    }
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
            Ok(decoded) if !decoded.contains(['/', '\\']) && decoded != "." && decoded != ".." => rel.push(decoded),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_are_percent_decoded_contained_and_mounts_fall_back_to_the_root() {
        let base = std::env::temp_dir().join(format!("nv_static_http_{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let (root, app) = (base.join("root"), base.join("app-assets"));
        fs::create_dir_all(root.join("assets")).expect("root");
        fs::create_dir_all(app.join("icons")).expect("app");
        fs::write(root.join("index.html"), "idx").expect("index");
        fs::write(root.join("assets/shell.png"), "shell").expect("shell asset");
        fs::write(app.join("icons/a b.png"), "app").expect("app asset");
        fs::write(base.join("secret.txt"), "secret").expect("secret");
        let mounts = vec![("/assets/".to_owned(), app.clone())];

        let hit = |p: &str| resolve_request(&root, &mounts, p);
        assert_eq!(hit("/assets/icons/a%20b.png"), ("200 OK", Some(app.join("icons/a b.png"))));
        assert_eq!(hit("/assets/shell.png"), ("200 OK", Some(root.join("assets/shell.png"))));
        assert_eq!(hit("/"), ("200 OK", Some(root.join("index.html"))));
        for escape in [
            "/assets/../secret.txt", "/assets/%2e%2e/secret.txt", "/assets/..%2Fsecret.txt", "/%2e%2e/secret.txt",
            "/assets/icons%2Fa%20b.png", "/assets/a%5Cb", "/assets/a%00b", "/assets/%zz", "/assets/%ff",
        ] {
            let (status, file) = hit(escape);
            assert_eq!(status, "404 Not Found", "{escape}");
            assert!(file.is_none(), "{escape}");
        }
        assert_eq!(resolve_static_file(&root, "/assets/missing.png").0, "404 Not Found");
        let _ = fs::remove_dir_all(&base);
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
}
