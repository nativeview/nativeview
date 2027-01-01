//! Downloads never mix versions of a file, streams end where the body ends, and cookies stay within
//! their site.
#![cfg(test)]

#![cfg(not(target_arch = "wasm32"))]
#![allow(clippy::unwrap_used, clippy::disallowed_methods)]

use std::io::Write;
use std::thread;
use std::time::Duration;

use nativeview_abi::NvModStatus;
use nativeview_http::{
    CookieJar, DirectHttpEngine, HttpClient, HttpCookie, HttpCookieConfig, HttpCookieMode,
    HttpHeader, HttpHybrid, HttpRequest, HttpTransferState, ResumeToken, SsrfPolicy, parse_url,
};
use nativeview_test_support::loader_common::TempDirGuard;

mod support;
use support::{EventSinkGuard, download_request, resume_request, serve};

const WAIT: Duration = Duration::from_secs(10);

#[test]
fn a_partial_file_without_a_strong_validator_is_downloaded_again() {
    let sink = EventSinkGuard::install();
    let base = serve(|head, s| {
        assert!(!head.to_ascii_lowercase().contains("range"), "{head}");
        let _ = s.write_all(
            b"HTTP/1.1 200 OK\r\nContent-Length: 9\r\nConnection: close\r\n\r\nnew bytes",
        );
    });
    let tmp = TempDirGuard::new("http-v2-changed");
    let mut engine =
        DirectHttpEngine::with_client(HttpClient::with_ssrf_policy(SsrfPolicy::AllowLoopback));
    for (id, etag) in [("weak", Some("W/\"weak\"")), ("none", None)] {
        let partial = tmp.path().join(format!("{id}.part"));
        let dest = tmp.path().join(id);
        std::fs::write(&partial, b"old b").unwrap();
        let token = ResumeToken {
            url: base.clone(),
            etag: etag.map(Into::into),
            last_modified: None,
            bytes_written: 5,
            temp_path: partial.to_string_lossy().into_owned(),
            dest_path: dest.to_string_lossy().into_owned(),
            total_bytes: Some(15),
            service_task: None,
        };
        engine
            .resume_transfer(0, resume_request(id, token.encode_cbor().unwrap()))
            .unwrap();
        assert!(
            sink.capture
                .wait_state(id, HttpTransferState::Completed, WAIT)
                .is_some()
        );
        assert_eq!(std::fs::read(&dest).unwrap(), b"new bytes");
    }
}

#[test]
fn a_range_of_another_version_is_refused_and_callers_cannot_set_ranges() {
    let sink = EventSinkGuard::install();
    let base = serve(|head, s| {
        let lower = head.to_ascii_lowercase();
        if lower.contains("bytes=5-") {
            assert_eq!(lower.matches("\r\nrange:").count(), 1, "{head}");
            let _ = s.write_all(
                b"HTTP/1.1 206 Partial Content\r\nETag: \"v2\"\r\nContent-Range: bytes 5-9/10\r\nContent-Length: 5\r\nConnection: close\r\n\r\n56789",
            );
        } else {
            assert!(!lower.contains("range:"), "{head}");
            let _ =
                s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok");
        }
    });
    let tmp = TempDirGuard::new("http-v2-version");
    let partial = tmp.path().join("v.part");
    std::fs::write(&partial, b"01234").unwrap();
    let token = ResumeToken {
        url: base.clone(),
        etag: Some("\"v1\"".into()),
        last_modified: None,
        bytes_written: 5,
        temp_path: partial.to_string_lossy().into_owned(),
        dest_path: tmp.path().join("v").to_string_lossy().into_owned(),
        total_bytes: Some(10),
        service_task: None,
    };
    let mut engine =
        DirectHttpEngine::with_client(HttpClient::with_ssrf_policy(SsrfPolicy::AllowLoopback));
    let range = HttpHeader {
        name: "Range".into(),
        value: "bytes=1-2".into(),
    };
    let mut resume = resume_request("version", token.encode_cbor().unwrap());
    resume.headers.push(range.clone());
    engine.resume_transfer(0, resume).unwrap();
    let failed = sink
        .capture
        .wait_state("version", HttpTransferState::Failed, WAIT)
        .unwrap();
    assert!(failed.error_message.unwrap().contains("different version"));

    let mut fresh = download_request("fresh", base, &tmp.path().join("fresh"));
    fresh.headers.push(range);
    engine.start_download(0, fresh).unwrap();
    assert!(
        sink.capture
            .wait_state("fresh", HttpTransferState::Completed, WAIT)
            .is_some()
    );
}

#[test]
fn a_range_response_that_stops_short_never_completes_the_file() {
    let sink = EventSinkGuard::install();
    let base = serve(|_, s| {
        let _ = s.write_all(
            b"HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 5-9/*\r\nContent-Length: 5\r\nConnection: close\r\n\r\n56789",
        );
    });
    let tmp = TempDirGuard::new("http-v2-capped");
    let partial = tmp.path().join("capped.part");
    std::fs::write(&partial, b"01234").unwrap();
    let dest = tmp.path().join("capped.bin");
    let token = ResumeToken {
        url: base,
        etag: Some("\"v1\"".into()),
        last_modified: None,
        bytes_written: 5,
        temp_path: partial.to_string_lossy().into_owned(),
        dest_path: dest.to_string_lossy().into_owned(),
        total_bytes: Some(100),
        service_task: None,
    };
    let mut engine =
        DirectHttpEngine::with_client(HttpClient::with_ssrf_policy(SsrfPolicy::AllowLoopback));
    engine
        .resume_transfer(0, resume_request("capped", token.encode_cbor().unwrap()))
        .unwrap();
    let failed = sink
        .capture
        .wait_state("capped", HttpTransferState::Failed, WAIT)
        .unwrap();
    assert!(failed.error_message.unwrap().contains("10 of 100"));
    assert!(!dest.exists());
}

#[test]
fn the_end_of_a_stream_is_reported_without_further_credits() {
    let sink = EventSinkGuard::install();
    let base = serve(|head, s| {
        let _ = s.write_all(if head.contains("/empty") {
            b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n" as &[u8]
        } else if head.contains("/chunked") {
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n4\r\ndata\r\n0\r\n\r\n"
        } else {
            b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\nConnection: close\r\n\r\ndata"
        });
    });
    let mut engine =
        DirectHttpEngine::with_client(HttpClient::with_ssrf_policy(SsrfPolicy::AllowLoopback));
    for (path, credits, body) in [
        ("empty", 0, b"" as &[u8]),
        ("sized", 4, b"data"),
        ("chunked", 4, b"data"),
    ] {
        let id = engine
            .open_stream(0, HttpRequest::get(format!("{base}/{path}")), credits)
            .unwrap();
        assert_eq!(
            sink.capture.wait_closed(id, WAIT),
            Some(NvModStatus::Ok),
            "{path}"
        );
        assert_eq!(sink.capture.body_of(id), body, "{path}");
    }
    // The byte read ahead is not delivered before there are credits for it.
    let id = engine
        .open_stream(0, HttpRequest::get(format!("{base}/sized")), 3)
        .unwrap();
    assert!(sink.capture.wait_for(WAIT, |c| c.body_of(id).len() == 3));
    thread::sleep(Duration::from_millis(100));
    assert_eq!(sink.capture.body_of(id), b"dat");
    engine.grant_read_credits(id, 1).unwrap();
    assert_eq!(sink.capture.wait_closed(id, WAIT), Some(NvModStatus::Ok));
    assert_eq!(sink.capture.body_of(id), b"data");
}

#[test]
fn cookies_never_reach_unrelated_sites_through_a_public_suffix() {
    let jar = CookieJar::new(&HttpCookieConfig {
        mode: HttpCookieMode::Ephemeral,
        storage_path: None,
    });
    let host = |name: &str| parse_url(&format!("https://{name}/"), 4096).unwrap();
    for (from, domain, reaches) in [
        ("evil.com", "com", None),
        ("evil.co.uk", "co.uk", None),
        ("evil.github.io", ".github.io", None),
        ("app.intranet", "intranet", None),
        ("a.shop.co.uk", "shop.co.uk", Some("b.shop.co.uk")),
        ("a.example.com", ".EXAMPLE.com", Some("example.com")),
    ] {
        for api in [false, true] {
            jar.clear();
            if api {
                let cookie = HttpCookie {
                    name: "k".into(),
                    value: "v".into(),
                    domain: Some(domain.into()),
                    ..HttpCookie::default()
                };
                assert_eq!(jar.set_cookie(&host(from), &cookie), reaches.is_some());
            } else {
                jar.store_response_headers(
                    &host(from),
                    &[HttpHeader {
                        name: "Set-Cookie".into(),
                        value: format!("k=v; Domain={domain}"),
                    }],
                );
            }
            assert_eq!(
                jar.cookie_header_for(&host(from)).is_some(),
                reaches.is_some(),
                "{from} {domain}"
            );
            if let Some(other) = reaches {
                assert!(jar.cookie_header_for(&host(other)).is_some(), "{other}");
            }
        }
    }
    // A site that is itself a public suffix keeps its cookies to itself.
    jar.clear();
    jar.store_response_headers(
        &host("github.io"),
        &[HttpHeader {
            name: "Set-Cookie".into(),
            value: "k=v; Domain=github.io".into(),
        }],
    );
    assert!(jar.cookie_header_for(&host("github.io")).is_some());
    assert!(jar.cookie_header_for(&host("evil.github.io")).is_none());
}
