use super::*;

#[test]
fn configured_proxy_credentials_adapt_to_the_scheme_the_proxy_wants() {
    use HttpAuthChallengeKind::{Basic, Digest};
    let _sink = hold_sink();
    let wants_digest = reply(407, "Proxy-Authenticate: Digest realm=p\r\n", "");
    let config = HttpClientConfig {
        proxy: manual_proxy(Some("user")),
        ..config()
    };
    let (http, script) = client_with(
        config,
        vec![
            wants_digest.clone(),
            reply(200, "", ""),
            wants_digest.clone(),
            wants_digest,
        ],
    );
    assert_eq!(
        http.send(&HttpRequest::get("http://a.test/"))
            .unwrap()
            .status,
        200
    );
    let logins = |script: &Scripted| -> Vec<_> {
        let seen = script.seen().into_iter();
        seen.filter(|s| matches!(s, Seen::Login(..))).collect()
    };
    let login = |scheme| Seen::Login(Asker::Proxy, scheme, "user:secret".into());
    assert_eq!(logins(&script), [login(Basic), login(Digest)]);
    // Refused again, and nobody to ask: the caller sees the refusal.
    assert_eq!(
        http.send(&HttpRequest::get("http://a.test/"))
            .unwrap()
            .status,
        407
    );
}

#[test]
fn a_proxy_that_keeps_changing_the_scheme_gets_one_change() {
    let _sink = hold_sink();
    let wants = |scheme: &str| {
        let header = format!("Proxy-Authenticate: {scheme} realm=p\r\n");
        reply(407, &header, "")
    };
    let steps = ["Digest", "Basic", "Digest", "Basic", "Digest"].map(wants);
    let config = HttpClientConfig {
        proxy: manual_proxy(Some("user")),
        ..config()
    };
    let (http, script) = client_with(config, steps.to_vec());
    let response = http.send(&HttpRequest::get("http://a.test/")).unwrap();
    assert_eq!(response.status, 407);
    assert_eq!(script.opened().len(), 2, "Basic, then Digest");
}

/// An origin behind the tunnel of a proxy, or reached without one, that claims to be a proxy.
#[test]
fn an_origin_cannot_pose_as_a_proxy() {
    let refusal = || reply(407, "Proxy-Authenticate: Basic realm=p\r\n", "");
    let via_proxy = || HttpClientConfig {
        proxy: manual_proxy(Some("user")),
        ..config()
    };
    let system = || HttpClientConfig {
        proxy: HttpProxyConfig::System,
        ..config()
    };
    let secured = Connection {
        secured: true,
        ..Connection::default()
    };
    let reused = |connection| Connection {
        reused: true,
        ..connection
    };
    for (config, connection, url) in [
        (config(), Connection::default(), "http://a.test/"),
        (via_proxy(), secured, "https://a.test/"),
        // The system's settings lead straight to the origin, as far as anything shows.
        (system(), to("192.0.2.1:80", &["a.test"]), "http://a.test/"),
        (
            system(),
            reused(to("192.0.2.1:80", &["b.test", "A.test"])),
            "http://a.test/",
        ),
        (system(), reused(to("192.0.2.1:80", &[])), "http://a.test/"),
        (system(), to("192.0.2.1:80", &[]), "http://192.0.2.1/"),
        (
            system(),
            to("[2001:db8::1]:80", &["[2001:db8::1]"]),
            "http://[2001:db8::1]/",
        ),
        (system(), Connection::default(), "http://a.test/"),
    ] {
        let (http, script) = client_with(config, vec![over(connection, refusal())]);
        let response = http.send(&HttpRequest::get(url)).unwrap();
        assert_eq!(response.status, 407, "{url}");
        assert!(
            script.0.lock().unwrap().steps.is_empty(),
            "handed over, not answered"
        );
        let configured = url.starts_with("https");
        assert_eq!(response.metrics.unwrap().proxy_used, configured, "{url}");
    }
}

#[test]
fn a_refused_tunnel_never_counts_as_the_origins_answer() {
    let _sink = hold_sink();
    let evil = "Location: https://evil.test/\r\nSet-Cookie: sid=evil; Secure\r\nCache-Control: max-age=9\r\n";
    let unverified = to("192.0.2.9:3128", &["proxy.test"]);
    for proxy in [manual_proxy(None), HttpProxyConfig::System] {
        for status in [200, 302, 307, 401, 403, 407, 502] {
            let config = HttpClientConfig {
                proxy: proxy.clone(),
                cookie_config: Some(HttpCookieConfig {
                    mode: HttpCookieMode::Ephemeral,
                    storage_path: None,
                }),
                ..config()
            };
            let headers = format!(
                "{evil}WWW-Authenticate: Basic realm=o\r\nProxy-Authenticate: Basic realm=p\r\n"
            );
            let (http, script) = client_with(
                config,
                vec![over(unverified.clone(), reply(status, &headers, "")); 2],
            );
            let refused = HttpError::Io(format!("proxy refused the connection: HTTP {status}"));
            let req = HttpRequest::get("https://a.test/");
            assert_eq!(http.send(&req).unwrap_err(), refused);
            assert_eq!(http.open_response_stream(&req).err(), Some(refused));
            assert_eq!(script.opened().len(), 2, "no redirect was followed");
            assert!(http.get_cookies("https://a.test/").unwrap().is_empty());
        }
    }
    // Without a proxy there is no tunnel that could be refused.
    let (http, _) = client(vec![reply(200, "", "")]);
    assert_eq!(
        http.send(&HttpRequest::get("https://a.test/"))
            .unwrap()
            .status,
        200
    );
}

#[test]
fn a_socks_proxy_is_not_taken_for_an_http_proxy() {
    let (http, script) = client(vec![]);
    let mut config = http.config().clone();
    config.proxy = HttpProxyConfig::Manual {
        url: "socks5://127.0.0.1:1080".into(),
        username: Some("user".into()),
        password: Some("secret".into()),
        bypass_hosts: Vec::new(),
    };
    // The way of a proxy from the environment; an explicit one fails the session.
    let (http, _) = client_with(config, vec![]);
    let result = http.send(&HttpRequest::get("http://a.test/"));
    assert!(
        matches!(result, Err(HttpError::Unavailable(_))),
        "{result:?}"
    );
    assert!(script.seen().is_empty());
}
