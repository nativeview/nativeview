use super::*;
use crate::spec::HttpRedirectPolicy::{Follow, Manual};

#[test]
fn redirects_take_no_secrets_to_another_origin() {
    for stream in [false, true] {
        let (http, script) = client(vec![
            reply(302, "Location: /same\r\n", ""),
            reply(302, "Location: https://b.test/other\r\n", ""),
            reply(200, "", ""),
        ]);
        let mut req = HttpRequest::get("https://a.test/");
        let secrets = [
            "Authorization",
            "Cookie",
            "Range",
            "If-Range",
            "If-None-Match",
            "If-Modified-Since",
            "If-Match",
            "If-Unmodified-Since",
            "Proxy-Authorization",
        ];
        req.headers = secrets.map(|name| header(name, "x")).to_vec();
        req.headers.push(header("X-Plain", "x"));
        send(&http, &req, stream).unwrap();
        let opened = script.opened();
        for name in &secrets[..secrets.len() - 1] {
            let line = format!("\r\n{}: x\r\n", lowercase_key(name));
            assert!(
                opened[0].1.contains(&line) && opened[1].1.contains(&line),
                "{name}"
            );
            assert!(!opened[2].1.contains(&line), "{name}");
        }
        assert!(
            opened
                .iter()
                .all(|(_, headers)| headers.contains("x-plain: x"))
        );
        // There is no proxy, so nobody is entitled to this one.
        assert!(
            opened
                .iter()
                .all(|(_, headers)| !headers.contains("proxy-authorization"))
        );
    }
}

#[test]
fn every_hop_obeys_the_scheme_policy() {
    let redirect = || reply(302, "Location: http://b.test/\r\n", "");
    for (scheme_policy, allowed) in [
        (SchemePolicy::HttpsOnly, false),
        (SchemePolicy::HttpsOrLoopbackHttp, false),
        (SchemePolicy::HttpAndHttps, true),
    ] {
        let config = HttpClientConfig {
            scheme_policy,
            ..config()
        };
        let (http, script) = client_with(config, vec![redirect(), reply(200, "", "")]);
        let result = http.send(&HttpRequest::get("https://a.test/"));
        assert_eq!(result.is_ok(), allowed, "{result:?}");
        assert_eq!(script.opened().len(), if allowed { 2 } else { 1 });
    }
    // The transport watches the address a loopback name resolves to.
    let config = HttpClientConfig {
        scheme_policy: SchemePolicy::HttpsOrLoopbackHttp,
        ..config()
    };
    let (http, script) = client_with(config, vec![reply(200, "", "")]);
    http.send(&HttpRequest::get("http://localhost/")).unwrap();
    assert!(matches!(
        script.seen()[0],
        Seen::Open {
            loopback_only: true,
            ..
        }
    ));
}

fn send(http: &HttpClient, req: &HttpRequest, stream: bool) -> Result<u16, HttpError> {
    if stream {
        http.open_response_stream(req).map(|s| s.head().status)
    } else {
        http.send(req).map(|r| r.status)
    }
}

#[test]
fn manual_zero_and_positive_limits_are_distinct() {
    for stream in [false, true] {
        for limit in [0, 1, 2, crate::MAX_REDIRECTS + 1] {
            for complete in [true, false] {
                let mut req = HttpRequest::get("https://a.test/loop");
                req.follow_redirects = false;
                req.redirect_policy_override = Some(Follow { max_hops: limit });
                let again = reply(307, "Location: /loop\r\n", "");
                let mut steps = vec![again.clone(); limit as usize];
                steps.push(if complete { reply(204, "", "") } else { again });
                let (http, script) = client(steps);
                let result = send(&http, &req, stream);
                assert_eq!(script.opened().len(), limit as usize + 1);
                assert_eq!(
                    result,
                    if complete {
                        Ok(204)
                    } else {
                        Err(HttpError::TooManyRedirects { limit })
                    }
                );
            }
        }
        for policy in [None, Some(Manual)] {
            let mut req = HttpRequest::get("https://a.test/");
            req.follow_redirects = policy.is_some();
            req.redirect_policy_override = policy;
            let (http, _) = client(vec![reply(308, "", "manual")]);
            assert_eq!(send(&http, &req, stream), Ok(308));
        }
    }
}

#[test]
fn redirect_replay_and_body_headers_follow_the_effective_method() {
    for stream in [false, true] {
        for status in [301, 302, 303, 307, 308] {
            for method in [
                HttpMethod::Post,
                HttpMethod::Put,
                HttpMethod::Patch,
                HttpMethod::Head,
            ] {
                let mut req = HttpRequest::get("https://a.test/foo/bar/start?old");
                req.method = method;
                if method != HttpMethod::Head {
                    req.body = b"abc".to_vec();
                }
                req.headers = ["Content-Type", "Content-Language", "Content-Location"]
                    .map(|name| header(name, "value"))
                    .to_vec();
                let (http, script) = client(vec![
                    reply(status, "Location: .././new?version=1#here\r\n", "ignored"),
                    reply(204, "", ""),
                ]);
                assert_eq!(send(&http, &req, stream), Ok(204));
                let seen = script.seen();
                let Seen::Open {
                    method: sent,
                    url,
                    headers,
                    ..
                } = &seen[2]
                else {
                    unreachable!()
                };
                let rewrite = status == 303 || (status <= 302 && method == HttpMethod::Post);
                assert_eq!(url, "https://a.test:443/foo/new?version=1");
                assert_eq!(
                    sent,
                    if rewrite && method != HttpMethod::Head {
                        "GET"
                    } else {
                        method.as_str()
                    }
                );
                for header in &req.headers {
                    assert_eq!(
                        lowercase_key(headers).contains(&lowercase_key(&header.name)),
                        !rewrite,
                        "{headers}"
                    );
                }
                let body = if rewrite || method == HttpMethod::Head {
                    ""
                } else {
                    "abc"
                };
                assert_eq!(seen[3], Seen::Sent(body.into()));
            }
        }
    }
}

#[test]
fn missing_ambiguous_and_disallowed_locations_never_open_a_second_hop() {
    for stream in [false, true] {
        let config = HttpClientConfig {
            scheme_policy: SchemePolicy::HttpsOnly,
            ..config()
        };
        for (fields, status) in [
            ("", NvModStatus::Codec),
            ("Location: \r\n", NvModStatus::Codec),
            ("Location: /a\r\nLocation: /b\r\n", NvModStatus::Codec),
            ("Location: https://bad host/\r\n", NvModStatus::InvalidArg),
            (
                "Location: http://b.test/\r\n",
                NvModStatus::PermissionDenied,
            ),
            (
                "Location: javascript:void(0)\r\n",
                NvModStatus::PermissionDenied,
            ),
            ("Location: file:///tmp\r\n", NvModStatus::PermissionDenied),
            ("Location: data:,a\r\n", NvModStatus::PermissionDenied),
        ] {
            let (http, script) = client_with(
                config.clone(),
                vec![reply(302, fields, ""), reply(200, "", "")],
            );
            let result = send(&http, &HttpRequest::get("https://a.test/"), stream);
            assert_eq!(
                result.map_err(|e| crate::http_error_to_status(&e)),
                Err(status),
                "{fields}"
            );
            assert_eq!(script.opened().len(), 1);
        }
    }
}

#[test]
fn relative_references_normalize_only_path_segments() {
    use crate::{MAX_URL_BYTES, parse_url, resolve_redirect};
    let limit = MAX_URL_BYTES as usize;
    let base = parse_url("https://a.test/d/e/f?old", limit).unwrap();
    for (location, expected) in [
        ("#fragment", "https://a.test/d/e/f?old"),
        ("?new=/../x", "https://a.test/d/e/f?new=/../x"),
        ("g#fragment:part", "https://a.test/d/e/g"),
        ("./..", "https://a.test/d/"),
        ("../../../../x", "https://a.test/x"),
        ("/a//b/../c", "https://a.test/a//c"),
        ("/a/.%2E/b/%2e/.", "https://a.test/b/"),
        ("https://b.test/x/../y", "https://b.test/y"),
        ("//b.test:443/%2e%2e/a", "https://b.test/a"),
        ("//b.test/x/..//a", "https://b.test//a"),
    ] {
        assert_eq!(
            resolve_redirect(&base, location, limit)
                .unwrap()
                .to_url_string(),
            expected,
            "{location}"
        );
    }
    for location in [
        "//user:pass@b.test/",
        "//bad host/",
        "//b.test:0/",
        "//b.test:/",
        "//b.test:+443",
        "///b.test/",
        "bad path",
        "\\evil",
        "https:///path",
        "../x\r\n",
    ] {
        assert!(
            matches!(
                resolve_redirect(&base, location, limit),
                Err(HttpError::InvalidUrl(_))
            ),
            "{location}"
        );
    }
}

#[test]
fn a_cache_hit_cannot_override_the_request_scheme_or_redirect_policy() {
    use crate::{HttpCacheConfig, HttpCachePolicy};
    let config = HttpClientConfig {
        scheme_policy: SchemePolicy::HttpsOnly,
        cache_config: Some(HttpCacheConfig {
            policy: HttpCachePolicy::UseProtocol,
            memory_capacity_bytes: 4096,
            disk_capacity_bytes: 0,
            disk_path: None,
        }),
        ..config()
    };
    let moved = reply(
        301,
        "Location: /next\r\nCache-Control: max-age=3600\r\n",
        "",
    );
    let (http, _) = client_with(config, vec![moved.clone(), moved.clone(), moved]);
    let mut req = HttpRequest::get("https://a.test/start");
    req.follow_redirects = false;
    assert_eq!(send(&http, &req, false), Ok(301));
    req.redirect_policy_override = Some(Follow { max_hops: 0 });
    for stream in [false, true] {
        assert_eq!(
            send(&http, &req, stream),
            Err(HttpError::TooManyRedirects { limit: 0 })
        );
        let mut insecure = HttpRequest::get("http://a.test/");
        insecure.cache_policy_override = Some(HttpCachePolicy::ReturnCacheDontLoad);
        assert!(matches!(
            send(&http, &insecure, stream),
            Err(HttpError::SchemeBlocked(_))
        ));
    }
}

#[test]
fn explicit_deadline_covers_the_redirected_stream_and_failure_is_terminal() {
    // Use the scripted carrier so connecting to loopback cannot exhaust a short deadline
    // before we have a stream to exercise.
    let (http, _) = client(vec![
        reply(302, "Location: /body\r\n", ""),
        reply(200, "Content-Length: 4\r\n", "body"),
    ]);
    let mut req = HttpRequest::get("https://a.test/start");
    req.timeout_ms = 250;
    let limit = Duration::from_millis(u64::from(req.timeout_ms));
    let before = std::time::Instant::now();
    let mut stream = http.open_response_stream(&req).unwrap();
    let after = std::time::Instant::now();
    let deadline = stream.deadline();
    assert!((before + limit..=after + limit).contains(&deadline));
    assert_eq!(stream.head().final_url, "https://a.test/body");
    let mut buf = [0; 1];
    assert_eq!(stream.read_chunk(&mut buf), Ok(1));
    std::thread::sleep(deadline.saturating_duration_since(std::time::Instant::now()));
    assert!(matches!(
        stream.read_chunk(&mut buf),
        Err(HttpError::Timeout(_))
    ));
    assert!(
        stream.read_chunk(&mut buf).is_err(),
        "a timed-out stream must not report EOF"
    );
}
