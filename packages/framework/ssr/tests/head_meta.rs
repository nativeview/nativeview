//! Integration tests for Wave 4C SSR `<head>` metadata builders, `<html>` attributes,
//! CSP-safe no-FOUC theme hydration (`THEME_SCRIPT_CSP` / nonce), `ResponseControl`
//! streaming + sync propagation, and `render_sitemap_xml` / `render_robots_txt`.

use base64::{Engine as _, engine::general_purpose::STANDARD};
use http::{StatusCode, header};
use nativeview_backend_web::WebBackend;
use nativeview_ssr::{
    ChangeFreq, HeadMeta, ReactiveSsr, RobotsRule, SitemapEntry, SsrPageOptions,
    StreamingDocumentOptions, THEME_SCRIPT_CSP, generate_csp_nonce, render_robots_txt,
    render_sitemap_xml, try_use_response_control,
};
use nativeview_view::Text;
use sha2::{Digest, Sha256};

#[test]
fn ssr_page_and_streaming_document_head_builders_maintain_full_parity_and_escape_xss() {
    let xss = "\"><script>alert('xss')</script>&";

    let page = SsrPageOptions::new("Docs & Guide", WebBackend::new)
        .with_lang("en-US")
        .with_canonical("https://docs.example.com/guide?tab=a&b=1")
        .with_og_title(xss)
        .with_og_description("Safe <description> & 'quotes'")
        .with_og_image("https://cdn.example.com/og.png?w=1200&h=630")
        .with_og_url("https://docs.example.com/guide")
        .with_og_type("article")
        .with_og_site_name("Native View")
        .with_twitter_card("summary_large_image")
        .with_twitter_title(xss)
        .with_twitter_description("Twitter summary")
        .with_twitter_image("https://cdn.example.com/card.png")
        .with_robots("index, follow")
        .with_apple_touch_icon("/icons/apple-touch-180.png")
        .with_apple_mobile("capable", "yes")
        .with_apple_mobile("status-bar-style", "black-translucent")
        .with_theme_color("#ffffff", Some("(prefers-color-scheme: light)"))
        .with_theme_color("#0b0f17", Some("(prefers-color-scheme: dark)"))
        .with_manifest("/manifest.webmanifest")
        // Unsafe scheme URLs must be silently rejected by DocumentHead::link.
        .with_canonical("javascript:alert(1)")
        .with_html_classes(["nv-root", "antialiased", "  "])
        .with_html_data("skin", "slate\" onclick=\"evil()")
        .unwrap()
        .with_html_data("brand", "acme")
        .unwrap()
        .with_theme_hydration(None)
        .unwrap();

    let fast_html = ReactiveSsr::render_to_string(&page, || Text("hello")).unwrap();

    let mut streaming_html = String::new();
    let mut stream_opts = StreamingDocumentOptions::default().with_head(page.head.clone());
    stream_opts.lang = Some("en-US".to_owned());
    nativeview_backend_web::ssr::streaming::write_document_head(
        &stream_opts,
        "",
        None,
        &mut streaming_html,
    );

    for html in [&fast_html, &streaming_html] {
        // Zero raw XSS breakout.
        assert!(!html.contains("<script>alert"), "{html}");
        assert!(!html.contains("javascript:alert"), "{html}");

        // Root <html> attributes escaped & ordered.
        assert!(
            html.contains(
                r#"class="nv-root antialiased" data-brand="acme" data-skin="slate&quot; onclick=&quot;evil()""#
            ),
            "{html}"
        );

        // Structured metadata emitted in both shells.
        for needle in [
            r#"<link rel="canonical" href="https://docs.example.com/guide?tab=a&amp;b=1">"#,
            r#"<meta property="og:title" content="&quot;&gt;&lt;script&gt;alert(&#39;xss&#39;)&lt;/script&gt;&amp;">"#,
            r#"<meta property="og:description" content="Safe &lt;description&gt; &amp; &#39;quotes&#39;">"#,
            r#"<meta property="og:image" content="https://cdn.example.com/og.png?w=1200&amp;h=630">"#,
            r#"<meta property="og:url" content="https://docs.example.com/guide">"#,
            r#"<meta property="og:type" content="article">"#,
            r#"<meta property="og:site_name" content="Native View">"#,
            r#"<meta name="twitter:card" content="summary_large_image">"#,
            r#"<meta name="twitter:title" content="&quot;&gt;&lt;script&gt;alert(&#39;xss&#39;)&lt;/script&gt;&amp;">"#,
            r#"<meta name="twitter:description" content="Twitter summary">"#,
            r#"<meta name="twitter:image" content="https://cdn.example.com/card.png">"#,
            r#"<meta name="robots" content="index, follow">"#,
            r#"<link rel="apple-touch-icon" href="/icons/apple-touch-180.png">"#,
            r#"<meta name="apple-mobile-web-app-capable" content="yes">"#,
            r#"<meta name="apple-mobile-web-app-status-bar-style" content="black-translucent">"#,
            r##"<meta name="theme-color" content="#ffffff" media="(prefers-color-scheme: light)">"##,
            r##"<meta name="theme-color" content="#0b0f17" media="(prefers-color-scheme: dark)">"##,
            r#"<link rel="manifest" href="/manifest.webmanifest">"#,
        ] {
            assert!(html.contains(needle), "missing {needle} in:\n{html}");
        }

        // Exact SHA-256 CSP digest verification of rendered no-FOUC theme script body.
        let body = html
            .split_once("<script data-nv-theme>")
            .expect("theme script open")
            .1
            .split_once("</script>")
            .expect("theme script close")
            .0;
        let digest = format!("'sha256-{}'", STANDARD.encode(Sha256::digest(body.as_bytes())));
        assert_eq!(digest, THEME_SCRIPT_CSP);
        assert!(
            html.find("<script data-nv-theme>").unwrap() < html.find("<style").unwrap(),
            "no-FOUC theme script must precede first stylesheet"
        );
    }

    // Nonce-authorized mode emits exact nonce attribute and rejects short/malformed nonces.
    let nonce = generate_csp_nonce().unwrap();
    let nonce_page = SsrPageOptions::new("Nonce", WebBackend::new)
        .with_head(HeadMeta::default().hydrate_theme(Some(&nonce)).unwrap());
    let nonce_html = ReactiveSsr::render_to_string(&nonce_page, || Text("ok")).unwrap();
    assert!(nonce_html.contains(&format!("<script data-nv-theme nonce=\"{nonce}\">")));
    assert!(
        SsrPageOptions::new("Bad", WebBackend::new)
            .with_theme_hydration(Some("short"))
            .is_err()
    );
    assert!(
        SsrPageOptions::new("BadAttr", WebBackend::new)
            .with_html_data("BadUpper", "1")
            .is_err()
    );

    // P2 #2: empty/whitespace with_html_classes clears prior html_class and invalidates SSG cache.
    let ssg = SsrPageOptions::new("Cached", WebBackend::new)
        .with_html_class("dark")
        .with_route(&(), |_| nativeview_ssr::RouteDelivery {
            render: nativeview_ssr::RenderMode::Ssg,
            hydration: nativeview_ssr::HydrationStrategy::Load,
        })
        .prerender(|| Text("cached"))
        .unwrap();
    assert!(ssg.generated_html().is_some());
    let cleared = ssg.with_html_classes(["  ", ""]);
    assert!(cleared.generated_html().is_none());
    let cleared_ssr = cleared.with_route(&(), |_| nativeview_ssr::RouteDelivery::default());
    let cleared_html = ReactiveSsr::render_to_string(&cleared_ssr, || Text("ok")).unwrap();
    assert!(!cleared_html.contains("class=\"dark\""), "{cleared_html}");
    assert!(cleared_html.contains("<html lang=\"en\" class=\"\">"), "{cleared_html}");
}

#[test]
fn ssr_response_control_appends_headers_sets_cookies_and_rejects_crlf() {
    let page = SsrPageOptions::new("Account", WebBackend::new)
        .with_early_hints_link("</app.js>; rel=modulepreload; crossorigin")
        .with_append_header_str("link", "</fonts.woff2>; rel=preload; as=font")
        .unwrap()
        .with_cookie_str("pref=compact; Path=/")
        .unwrap();

    assert!(
        SsrPageOptions::new("Bad", WebBackend::new)
            .with_header_str("x-test", "ok\r\nEvil: 1")
            .is_err()
    );
    assert!(
        SsrPageOptions::new("Bad", WebBackend::new)
            .with_cookie_str("a=1\r\nSet-Cookie: b=2")
            .is_err()
    );

    let out = ReactiveSsr::render_to_string_with_snapshot(&page, || {
        let rc = try_use_response_control().expect("SSR ResponseControl in scope");
        rc.set_status(StatusCode::TEMPORARY_REDIRECT).unwrap();
        rc.set_header_str("location", "/signin").unwrap();
        rc.append_header_str("link", "</signin.css>; rel=preload; as=style")
            .unwrap();
        rc.append_cookie("flash=auth_required; Path=/; HttpOnly")
            .unwrap();
        assert!(rc.set_header_str("x-bad", "a\nb").is_err());
        Text("redirecting")
    })
    .unwrap();

    assert_eq!(out.status, StatusCode::TEMPORARY_REDIRECT);
    assert_eq!(out.headers[header::LOCATION], "/signin");
    assert_eq!(out.headers[header::CACHE_CONTROL], "private, no-store");
    let links: Vec<&str> = out
        .headers
        .get_all(header::LINK)
        .iter()
        .map(|v| v.to_str().unwrap())
        .collect();
    assert_eq!(
        links,
        [
            "</app.js>; rel=modulepreload; crossorigin",
            "</fonts.woff2>; rel=preload; as=font",
            "</signin.css>; rel=preload; as=style",
        ]
    );
    let cookies: Vec<&str> = out
        .headers
        .get_all(header::SET_COOKIE)
        .iter()
        .map(|v| v.to_str().unwrap())
        .collect();
    assert_eq!(
        cookies,
        [
            "pref=compact; Path=/",
            "flash=auth_required; Path=/; HttpOnly"
        ]
    );
}

#[cfg(feature = "hyper")]
#[tokio::test]
async fn streaming_ssr_pool_propagates_response_control_status_headers_and_cookies() {
    use nativeview_abi::SurfaceId;
    use nativeview_ssr::{SsrLocalPool, SsrLocalPoolConfig, StreamPlan};
    use nativeview_view::ReactiveSurface;

    let pool = SsrLocalPool::with_config(SsrLocalPoolConfig::default().with_worker_count(1))
        .expect("pool");
    let page = SsrPageOptions::new("Gated", WebBackend::new)
        .with_theme_hydration(None)
        .unwrap();

    let resp = ReactiveSsr::render_stream(&pool, page, StreamPlan::default(), || {
        ReactiveSurface::new(SurfaceId::ROOT, || {
            let rc = try_use_response_control().expect("ResponseControl on pool worker");
            rc.set_status(StatusCode::UNAUTHORIZED).unwrap();
            rc.set_header_str("www-authenticate", "Bearer realm=\"app\"")
                .unwrap();
            rc.append_cookie("nv_next=%2Fdashboard; Path=/; HttpOnly")
                .unwrap();
            Text("Sign in required")
        })
    })
    .await
    .expect("render");

    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(
        resp.headers()[header::WWW_AUTHENTICATE],
        "Bearer realm=\"app\""
    );
    assert_eq!(
        resp.headers()[header::SET_COOKIE],
        "nv_next=%2Fdashboard; Path=/; HttpOnly"
    );
    assert_eq!(resp.headers()[header::CACHE_CONTROL], "private, no-store");
}

#[cfg(feature = "hyper")]
#[tokio::test]
async fn true_streaming_ssr_commits_response_control_headers_and_cookies_before_slot_chunks() {
    use std::sync::Arc;
    use http_body_util::BodyExt as _;
    use nativeview_abi::SurfaceId;
    use nativeview_reactive::{Signal, SuspenseContext, spawn, try_use_context};
    use nativeview_ssr::{SsrLocalPool, SsrLocalPoolConfig, StreamPlan, StreamingSuspense};
    use nativeview_view::{Match, ReactiveSurface};
    use tokio::sync::Notify;

    fn streaming_web_backend() -> WebBackend {
        let mut backend = WebBackend::new();
        nativeview_web_html_web::register_web_html_systems(backend.table_registry_mut());
        backend
    }

    let pool = SsrLocalPool::with_config(SsrLocalPoolConfig::default().with_worker_count(1))
        .expect("pool");
    let gate = Arc::new(Notify::new());
    let gate_worker = Arc::clone(&gate);

    let page = SsrPageOptions::new("Streaming Control", streaming_web_backend)
        .with_early_hints_link("</app.js>; rel=modulepreload; crossorigin");

    let mut resp = ReactiveSsr::render_stream(&pool, page, StreamPlan::default(), move || {
        ReactiveSurface::new(SurfaceId::ROOT, move || {
            let rc = try_use_response_control().expect("ResponseControl on streaming worker");
            rc.append_header_str("link", "</stream-extra.css>; rel=preload; as=style")
                .unwrap();
            rc.append_cookie("nv_stream=1; Path=/; HttpOnly").unwrap();

            let ready = Signal::new(false);
            let gate_inner = Arc::clone(&gate_worker);
            StreamingSuspense::new(
                "hero",
                Match::new(ready, move |&is_ready: &bool| {
                    if is_ready {
                        Text("Streamed Content")
                    } else {
                        let guard = try_use_context::<SuspenseContext>()
                            .expect("SuspenseContext")
                            .suspend();
                        let gate_task = Arc::clone(&gate_inner);
                        spawn(async move {
                            let _guard = guard;
                            gate_task.notified().await;
                            ready.set(true);
                        });
                        Text("unreachable")
                    }
                }),
                || Text("Loading hero..."),
            )
        })
    })
    .await
    .expect("streaming render");

    // Verify response took true PreparedSsr::Streaming path (x-accel-buffering: no) and preserved
    // Early Hints Link + appended Link + Set-Cookie + forced private no-store.
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(resp.headers()["x-accel-buffering"], "no");
    assert_eq!(resp.headers()[header::CACHE_CONTROL], "private, no-store");
    assert_eq!(
        resp.headers()[header::SET_COOKIE],
        "nv_stream=1; Path=/; HttpOnly"
    );
    let links: Vec<&str> = resp
        .headers()
        .get_all(header::LINK)
        .iter()
        .map(|v| v.to_str().unwrap())
        .collect();
    assert_eq!(
        links,
        [
            "</app.js>; rel=modulepreload; crossorigin",
            "</stream-extra.css>; rel=preload; as=style",
        ]
    );

    // First chunk is the DSD streaming shell before the suspended slot resolves.
    let first = resp
        .body_mut()
        .frame()
        .await
        .expect("initial frame")
        .expect("frame ok")
        .into_data()
        .expect("data bytes");
    let first_str = std::str::from_utf8(&first).unwrap();
    assert!(first_str.contains("shadowrootmode=\"open\""), "{first_str}");
    assert!(first_str.contains("Loading hero..."), "{first_str}");

    // Unblock the suspended slot and collect remaining streamed bytes.
    gate.notify_one();
    let mut rest = String::new();
    while let Some(frame) = resp.body_mut().frame().await {
        if let Ok(data) = frame.expect("chunk ok").into_data() {
            rest.push_str(std::str::from_utf8(&data).unwrap());
        }
    }
    assert!(rest.contains("Streamed Content"), "{rest}");
    assert!(rest.contains("data-nv-stream-end"), "{rest}");
}

#[test]
fn render_sitemap_xml_and_render_robots_txt_escape_and_validate() {
    let entries = [
        SitemapEntry::new("https://app.example.com/")
            .with_lastmod("2026-12-28")
            .with_changefreq(ChangeFreq::Daily)
            .with_priority(1.0),
        SitemapEntry::new("https://app.example.com/docs?q=a&b=2")
            .with_lastmod("2026-12-27<bad>")
            .with_changefreq(ChangeFreq::Weekly)
            .with_priority(0.7),
        SitemapEntry::new("https://app.example.com/zero").with_priority(-0.0_f32),
        SitemapEntry {
            loc: "https://app.example.com/raw-neg-zero".to_owned(),
            lastmod: None,
            changefreq: None,
            priority: Some(-0.0_f32),
        },
    ];
    let xml = render_sitemap_xml(&entries).unwrap();
    assert!(xml.contains(
        "  <url><loc>https://app.example.com/</loc><lastmod>2026-12-28</lastmod><changefreq>daily</changefreq><priority>1.0</priority></url>\n"
    ));
    assert!(xml.contains(
        "  <url><loc>https://app.example.com/docs?q=a&amp;b=2</loc><lastmod>2026-12-27&lt;bad&gt;</lastmod><changefreq>weekly</changefreq><priority>0.7</priority></url>\n"
    ));
    assert!(xml.contains(
        "  <url><loc>https://app.example.com/zero</loc><priority>0.0</priority></url>\n"
    ));
    assert!(xml.contains(
        "  <url><loc>https://app.example.com/raw-neg-zero</loc><priority>0.0</priority></url>\n"
    ));
    assert!(!xml.contains("<priority>-0.0</priority>"), "{xml}");

    // Rejects invalid priorities, mixed origins, relative URLs, and whitespace/control lastmod.
    assert!(
        render_sitemap_xml(&[SitemapEntry::new("https://app.example.com/").with_priority(1.5)])
            .is_err()
    );
    assert!(
        render_sitemap_xml(&[SitemapEntry::new("https://app.example.com/").with_priority(f32::NAN)])
            .is_err()
    );
    assert!(
        render_sitemap_xml(&[
            SitemapEntry::new("https://app.example.com/").with_lastmod("2026-12-28\n<evil/>")
        ])
        .is_err()
    );
    assert!(
        render_sitemap_xml(&[
            SitemapEntry::new("https://app.example.com/"),
            SitemapEntry::new("https://other.example.com/"),
        ])
        .is_err()
    );

    let rules = [
        RobotsRule {
            user_agent: "*",
            allow: &["/public/"],
            disallow: &["/admin", "/api/"],
            crawl_delay: Some(5),
        },
        RobotsRule::for_agent("GPTBot", &[], &["/"]),
    ];
    let robots = render_robots_txt(&rules, &["https://app.example.com/sitemap.xml"]).unwrap();
    assert_eq!(
        robots,
        "User-agent: *\nAllow: /public/\nDisallow: /admin\nDisallow: /api/\nCrawl-delay: 5\n\nUser-agent: GPTBot\nDisallow: /\nSitemap: https://app.example.com/sitemap.xml\n"
    );

    assert!(render_robots_txt(&[RobotsRule::for_agent("Bad\nAgent", &[], &[])], &[]).is_err());
    assert!(render_robots_txt(&[RobotsRule::for_agent("*", &["relative"], &[])], &[]).is_err());
    assert!(render_robots_txt(&[], &["/relative-sitemap.xml"]).is_err());
}

#[test]
fn head_link_builders_reject_protocol_relative_empty_authority_and_control_urls() {
    for bad in [
        "//evil.example/x",
        "///evil/x",
        "\t//evil.example/x",
        "/\\evil.example/x",
        "\\evil.example/x",
        "https://",
        "http://",
        "https:///path",
        "https://?q=1",
        "https://#frag",
        "https://bad host/path",
        "https://user@",
        "https://user@/path",
        "https://user@:8080/path",
        "https://user:pass@evil.example/a.js",
        "https://trusted.example@evil.example/manifest.json",
        "https://a@b@evil.example/a.js",
        "https://@evil.example/a.js",
        "https://[:]/",
        "https://[2001::db8::1]/",
        "https://<script>/x",
        "https://a|b/x",
        "https://a%2fb/x",
        "https://\u{200B}/a",
        "https://\u{FEFF}/a",
        "https://:8080/path",
        "\u{00A0}https://cdn.example/f",
        "\u{2000}/ok",
        "\u{3000}/ok",
        "/ok\u{2028}",
        "\r\n/ok",
        "/ok\r\n",
        "/bad\x00path",
        "/bad\u{0085}path",
        "/bad\u{009F}path",
        "javascript:alert(1)",
        "vbscript:msgbox(1)",
        "file:///etc/passwd",
        "mailto:hi@example.com",
        "blob:https://example.com/id",
        "ftp://example.com/x",
        "data:text/html,<script>",
        "data:image/png;",
    ] {
        let page = SsrPageOptions::new("Safe", WebBackend::new)
            .with_canonical(bad)
            .with_manifest(bad)
            .with_apple_touch_icon(bad)
            .with_favicon(bad);
        let direct_head = HeadMeta::default()
            .canonical(bad)
            .manifest(bad)
            .apple_touch_icon(bad);
        let direct_page = SsrPageOptions::new("Direct", WebBackend::new).with_head(direct_head);

        for html in [
            ReactiveSsr::render_to_string(&page, || Text("ok")).expect("render"),
            ReactiveSsr::render_to_string(&direct_page, || Text("ok")).expect("render direct"),
        ] {
            assert!(!html.contains("rel=\"canonical\""), "canonical accepted {bad:?}: {html}");
            assert!(!html.contains("rel=\"manifest\""), "manifest accepted {bad:?}: {html}");
            assert!(
                !html.contains("rel=\"apple-touch-icon\""),
                "apple-touch-icon accepted {bad:?}: {html}"
            );
            assert!(!html.contains("rel=\"icon\""), "favicon accepted {bad:?}: {html}");
        }
    }

    let ok = SsrPageOptions::new("Valid", WebBackend::new)
        .with_canonical("https://docs.example/page")
        .with_manifest("/site.webmanifest")
        .with_apple_touch_icon("/apple-touch-icon.png")
        .with_favicon("data:image/png;base64,AAAA");
    let html = ReactiveSsr::render_to_string(&ok, || Text("ok")).expect("render");
    assert!(html.contains(r#"<link rel="canonical" href="https://docs.example/page">"#));
    assert!(html.contains(r#"<link rel="manifest" href="/site.webmanifest">"#));
    assert!(html.contains(r#"<link rel="apple-touch-icon" href="/apple-touch-icon.png">"#));
    assert!(html.contains(r#"<link rel="icon" href="data:image/png;base64,AAAA">"#));
}
