//! Zero-dependency localhost HTTP server compiling the exact same full NativeView `view!` widget app
//! on the host and streaming `0xD1561A71` `.chrono-timeline` archives straight into the iOS
//! `.appex`'s staging-fd hook.
//!
//! Endpoints:
//! - `GET /health` -> `200 OK` + current state text
//! - `POST /compile` -> body = dummy `.chrono-timeline` bytes, header `X-NV-Widget-Kind` -> returns
//!   spliced `0xD1561A71` `.chrono-timeline` bytes
//! - `POST /action` -> header `X-NV-Action-Id`, body = payload -> mutates server state & returns `200 OK`

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const MAX_REQUEST_BODY_BYTES: usize = 8 * 1024 * 1024;

use nv_chrono_widgets_demo::{compile_widget_archive, DemoState};

fn main() {
    let port: u16 = std::env::args()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(18787);
    let addr = format!("127.0.0.1:{port}");
    let listener = match TcpListener::bind(&addr) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("failed to bind {addr}: {e}");
            std::process::exit(1);
        }
    };
    eprintln!("chrono-widgets-server listening on http://{addr}");

    let state = Arc::new(Mutex::new(DemoState::default()));
    for stream in listener.incoming().flatten() {
        let st = Arc::clone(&state);
        std::thread::spawn(move || handle_client(stream, &st));
    }
}

fn handle_client(mut stream: TcpStream, state: &Mutex<DemoState>) {
    let Some((method, path, headers, body)) = read_http_request(&mut stream) else {
        return;
    };
    match (method.as_str(), path.as_str()) {
        ("GET", "/health") => {
            let text = state.lock().map(|g| g.encode_text()).unwrap_or_default();
            write_http_response(&mut stream, 200, "text/plain; charset=utf-8", text.as_bytes());
        }
        ("POST", "/action") => {
            let action_id = headers.get("x-nv-action-id").cloned().unwrap_or_default();
            let payload = String::from_utf8_lossy(&body).into_owned();
            let snapshot = if let Ok(mut g) = state.lock() {
                g.apply_action(&action_id, &payload);
                eprintln!("[server] action={action_id} payload={payload:?} -> {:?}", *g);
                g.encode_text()
            } else {
                String::new()
            };
            write_http_response(&mut stream, 200, "text/plain; charset=utf-8", snapshot.as_bytes());
        }
        ("POST", "/compile") => {
            let hdr_kind = headers.get("x-nv-widget-kind").map(String::as_str).unwrap_or("");
            let kind_owned = if !hdr_kind.is_empty() {
                hdr_kind.to_owned()
            } else {
                nativeview_widgets_chrono_archive::ArchiveTemplate::from_archive_bytes(&body)
                    .ok()
                    .and_then(|t| t.widget_kind)
                    .unwrap_or_else(|| "holo_studio".to_owned())
            };
            let kind = kind_owned.as_str();
            let snap = state.lock().map(|g| g.clone()).unwrap_or_default();
            match compile_widget_archive(kind, &body, &snap) {
                Ok(out) => {
                    eprintln!(
                        "[server] compiled kind={kind} dummy={}B -> spliced={}B (edition={}, refract={}, meta={}, tab={})",
                        body.len(),
                        out.len(),
                        snap.edition,
                        snap.refract_count,
                        snap.metaball_count,
                        snap.holo_tab
                    );
                    write_http_response(&mut stream, 200, "application/octet-stream", &out);
                }
                Err(e) => {
                    eprintln!("[server] compile error kind={kind}: {e}");
                    write_http_response(
                        &mut stream,
                        500,
                        "text/plain; charset=utf-8",
                        format!("compile error: {e}").as_bytes(),
                    );
                }
            }
        }
        _ => {
            write_http_response(&mut stream, 404, "text/plain; charset=utf-8", b"not found");
        }
    }
}

fn read_http_request(
    stream: &mut TcpStream,
) -> Option<(String, String, HashMap<String, String>, Vec<u8>)> {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
    let mut buf = Vec::with_capacity(4096);
    let mut tmp = [0u8; 4096];
    let header_end = loop {
        let n = stream.read(&mut tmp).ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&tmp[..n]);
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break pos + 4;
        }
        if buf.len() > 64 * 1024 {
            return None;
        }
    };

    let head = std::str::from_utf8(&buf[..header_end - 4]).ok()?;
    let mut lines = head.lines();
    let req_line = lines.next()?;
    let mut parts = req_line.split_whitespace();
    let method = parts.next()?.to_owned();
    let path = parts.next()?.to_owned();

    let mut headers = HashMap::new();
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_owned());
        }
    }
    let content_len: usize = headers
        .get("content-length")
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    if content_len > MAX_REQUEST_BODY_BYTES {
        return None;
    }
    let mut body = buf[header_end..].to_vec();
    while body.len() < content_len {
        let n = stream.read(&mut tmp).ok()?;
        if n == 0 {
            break;
        }
        body.extend_from_slice(&tmp[..n]);
    }
    body.truncate(content_len);
    Some((method, path, headers, body))
}

fn write_http_response(stream: &mut TcpStream, status: u16, content_type: &str, body: &[u8]) {
    let reason = match status {
        200 => "OK",
        404 => "Not Found",
        _ => "Internal Server Error",
    };
    let head = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(body);
    let _ = stream.flush();
}
