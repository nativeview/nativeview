use super::*;
use crate::{AnonymousAuth, CsrfPolicy, RpcRegistry, Server, ServerConfig};

#[derive(Clone, Debug, PartialEq, Eq)]
struct TenantTierExt(&'static str);

#[test]
fn serializes_strict_escaped_json_and_validates_hosts_ipv4_ipv6_and_ports() {
    let m = WebManifest::new("Acme \"Studio\" <script>\n\t")
        .with_short_name("Acme & Co")
        .with_id("/app/")
        .with_description("Line 1\u{2028}Line 2")
        .with_start_url("/app/?source=pwa")
        .with_scope("/app/")
        .with_display("standalone")
        .with_theme_color("#112233")
        .with_background_color("#FFFFFF")
        .with_icon(
            WebManifestIcon::new("/icons/maskable-512.png")
                .with_sizes("512x512")
                .with_mime_type("image/png")
                .with_purpose("maskable"),
        );
    let json_bytes = m.to_json_bytes();
    let raw = std::str::from_utf8(&json_bytes).expect("utf8");
    assert!(raw.contains("\\\"Studio\\\""));
    assert!(raw.contains("\\u003cscript\\u003e"));
    assert!(raw.contains("\\u0026"));
    assert!(raw.contains("\\u2028"));
    assert!(raw.contains("\"purpose\":\"maskable\""));

    assert_eq!(validate_host_str("App.Example.COM"), Some("app.example.com".to_owned()));
    assert_eq!(
        validate_host_str("tenant.example.com:8443"),
        Some("tenant.example.com:8443".to_owned())
    );
    assert_eq!(validate_host_str("localhost:3000"), Some("localhost:3000".to_owned()));
    assert_eq!(validate_host_str("127.0.0.1:8080"), Some("127.0.0.1:8080".to_owned()));
    assert_eq!(validate_host_str("[::1]:8080"), Some("[::1]:8080".to_owned()));
    assert_eq!(validate_host_str("[2001:DB8::1]"), Some("[2001:db8::1]".to_owned()));
    for bad in [
        "",
        "evil.com/path",
        "user@evil.com",
        "bad..host",
        "host:0",
        "example.com:00443",
        "host:99999",
        "a b.com",
        "01.2.3.4",
        "[::::]",
        "[not-ipv6]:8080",
        "[::1]:0080",
    ] {
        assert_eq!(validate_host_str(bad), None, "must reject host {bad:?}");
    }
}

#[test]
fn http_router_manifest_route_serves_per_tenant_preserves_extensions_and_returns_304() {
    let router = HttpRouter::default().manifest_route(|host, parts| match host {
        "alpha.example.com" => {
            let tier = parts
                .extensions
                .get::<TenantTierExt>()
                .map(|t| t.0)
                .unwrap_or("standard");
            Some(
                WebManifest::new(format!("Alpha Workspace ({tier})"))
                    .with_theme_color("#0EA5E9")
                    .with_start_url("/"),
            )
        }
        "beta.example.com" => Some(
            WebManifest::new("Beta Workspace")
                .with_theme_color("#F97316")
                .with_start_url("/beta/"),
        ),
        _ => None,
    });
    let server = Server::new(
        (),
        RpcRegistry::<(), ()>::builder().build(),
        AnonymousAuth,
        CsrfPolicy::allow_origins(["https://alpha.example.com"]),
        ServerConfig::default().with_http_router(router),
    );

    let rt = |req: Request<Bytes>| {
        let fut = server.handle_http(req);
        let waker = std::task::Waker::noop();
        let mut cx = std::task::Context::from_waker(waker);
        let mut pinned = std::pin::pin!(fut);
        match pinned.as_mut().poll(&mut cx) {
            std::task::Poll::Ready(resp) => resp,
            std::task::Poll::Pending => panic!("manifest route must resolve synchronously"),
        }
    };

    let mut req_a = Request::builder()
        .method(Method::GET)
        .uri("/manifest.webmanifest")
        .header(HOST, "ALPHA.example.com")
        .body(Bytes::new())
        .expect("req");
    req_a.extensions_mut().insert(TenantTierExt("enterprise"));
    let resp_a = rt(req_a);
    assert_eq!(resp_a.status(), StatusCode::OK);
    let body_bytes = match resp_a.body() {
        crate::ResponseBody::Full(b) => b.as_ref(),
        crate::ResponseBody::Stream(_) => panic!("expected Full manifest body"),
    };
    assert!(
        std::str::from_utf8(body_bytes)
            .expect("utf8")
            .contains("Alpha Workspace (enterprise)"),
        "req.extensions() must be preserved into manifest resolver"
    );
    assert_eq!(
        resp_a.headers().get(CONTENT_TYPE).and_then(|v| v.to_str().ok()),
        Some(WEB_MANIFEST_CONTENT_TYPE)
    );
    assert_eq!(
        resp_a.headers().get(VARY).and_then(|v| v.to_str().ok()),
        Some("Host")
    );
    let etag_a = resp_a
        .headers()
        .get(ETAG)
        .and_then(|v| v.to_str().ok())
        .expect("etag")
        .to_owned();

    let mut req_304 = Request::builder()
        .method(Method::GET)
        .uri("/manifest.webmanifest")
        .header(HOST, "alpha.example.com")
        .header(IF_NONE_MATCH, etag_a)
        .body(Bytes::new())
        .expect("req 304");
    req_304.extensions_mut().insert(TenantTierExt("enterprise"));
    let resp_304 = rt(req_304);
    assert_eq!(resp_304.status(), StatusCode::NOT_MODIFIED);
    assert_eq!(
        resp_304.headers().get(VARY).and_then(|v| v.to_str().ok()),
        Some("Host")
    );

    let req_404 = Request::builder()
        .method(Method::GET)
        .uri("/manifest.webmanifest")
        .header(HOST, "unknown.example.com")
        .body(Bytes::new())
        .expect("req 404");
    let resp_404 = rt(req_404);
    assert_eq!(resp_404.status(), StatusCode::NOT_FOUND);
    assert_eq!(
        resp_404.headers().get(VARY).and_then(|v| v.to_str().ok()),
        Some("Host")
    );

    let req_400 = Request::builder()
        .method(Method::GET)
        .uri("/manifest.webmanifest")
        .header(HOST, "evil.com/../../etc")
        .body(Bytes::new())
        .expect("req 400");
    assert_eq!(rt(req_400).status(), StatusCode::BAD_REQUEST);
}
