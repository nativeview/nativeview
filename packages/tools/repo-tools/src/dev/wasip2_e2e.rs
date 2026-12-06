//! `wasip2-e2e <component.wasm>`: live `wasmtime serve` E2E of the WASI P2 issues component
//! (`suite_rust_wasip2` in scripts/check-suites.sh): auth, CORS preflight, > 64 KiB responses,
//! chunked request bodies and the 1 MiB body limit.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use crate::util::{fail, io, Res};

const ORIGIN: &str = "http://127.0.0.1:8080";
const BEARER: &str = "Bearer native-demo-bearer";
const LIST: &str = "/rpc/issues.v1.Issues/List";

/// One HTTP/1.1 response: status, lower-cased headers, decoded body.
pub struct Response {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Response {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
    }
}

fn bad(msg: impl std::fmt::Display) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidData, msg.to_string())
}

/// Reads one response (Content-Length, chunked, or until close).
pub fn read_response(r: &mut impl BufRead) -> std::io::Result<Response> {
    let mut line = String::new();
    r.read_line(&mut line)?;
    let status = line.split_whitespace().nth(1).and_then(|s| s.parse().ok()).ok_or_else(|| bad(format!("bad status line {line:?}")))?;
    let mut headers = Vec::new();
    loop {
        let mut h = String::new();
        if r.read_line(&mut h)? == 0 || h.trim().is_empty() {
            break;
        }
        if let Some((k, v)) = h.split_once(':') {
            headers.push((crate::util::lower(k.trim()), v.trim().to_string()));
        }
    }
    let get = |n: &str| headers.iter().find(|(k, _)| k == n).map(|(_, v)| v.clone());
    let mut body = Vec::new();
    if get("transfer-encoding").is_some_and(|v| v.eq_ignore_ascii_case("chunked")) {
        loop {
            let mut size = String::new();
            r.read_line(&mut size)?;
            let n = usize::from_str_radix(size.trim().split(';').next().unwrap_or(""), 16).map_err(bad)?;
            let mut chunk = vec![0; n + 2];
            r.read_exact(&mut chunk)?;
            if n == 0 {
                break;
            }
            body.extend_from_slice(&chunk[..n]);
        }
    } else if let Some(len) = get("content-length") {
        body.resize(len.parse().map_err(bad)?, 0);
        r.read_exact(&mut body)?;
    } else {
        r.read_to_end(&mut body)?;
    }
    Ok(Response { status, headers, body })
}

/// Sends `head` (request line + headers, without the blank line) and `body` on a fresh
/// connection (`Connection: close`) and reads the response.
pub fn request(port: u16, head: &str, body: &[u8]) -> std::io::Result<Response> {
    let mut s = TcpStream::connect(("127.0.0.1", port))?;
    s.set_read_timeout(Some(Duration::from_secs(10)))?;
    s.write_all(format!("{head}\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n").as_bytes())?;
    // A server that rejects a body early (413) may close before it is fully sent: read its answer anyway.
    let sent = s.write_all(body);
    read_response(&mut BufReader::new(s)).or_else(|e| sent.and(Err(e)))
}

fn post(port: u16, path: &str, headers: &[&str], body: &[u8]) -> std::io::Result<Response> {
    let mut head = format!("POST {path} HTTP/1.1\r\nContent-Length: {}", body.len());
    for h in headers {
        head.push_str("\r\n");
        head.push_str(h);
    }
    request(port, &head, body)
}

struct Server(Child);

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn check(ok: bool, msg: impl FnOnce() -> String) -> Res<()> {
    if ok { Ok(()) } else { fail(msg()) }
}

pub fn run(wasm: &Path) -> Res<()> {
    let port = io(TcpListener::bind("127.0.0.1:0").and_then(|l| l.local_addr()), wasm)?.port();
    let addr = format!("127.0.0.1:{port}");
    let mut server = Server(io(
        Command::new("wasmtime")
            .args(["serve", "-S", "common", "--addr", &addr])
            .arg(wasm)
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn(),
        wasm,
    )?);
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Ok(Some(st)) = server.0.try_wait() {
            let mut err = String::new();
            if let Some(mut e) = server.0.stderr.take() {
                let _ = e.read_to_string(&mut err);
            }
            return fail(format!("wasmtime serve exited early ({st}): {err}"));
        }
        if TcpStream::connect_timeout(&addr.parse().map_err(|e| crate::util::Fail { code: 1, msg: format!("{e}") })?, Duration::from_millis(200)).is_ok() {
            break;
        }
        if Instant::now() > deadline {
            return fail(format!("wasmtime serve failed to bind {addr} within 10s"));
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let e = |r: std::io::Result<Response>, what: &str| r.map_err(|err| crate::util::Fail { code: 1, msg: format!("{what}: {err}") });

    // 1. Authenticated CBOR list (empty map 0xa0) -> 200 application/cbor.
    let r = e(post(port, LIST, &["Content-Type: application/cbor", &format!("Authorization: {BEARER}")], &[0xa0]), "list")?;
    check(r.status == 200, || format!("list: expected 200, got {}: {:?}", r.status, String::from_utf8_lossy(&r.body)))?;
    check(r.header("content-type").is_some_and(|v| v.starts_with("application/cbor")), || format!("list: {:?}", r.headers))?;
    check(!r.body.is_empty(), || "list: expected a non-empty CBOR issue list".into())?;
    // 2. Unauthenticated -> 401.
    let r = e(post(port, LIST, &["Content-Type: application/cbor", &format!("Origin: {ORIGIN}")], &[0xa0]), "unauthenticated")?;
    check(r.status == 401, || format!("unauthenticated: expected 401, got {}", r.status))?;
    // 3. CORS preflight -> 204 with Access-Control-Allow-Origin.
    let r = e(
        request(port, &format!("OPTIONS {LIST} HTTP/1.1\r\nOrigin: {ORIGIN}\r\nAccess-Control-Request-Method: POST"), &[]),
        "preflight",
    )?;
    check(r.status == 204, || format!("preflight: expected 204, got {}", r.status))?;
    check(r.header("access-control-allow-origin") == Some(ORIGIN), || format!("preflight: {:?}", r.headers))?;
    // 4. > 64 KiB response: FixtureBlob(u32 98304 = CBOR 0x1a00018000) -> 200, > 96 KiB.
    let r = e(
        post(port, "/rpc/wasi.v1.Fixture/Blob", &["Content-Type: application/cbor", &format!("Authorization: {BEARER}")], &[0x1a, 0, 1, 0x80, 0]),
        "blob",
    )?;
    check(r.status == 200, || format!("blob: expected 200, got {}", r.status))?;
    check(r.body.len() > 96 * 1024, || format!("blob: expected > 96 KiB, got {} bytes", r.body.len()))?;
    // 5. Chunked request body -> 200.
    let r = e(
        request(
            port,
            &format!("POST {LIST} HTTP/1.1\r\nContent-Type: application/cbor\r\nAuthorization: {BEARER}\r\nTransfer-Encoding: chunked"),
            b"1\r\n\xa0\r\n0\r\n\r\n",
        ),
        "chunked",
    )?;
    check(r.status == 200 && !r.body.is_empty(), || format!("chunked: expected 200 with a body, got {}", r.status))?;
    // 6. Body over ServerConfig::max_body_bytes (1 MiB) -> 413 with CORS.
    let big = vec![0u8; 1024 * 1024 + 64];
    let r = e(
        post(port, LIST, &["Content-Type: application/cbor", &format!("Origin: {ORIGIN}"), &format!("Authorization: {BEARER}")], &big),
        "oversized",
    )?;
    check(r.status == 413, || format!("oversized: expected 413, got {}", r.status))?;
    check(r.header("access-control-allow-origin") == Some(ORIGIN), || format!("oversized: {:?}", r.headers))?;
    println!("wasip2-e2e: 6/6 wasmtime serve checks passed");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::read_response;

    #[test]
    fn reads_content_length_chunked_and_close_delimited_bodies() {
        let r = read_response(&mut &b"HTTP/1.1 200 OK\r\nContent-Length: 3\r\nX-A: b\r\n\r\nabcdef"[..]).expect("cl");
        assert_eq!((r.status, r.body.as_slice(), r.header("x-a")), (200, &b"abc"[..], Some("b")));
        let r = read_response(&mut &b"HTTP/1.1 201 Created\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n2;x=y\r\nde\r\n0\r\n\r\n"[..]).expect("chunked");
        assert_eq!((r.status, r.body.as_slice()), (201, &b"abcde"[..]));
        let r = read_response(&mut &b"HTTP/1.1 413 Payload Too Large\r\n\r\nrest"[..]).expect("close");
        assert_eq!((r.status, r.body.as_slice()), (413, &b"rest"[..]));
        assert!(read_response(&mut &b"garbage\r\n\r\n"[..]).is_err());
    }
}
