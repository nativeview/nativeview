use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::thread;
use std::time::Duration;

use serde_json::json;

use super::*;

#[test]
fn secret_headers_never_appear_in_debug_or_curl_argv() {
    let secret = SecretValue::new("GITHUB_TOKEN", "ghp_super_secret_token_987654321");
    let req = HttpRequest::new(HttpMethod::Put, "https://api.example.com/upload")
        .header("Content-Type", "application/octet-stream")
        .secret_header("Authorization", secret)
        .body_file("/tmp/demo-artifact.tar.zst");

    let debug_str = format!("{req:?}");
    assert!(!debug_str.contains("ghp_super_secret_token_987654321"));
    assert!(debug_str.contains("<redacted:GITHUB_TOKEN>"));

    // Signed URL query strings and in-memory byte payloads must also be redacted in Debug.
    let signed_req = HttpRequest::new(
        HttpMethod::Post,
        "https://blob.core.windows.net/uploads/sub.zip?sig=TOP_SECRET_SAS&se=2026-12-31&token=JWT999",
    )
    .secret_header("Authorization", SecretValue::new("API_TOK", "Bearer MY_SECRET_BEARER"))
    .body_bytes(b"client_secret=SUPER_SECRET_BODY_PAYLOAD".to_vec());
    let signed_debug = format!("{signed_req:?}");
    assert!(!signed_debug.contains("TOP_SECRET_SAS"), "SAS query leaked: {signed_debug}");
    assert!(!signed_debug.contains("JWT999"), "token query leaked: {signed_debug}");
    assert!(!signed_debug.contains("MY_SECRET_BEARER"), "secret header leaked: {signed_debug}");
    assert!(!signed_debug.contains("SUPER_SECRET_BODY_PAYLOAD"), "body bytes leaked: {signed_debug}");
    assert!(signed_debug.contains("<redacted-query>"), "{signed_debug}");
    assert!(signed_debug.contains("<redacted 39 bytes>"), "{signed_debug}");

    let (argv, config) =
        build_curl_invocation(&req, Path::new("/tmp/hdrs.txt"), None, Some(Duration::from_secs(60)))
            .expect("curl invocation builds");

    assert!(argv.iter().all(|a| !a.contains("ghp_super_secret_token_987654321")));
    assert!(argv.contains(&"--globoff".to_owned()), "missing --globoff: {argv:?}");
    assert!(argv.windows(2).any(|w| w == ["--proto", "=http,https"]), "missing --proto: {argv:?}");
    assert!(
        argv.windows(2).any(|w| w == ["--proto-redir", "=http,https"]),
        "missing --proto-redir: {argv:?}"
    );
    assert!(argv.windows(2).any(|w| w == ["--config", "-"]));
    assert!(argv.windows(2).any(|w| w == ["--upload-file", "/tmp/demo-artifact.tar.zst"]));
    assert!(config.contains("header = \"Authorization: ghp_super_secret_token_987654321\"\n"));
    assert!(config.contains("url = \"https://api.example.com/upload\"\n"));
}

#[test]
fn curl_globoff_preserves_bracket_query_params_and_write_stdin_reaps_on_broken_pipe() {
    // 1. Live curl with bracket query param (`?filter[bundleId]=...`) must NOT glob-fail.
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
    let addr = listener.local_addr().expect("local addr");
    let server = thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("accept");
        let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
        let mut buf = [0u8; 4096];
        let n = stream.read(&mut buf).expect("read");
        let req_line = String::from_utf8_lossy(&buf[..n]).lines().next().unwrap_or("").to_owned();
        let resp = b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}";
        stream.write_all(resp).expect("write resp");
        req_line
    });

    let mut transport = CurlHttpTransport::new();
    let req = HttpRequest::new(
        HttpMethod::Get,
        format!("http://{addr}/v1/apps?filter[bundleId]=com.acme.app&limit=1"),
    );
    let resp = transport.send(&req).expect("curl GET with bracket query succeeds");
    assert_eq!(resp.status, 200);
    let req_line = server.join().expect("server thread");
    assert!(
        req_line.contains("/v1/apps?filter[bundleId]=com.acme.app&limit=1"),
        "unexpected request line: {req_line}"
    );

    // 2. Child that closes stdin immediately and exits non-zero (BrokenPipe) must still be reaped
    //    and preserve its stderr output.
    #[cfg(unix)]
    {
        use std::process::{Command, Stdio};
        let child = Command::new("/bin/sh")
            .args(["-c", "exec 0<&-; echo 'curl-early-stderr' >&2; exit 22"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn sh");
        // Write a large payload so write_all reliably observes BrokenPipe after stdin closes.
        let big = vec![b'x'; 256 * 1024];
        let out = super::super::curl::write_stdin_and_wait(child, &big)
            .expect("write_stdin_and_wait must ignore BrokenPipe and reap child");
        assert_eq!(out.status.code(), Some(22));
        assert_eq!(String::from_utf8_lossy(&out.stderr).trim(), "curl-early-stderr");
    }
}

#[test]
fn post_file_uses_data_binary_at_path_and_rejects_crlf_injection() {
    let req = HttpRequest::new(HttpMethod::Post, "https://uploads.example.com/assets")
        .body_file("/tmp/app.dmg");
    let (argv, _) =
        build_curl_invocation(&req, Path::new("/tmp/h.txt"), None, None).expect("builds");
    assert!(argv.windows(2).any(|w| w == ["--request", "POST"]));
    assert!(argv.windows(2).any(|w| w == ["--data-binary", "@/tmp/app.dmg"]));

    let bad_hdr = HttpRequest::new(HttpMethod::Get, "https://example.com")
        .header("X-Test", "ok\r\nEvil: injected");
    assert!(matches!(
        build_curl_invocation(&bad_hdr, Path::new("/tmp/h.txt"), None, None),
        Err(HttpError::InvalidRequest(_))
    ));

    let bad_secret = HttpRequest::new(HttpMethod::Get, "https://example.com")
        .secret_header("Authorization", SecretValue::new("TOK", "Bearer abc\nurl = \"http://evil\""));
    assert!(matches!(
        build_curl_invocation(&bad_secret, Path::new("/tmp/h.txt"), None, None),
        Err(HttpError::InvalidRequest(_))
    ));
}

#[test]
fn parses_curl_header_dump_across_continue_and_redirect_blocks() {
    let dump = b"HTTP/1.1 100 Continue\r\n\r\n\
HTTP/1.1 302 Found\r\nLocation: https://cdn.example.com/final\r\n\r\n\
HTTP/2 201\r\ncontent-type: application/json\r\nETag: \"abc123\"\r\nX-Custom: a:b:c\r\n\r\n";

    let (status, headers) = parse_curl_header_dump(dump).expect("valid dump");
    assert_eq!(status, 201);
    let resp = HttpResponse { status, headers, body: Vec::new() };
    assert!(resp.is_success());
    assert_eq!(resp.header("Content-Type"), Some("application/json"));
    assert_eq!(resp.header("etag"), Some("\"abc123\""));
    assert_eq!(resp.header("X-Custom"), Some("a:b:c"));
    assert_eq!(resp.header("Location"), None);
}

#[test]
fn mock_transport_and_retry_honors_retry_after_and_idempotency() {
    let mut mock = MockHttpTransport::new();
    mock.push_json(429, &json!({"error": "rate_limited"}), vec![("Retry-After".to_owned(), "2".to_owned())])
        .push_json(503, &json!({"error": "unavailable"}), vec![])
        .push_json(200, &json!({"ok": true}), vec![("X-Attempt".to_owned(), "3".to_owned())]);

    let req = HttpRequest::new(HttpMethod::Get, "https://api.example.com/releases");
    let policy = RetryPolicy {
        max_attempts: 4,
        base_delay: Duration::from_millis(100),
        max_delay: Duration::from_secs(5),
    };
    let mut slept = Vec::new();
    let resp = send_with_retry(&mut mock, &req, &policy, |d| slept.push(d)).expect("retry succeeds");

    assert_eq!(resp.status, 200);
    assert_eq!(resp.header("x-attempt"), Some("3"));
    assert_eq!(mock.requests().len(), 3);
    assert_eq!(mock.remaining(), 0);
    // Attempt 0 got Retry-After: 2 -> 2s; Attempt 1 got 503 -> base_delay * 2^1 = 200ms.
    assert_eq!(slept, vec![Duration::from_secs(2), Duration::from_millis(200)]);

    // Non-idempotent POST must NOT retry on 503.
    let mut post_mock = MockHttpTransport::new();
    post_mock
        .push_json(503, &json!({"error": "unavailable"}), vec![])
        .push_json(200, &json!({"ok": true}), vec![]);
    let post_req = HttpRequest::new(HttpMethod::Post, "https://api.example.com/submit")
        .body_json(&json!({"release": "1.0.0"}))
        .expect("json body");
    let mut post_slept = Vec::new();
    let post_resp =
        send_with_retry(&mut post_mock, &post_req, &policy, |d| post_slept.push(d)).expect("post");
    assert_eq!(post_resp.status, 503);
    assert!(post_slept.is_empty());
    assert_eq!(post_mock.requests().len(), 1);
    assert_eq!(post_mock.remaining(), 1);
}

#[test]
fn curl_transport_round_trips_against_local_tcp_server() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
    let addr = listener.local_addr().expect("local addr");

    let dir = tempfile::tempdir().expect("tempdir");
    let upload_path = dir.path().join("payload.bin");
    let payload_bytes = b"binary-release-payload-\x00\x01\xff";
    fs::write(&upload_path, payload_bytes).expect("write upload file");

    let server = thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("accept");
        let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
        let mut buf = Vec::new();
        let mut chunk = [0u8; 4096];
        let header_end = loop {
            let n = stream.read(&mut chunk).expect("read");
            if n == 0 {
                break None;
            }
            buf.extend_from_slice(&chunk[..n]);
            if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                break Some(pos + 4);
            }
        }
        .expect("http headers");

        let headers_str = String::from_utf8_lossy(&buf[..header_end]).to_string();
        let content_len: usize = headers_str
            .lines()
            .find_map(|l| {
                let (k, v) = l.split_once(':')?;
                k.eq_ignore_ascii_case("content-length").then(|| v.trim().parse().ok())?
            })
            .unwrap_or(0);
        while buf.len() - header_end < content_len {
            let n = stream.read(&mut chunk).expect("read body");
            if n == 0 {
                break;
            }
            buf.extend_from_slice(&chunk[..n]);
        }
        let body_received = buf[header_end..header_end + content_len].to_vec();

        let resp = b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nX-Echo-Ok: yes\r\nContent-Length: 15\r\nConnection: close\r\n\r\n{\"stored\":true}";
        stream.write_all(resp).expect("write resp");
        (headers_str, body_received)
    });

    let mut transport = CurlHttpTransport::new();
    let req = HttpRequest::new(HttpMethod::Put, format!("http://{addr}/bucket/object.bin"))
        .header("X-Client", "nv-test")
        .secret_header("Authorization", SecretValue::new("TEST_SECRET", "Bearer secret-42"))
        .body_file(&upload_path);
    let resp = transport.send(&req).expect("curl PUT succeeds");
    assert_eq!(resp.status, 200);
    assert_eq!(resp.header("X-Echo-Ok"), Some("yes"));
    assert_eq!(resp.json::<serde_json::Value>().expect("json"), json!({"stored": true}));

    let (received_headers, received_body) = server.join().expect("server thread");
    assert!(received_headers.starts_with("PUT /bucket/object.bin HTTP/1."));
    assert!(received_headers.contains("Authorization: Bearer secret-42"));
    assert!(received_headers.contains("X-Client: nv-test"));
    assert_eq!(received_body, payload_bytes);
}
