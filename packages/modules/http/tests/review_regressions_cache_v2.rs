//! Regression tests for the cache and cookie findings of the v2 core review: HTTP-date parsing,
//! RFC 9111 storage rules, and the RFC 6265 cookie jar.

#![allow(clippy::unwrap_used, clippy::panic, clippy::disallowed_methods)]

use std::io::Write;
use std::net::TcpListener;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

use nativeview_http::{
    CacheLookup, CookieJar, HttpCacheConfig, HttpCachePolicy, HttpCacheStore, HttpClient,
    HttpClientConfig, HttpCookie, HttpCookieConfig, HttpCookieMode, HttpCookieSameSite, HttpHeader,
    HttpProtocol, HttpRequest, HttpResponse, SsrfPolicy, parse_http_date_ms, parse_url,
};
use nativeview_test_support::loader_common::TempDirGuard;

mod support;
use support::read_http_req_head;

#[test]
fn p0_4_parse_http_date_multibyte_utf8_never_panics() {
    assert_eq!(parse_http_date_ms("Sun, 06 🦀 1994 08:49:37 GMT"), None);
    assert_eq!(parse_http_date_ms("Sun, 06 éé 1994 08:49:37 GMT"), None);
    assert_eq!(parse_http_date_ms("Sunday, 06-🦀-94 08:49:37 GMT"), None);
    assert_eq!(parse_http_date_ms("Sun 🦀 6 08:49:37 1994"), None);
    assert_eq!(
        parse_http_date_ms("Sun, 06 Nov 1994 08:49:37 GMT"),
        Some(784_111_777_000)
    );
}

#[test]
fn p1_8_cache_skips_206_range_uses_effective_vary_strips_xorigin_and_bounds_disk() {
    let tmp = TempDirGuard::new("http-v2-p1-8");
    let origin_a = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr_a = origin_a.local_addr().unwrap();
    let origin_b = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr_b = origin_b.local_addr().unwrap();
    let hits_a = Arc::new(AtomicUsize::new(0));
    let hits_a_srv = Arc::clone(&hits_a);

    let srv_b = thread::spawn(move || {
        let (mut s, _) = origin_b.accept().unwrap();
        let head = read_http_req_head(&mut s).unwrap().to_ascii_lowercase();
        assert!(
            !head.contains("\nrange:"),
            "cross-origin redirect leaked Range"
        );
        assert!(
            !head.contains("\nif-range:"),
            "cross-origin redirect leaked If-Range"
        );
        assert!(
            !head.contains("\nif-none-match:"),
            "cross-origin redirect leaked If-None-Match"
        );
        assert!(
            !head.contains("\nif-modified-since:"),
            "cross-origin redirect leaked If-Modified-Since"
        );
        let _ =
            s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\nConnection: close\r\n\r\ndest");
    });

    let srv_a = thread::spawn(move || {
        for _ in 0..10 {
            let Ok((mut s, _)) = origin_a.accept() else {
                break;
            };
            let Some(head) = read_http_req_head(&mut s) else {
                continue;
            };
            let path = head
                .lines()
                .next()
                .unwrap_or("")
                .split_whitespace()
                .nth(1)
                .unwrap_or("/");
            if path == "/quit" {
                let _ = s.write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                );
                break;
            }
            hits_a_srv.fetch_add(1, Ordering::SeqCst);
            match path {
                "/partial" => {
                    let _ = s.write_all(
                        b"HTTP/1.1 206 Partial Content\r\nCache-Control: max-age=60\r\nContent-Range: bytes 0-3/10\r\nContent-Length: 4\r\nConnection: close\r\n\r\npart",
                    );
                }
                "/vary-cookie" => {
                    let cookie = head
                        .lines()
                        .find_map(|l| {
                            let (k, v) = l.split_once(':')?;
                            k.eq_ignore_ascii_case("cookie")
                                .then(|| v.trim().to_owned())
                        })
                        .unwrap_or_else(|| "none".into());
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nCache-Control: max-age=60\r\nVary: Cookie\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        cookie.len(),
                        cookie
                    );
                    let _ = s.write_all(resp.as_bytes());
                }
                "/redir" => {
                    let resp = format!(
                        "HTTP/1.1 302 Found\r\nLocation: http://{addr_b}/target\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    );
                    let _ = s.write_all(resp.as_bytes());
                }
                _ => {
                    let body = vec![b'X'; 512];
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nCache-Control: max-age=60\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = s.write_all(hdr.as_bytes());
                    let _ = s.write_all(&body);
                }
            }
        }
    });

    // 1. Disk-only cache (memory_capacity_bytes = 0) preserves multiple Vary variants & honors Vary: Cookie!
    let client = HttpClient::with_config(HttpClientConfig {
        ssrf_policy: SsrfPolicy::AllowLoopback,
        cache_config: Some(HttpCacheConfig {
            policy: HttpCachePolicy::UseProtocol,
            memory_capacity_bytes: 0,
            disk_capacity_bytes: 2048,
            disk_path: Some(tmp.path().to_string_lossy().into_owned()),
        }),
        cookie_config: Some(HttpCookieConfig {
            mode: HttpCookieMode::Ephemeral,
            storage_path: None,
        }),
        ..HttpClientConfig::default()
    });

    // 206 & Range never cached.
    let mut range_req = HttpRequest::get(format!("http://{addr_a}/partial"));
    range_req.headers.push(HttpHeader {
        name: "Range".into(),
        value: "bytes=0-3".into(),
    });
    assert_eq!(client.send(&range_req).unwrap().status, 206);
    assert_eq!(client.send(&range_req).unwrap().status, 206);
    assert_eq!(hits_a.load(Ordering::SeqCst), 2);

    // Vary: Cookie distinguishes jar cookies across memory_capacity_bytes=0 disk cache!
    let make_cookie = |val: &str| HttpCookie {
        name: "u".into(),
        value: val.into(),
        domain: None,
        path: Some("/".into()),
        expires_unix_ms: None,
        max_age_secs: Some(60),
        secure: false,
        http_only: false,
        same_site: HttpCookieSameSite::Lax,
    };
    let vc_url = format!("http://{addr_a}/vary-cookie");
    client.set_cookie(&vc_url, &make_cookie("alice")).unwrap();
    assert_eq!(
        client.send(&HttpRequest::get(&vc_url)).unwrap().body,
        b"u=alice"
    );
    client.set_cookie(&vc_url, &make_cookie("bob")).unwrap();
    assert_eq!(
        client.send(&HttpRequest::get(&vc_url)).unwrap().body,
        b"u=bob"
    );
    let before = hits_a.load(Ordering::SeqCst);
    // Switching back to alice hits disk cache without network request (both variants preserved!).
    client.set_cookie(&vc_url, &make_cookie("alice")).unwrap();
    let alice_cached = client.send(&HttpRequest::get(&vc_url)).unwrap();
    assert_eq!(alice_cached.body, b"u=alice");
    assert!(alice_cached.metrics.as_ref().unwrap().from_cache);
    assert_eq!(hits_a.load(Ordering::SeqCst), before);

    // Cross-origin redirect strips Range/If-Range/If-None-Match/If-Modified-Since.
    let mut r_req = HttpRequest::get(format!("http://{addr_a}/redir"));
    r_req.headers.push(HttpHeader {
        name: "Range".into(),
        value: "bytes=0-1".into(),
    });
    r_req.headers.push(HttpHeader {
        name: "If-Range".into(),
        value: "\"v1\"".into(),
    });
    r_req.headers.push(HttpHeader {
        name: "If-None-Match".into(),
        value: "\"v1\"".into(),
    });
    r_req.headers.push(HttpHeader {
        name: "If-Modified-Since".into(),
        value: "Wed, 21 Oct 2015 07:28:00 GMT".into(),
    });
    assert_eq!(client.send(&r_req).unwrap().body, b"dest");

    // Disk capacity (2048 B) enforced across multiple 512B+ entries.
    for i in 0..5 {
        let _ = client
            .send(&HttpRequest::get(format!("http://{addr_a}/blob-{i}")))
            .unwrap();
    }
    let total_disk: u64 = std::fs::read_dir(tmp.path())
        .unwrap()
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "nvcache"))
        .map(|e| e.metadata().unwrap().len())
        .sum();
    assert!(
        total_disk <= 2048,
        "disk cache exceeded disk_capacity_bytes (2048): {total_disk}"
    );

    let _ = client.send(&HttpRequest::get(format!("http://{addr_a}/quit")));
    srv_b.join().unwrap();
    srv_a.join().unwrap();
}

#[test]
fn p1_12_cookie_jar_secure_protection_token_validation_host_only_key_and_creation_seq() {
    let jar = CookieJar::new(&HttpCookieConfig {
        mode: HttpCookieMode::Ephemeral,
        storage_path: None,
    });
    let https_url = parse_url("https://app.example.test/p", 4096).unwrap();
    let http_url = parse_url("http://app.example.test/p", 4096).unwrap();

    // 1. Plaintext HTTP cannot set a Secure cookie.
    jar.store_response_headers(
        &http_url,
        &[HttpHeader {
            name: "Set-Cookie".into(),
            value: "tok=abc; Path=/; Secure".into(),
        }],
    );
    assert!(jar.get_cookies(&https_url).is_empty());

    // 2. HTTPS sets Secure cookie; plaintext HTTP cannot overwrite it.
    jar.store_response_headers(
        &https_url,
        &[HttpHeader {
            name: "Set-Cookie".into(),
            value: "tok=secret; Path=/; Secure".into(),
        }],
    );
    jar.store_response_headers(
        &http_url,
        &[HttpHeader {
            name: "Set-Cookie".into(),
            value: "tok=hijacked; Path=/".into(),
        }],
    );
    let got = jar.get_cookies(&https_url);
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].value, "secret");

    // 3. Names and values that would corrupt the `Cookie` header are rejected.
    for (name, val) in [
        ("bad;name", "ok"),
        ("bad=name", "ok"),
        ("bad\r\nname", "ok"),
        ("good", "bad;val"),
        ("good", "bad\r\nval"),
    ] {
        assert!(!jar.set_cookie(
            &https_url,
            &HttpCookie {
                name: name.into(),
                value: val.into(),
                domain: None,
                path: Some("/".into()),
                expires_unix_ms: None,
                max_age_secs: Some(60),
                secure: false,
                http_only: false,
                same_site: HttpCookieSameSite::Lax,
            }
        ));
    }

    // 4. host_only is part of cookie identity key AND creation_seq is preserved on update.
    jar.clear();
    jar.store_response_headers(
        &https_url,
        &[
            HttpHeader {
                name: "Set-Cookie".into(),
                value: "first=1; Path=/".into(),
            },
            HttpHeader {
                name: "Set-Cookie".into(),
                value: "second=2; Path=/".into(),
            },
            HttpHeader {
                name: "Set-Cookie".into(),
                value: "first=dom; Domain=app.example.test; Path=/".into(),
            },
        ],
    );
    // Update `first` (host_only) -> must preserve creation_seq before `second` AND coexist with domain cookie!
    jar.store_response_headers(
        &https_url,
        &[HttpHeader {
            name: "Set-Cookie".into(),
            value: "first=1-updated; Path=/".into(),
        }],
    );
    let ordered = jar.get_cookies(&https_url);
    assert_eq!(ordered.len(), 3);
    assert_eq!(ordered[0].name, "first");
    assert_eq!(ordered[0].value, "1-updated");
    assert_eq!(ordered[1].name, "second");
    assert_eq!(ordered[2].name, "first");
    assert_eq!(ordered[2].value, "dom");
}

#[test]
fn insecure_origins_cannot_shadow_secure_cookies() {
    let jar = CookieJar::new(&HttpCookieConfig {
        mode: HttpCookieMode::Ephemeral,
        storage_path: None,
    });
    let https = parse_url("https://app.example.test/", 4096).unwrap();
    let http = parse_url("http://app.example.test/", 4096).unwrap();
    let set = |url, value: &str| {
        jar.store_response_headers(
            url,
            &[HttpHeader {
                name: "Set-Cookie".into(),
                value: value.into(),
            }],
        );
    };
    set(&https, "sid=good; Domain=example.test; Path=/; Secure");
    set(&http, "sid=evil; Path=/");
    set(&http, "sid=evil; Domain=app.example.test; Path=/deep");
    set(&http, "other=ok; Path=/");
    assert_eq!(jar.cookie_header_for(&https).unwrap(), "sid=good; other=ok");
}

#[test]
fn memory_and_disk_layers_of_the_cache_agree() {
    let tmp = TempDirGuard::new("http-v2-cache-layers");
    let cache = HttpCacheStore::new(HttpCacheConfig {
        policy: HttpCachePolicy::UseProtocol,
        memory_capacity_bytes: 400,
        disk_capacity_bytes: 1 << 20,
        disk_path: Some(tmp.path().to_string_lossy().into_owned()),
    });
    let policy = HttpCachePolicy::UseProtocol;
    let request = |lang: &str| {
        let mut req = HttpRequest::get("https://example.test/doc");
        req.headers.push(HttpHeader {
            name: "Accept-Language".into(),
            value: lang.into(),
        });
        req
    };
    let store = |lang: &str, body: Vec<u8>| {
        let header = |name: &str, value: &str| HttpHeader {
            name: name.into(),
            value: value.into(),
        };
        let resp = HttpResponse {
            status: 200,
            headers: vec![
                header("Cache-Control", "max-age=60"),
                header("Vary", "Accept-Language"),
            ],
            body,
            final_url: "https://example.test/doc".into(),
            protocol: HttpProtocol::Http11,
            metrics: None,
        };
        cache.store(&request(lang), &resp, i64::MAX, policy);
    };
    let body = |lang: &str| match cache.lookup(&request(lang), policy) {
        CacheLookup::Hit(resp) => resp.body.len(),
        other => panic!("{lang}: {other:?}"),
    };

    // `de` lives in memory only next to the oversized `en`, which is on disk alone.
    store("de", vec![1; 100]);
    store("en", vec![2; 5_000]);
    assert_eq!((body("de"), body("en"), body("de")), (100, 5_000, 100));
    // Replacing `de` with something too large for memory must not leave the old copy there.
    store("de", vec![3; 6_000]);
    assert_eq!(body("de"), 6_000);
}
