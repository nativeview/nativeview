//! Document serialization and hydration through the public SSR entry points.
use nativeview_backend_web::{StreamingError, WebBackend};
use nativeview_ssr::{
    HydrationStrategy, ReactiveSsr, RenderMode, SsrError, SsrPageOptions, StreamingSuspense,
    extract_state_snapshot, push_state_snapshot_tag,
};
use nativeview_view::{Node, Text};

#[test]
fn snapshot_reader_skips_inert_and_raw_text_content_and_finds_the_next_live_tag() {
    let mut live = String::new();
    push_state_snapshot_tag("bGl2ZQ==", &mut live);
    let mut inert = String::new();
    push_state_snapshot_tag("aW5lcnQ=", &mut inert);
    for container in [
        "template", "iframe", "xmp", "noembed", "noframes", "noscript", "style", "title",
        "textarea", "TeMpLaTe",
    ] {
        let hidden = format!("<{container} title='>'>{inert}</{container}>");
        assert_eq!(
            extract_state_snapshot(&hidden).unwrap(),
            None,
            "{container}"
        );
        for doc in [format!("{live}{hidden}"), format!("{hidden}{live}")] {
            assert_eq!(
                extract_state_snapshot(&doc).unwrap().as_deref(),
                Some(&b"live"[..]),
                "{container}"
            );
        }
    }
    let nested = format!(
        "{}{}{}",
        "<template>".repeat(4096),
        inert,
        "</template>".repeat(4096)
    );
    let html = format!("{nested}{live}<plaintext>{inert}");
    assert_eq!(
        extract_state_snapshot(&html).unwrap(),
        Some(b"live".to_vec())
    );
}

#[test]
fn snapshot_reader_observes_script_escape_states_and_html_comment_endings() {
    let mut tag = String::new();
    push_state_snapshot_tag("AQ==", &mut tag);
    for doc in [
        format!("<script><!--<ScRiPt>one</script>{tag}--></script>"),
        format!("<script><!--<script>{tag}--></script>"),
        format!("<script>one</script title='>{tag}'>"),
    ] {
        assert_eq!(extract_state_snapshot(&doc).unwrap(), None, "{doc}");
    }
    for prefix in [
        "<!--closed--!>",
        "<!-->",
        "<!--->",
        "<script><!--<script>--></script>",
    ] {
        assert_eq!(
            extract_state_snapshot(&format!("{prefix}{tag}")).unwrap(),
            Some(vec![1]),
            "{prefix}"
        );
    }
}

#[test]
fn snapshot_reader_never_pairs_an_unacked_payload_with_a_later_ack() {
    let mut tag = String::new();
    push_state_snapshot_tag("AQ==", &mut tag);
    let unacked = tag.split_once("<template").unwrap().0;
    let doc = format!("{unacked}<p>gap</p>{tag}");
    assert_eq!(extract_state_snapshot(&doc).unwrap(), Some(vec![1]));
    assert!(extract_state_snapshot(&tag.replace("AQ==", "%%%")).is_err());
    assert!(extract_state_snapshot(&tag[..tag.find("</script>").unwrap()]).is_err());
}

#[test]
fn document_rejects_malformed_style_nonces_before_building_any_shell() {
    for nonce in [
        " ", "abc def", "abc\r\n", "a=b", "==", "abc===", "a\"b", "café",
    ] {
        for mode in [RenderMode::Ssr, RenderMode::Spa] {
            let page = SsrPageOptions::new("Nonce", WebBackend::new)
                .with_style_nonce(nonce)
                .with_render_mode(mode);
            assert!(
                matches!(
                    ReactiveSsr::render_to_string(&page, || Text("body")),
                    Err(SsrError::Render(_))
                ),
                "{nonce:?}"
            );
        }
    }
    for nonce in ["AQIDBA==", "a-_/+b", "ABCD"] {
        let page = SsrPageOptions::new("Nonce", WebBackend::new).with_style_nonce(nonce);
        let html = ReactiveSsr::render_to_string(&page, || Text("body")).unwrap();
        assert!(html.contains(&format!("nonce=\"{nonce}\"")));
    }
}

#[test]
fn page_resource_urls_follow_the_web_url_policy_even_with_direct_field_edits() {
    for url in [
        " JAVASCRIPT:bad",
        "java\tscript:bad",
        "\0data:text/javascript,bad",
        "blob:bad",
        "mailto:bad",
        "//bad",
        "/\\bad",
        "/bad\rfile",
        "vbscript:bad",
    ] {
        let page = || SsrPageOptions::new("Resources", WebBackend::new);
        let mut extra = page();
        extra.extra_modulepreload_srcs.push(url.to_owned());
        for options in [
            page().with_stylesheet_link(url),
            page().with_modulepreload_src(url),
            page().with_wasm_preload_src(url),
            page().with_async_boot_src(url),
            page()
                .with_async_boot_src(url)
                .with_hydration_strategy(HydrationStrategy::Intent),
            extra,
        ] {
            assert!(
                matches!(
                    ReactiveSsr::render_to_string(&options, || Text("body")),
                    Err(SsrError::Render(_))
                ),
                "{url:?}"
            );
        }
        let mut page = SsrPageOptions::new("Public fields", WebBackend::new);
        page.async_boot_src = Some(url.to_owned());
        assert!(
            ReactiveSsr::render_to_string(&page, || Text("body")).is_err(),
            "{url:?}"
        );
    }
    let page = SsrPageOptions::new("Links", WebBackend::new)
        .with_async_boot_src("  /a/b:c?a=1&b=2  ")
        .with_modulepreload_src("../pkg/app.js")
        .with_stylesheet_link("HTTPS://cdn.example/theme.css");
    let html = ReactiveSsr::render_to_string(&page, Node::new).unwrap();
    assert!(html.contains("src=\"/a/b:c?a=1&amp;b=2\""));
    assert!(html.contains("href=\"../pkg/app.js\""));
    assert!(html.contains("href=\"HTTPS://cdn.example/theme.css\""));
}

#[test]
fn favicon_follows_the_image_url_policy() {
    for url in ["javascript:bad", "//bad", "data:text/html,bad"] {
        let page = SsrPageOptions::new("Icon", WebBackend::new).with_favicon(url);
        let html = ReactiveSsr::render_to_string(&page, Node::new).unwrap();
        assert!(!html.contains("rel=\"icon\""), "{url}");
    }
    let page =
        SsrPageOptions::new("Icon", WebBackend::new).with_favicon("data:image/png;base64,AAAA");
    let html = ReactiveSsr::render_to_string(&page, Node::new).unwrap();
    assert!(html.contains("href=\"data:image/png;base64,AAAA\""));
}

#[test]
fn invalid_streaming_slot_is_reported_by_buffered_and_static_rendering() {
    let page = SsrPageOptions::new("Invalid", WebBackend::new);
    let root = || StreamingSuspense::new("!!!", Text("content"), || Text("loading"));
    assert!(matches!(
        ReactiveSsr::render_to_string(&page, root),
        Err(SsrError::Streaming(StreamingError::InvalidSlotId(_)))
    ));
    assert!(matches!(
        page.with_render_mode(RenderMode::Ssg).prerender(root),
        Err(SsrError::Streaming(StreamingError::InvalidSlotId(_)))
    ));
}

#[cfg(feature = "hyper")]
#[test]
fn excessive_worker_queue_capacity_is_a_pool_error() {
    use nativeview_ssr::{SsrLocalPool, SsrLocalPoolConfig};
    let config = SsrLocalPoolConfig {
        worker_count: 1,
        queue_capacity_per_worker: usize::MAX,
    };
    assert!(matches!(
        SsrLocalPool::with_config(config),
        Err(SsrError::PoolInit(_))
    ));
}

#[cfg(feature = "hyper")]
#[tokio::test]
async fn impossible_stream_budgets_are_rejected_before_mounting() {
    use nativeview_abi::SurfaceId;
    use nativeview_ssr::{SsrLocalPool, SsrLocalPoolConfig, StreamPlan};
    use nativeview_view::ReactiveSurface;
    use std::time::Duration;
    let pool =
        SsrLocalPool::with_config(SsrLocalPoolConfig::default().with_worker_count(1)).unwrap();
    for plan in [
        StreamPlan::new().with_channel_capacity(usize::MAX),
        StreamPlan::new().with_keepalive_interval(Duration::MAX),
        StreamPlan::new().with_total_deadline(Duration::MAX),
    ] {
        let response = pool
            .render_reactive_streaming(SsrPageOptions::new("Budget", WebBackend::new), plan, || {
                ReactiveSurface::new(SurfaceId::ROOT, || Text("body"))
            })
            .await;
        assert!(matches!(response, Err(SsrError::Render(_))), "{plan:?}");
    }
}

#[test]
fn boot_plan_islands_and_font_preloads_reject_unsafe_urls_and_control_chars() {
    use nativeview_ssr::{IslandAssetSpec, WebBootPlan};
    use nativeview_web_delivery::font::FontPreload;

    // 1. Unsafe island js_path / wasm_path and protocol-relative resolved hrefs must fail.
    for bad in [
        "/\\evil.example/a.js",
        "\\evil.example/a.js",
        "//evil.example/a.js",
        "javascript:alert(1)",
        "ok.js\r\n",
        "\r\n",
        "   ",
    ] {
        let mut plan_js = WebBootPlan::new("/");
        plan_js.islands.push(IslandAssetSpec::new(bad));
        let page_js = SsrPageOptions::new("IslandJs", WebBackend::new).with_boot_plan(plan_js);
        assert!(
            matches!(
                ReactiveSsr::render_to_string(&page_js, || Text("ok")),
                Err(SsrError::Render(_))
            ),
            "island js_path={bad:?} must be rejected"
        );

        let mut plan_wasm = WebBootPlan::new("/");
        plan_wasm.islands.push(IslandAssetSpec {
            js_path: "islands/ok.js".to_owned(),
            wasm_path: Some(bad.to_owned()),
            js_integrity: None,
            wasm_integrity: None,
        });
        let page_wasm =
            SsrPageOptions::new("IslandWasm", WebBackend::new).with_boot_plan(plan_wasm);
        assert!(
            matches!(
                ReactiveSsr::render_to_string(&page_wasm, || Text("ok")),
                Err(SsrError::Render(_))
            ),
            "island wasm_path={bad:?} must be rejected"
        );
    }

    // Valid island succeeds and emits preloads.
    let ok_plan = WebBootPlan::new("/")
        .with_island(IslandAssetSpec::new("islands/ok.js").with_wasm("islands/ok.wasm"));
    let ok_page = SsrPageOptions::new("IslandOk", WebBackend::new).with_boot_plan(ok_plan);
    let ok_html = ReactiveSsr::render_to_string(&ok_page, || Text("ok")).expect("valid island");
    assert!(ok_html.contains("/islands/ok.js"), "{ok_html}");
    assert!(ok_html.contains("/islands/ok.wasm"), "{ok_html}");

    // 2. Font preloads with control chars (including CR/LF-only), empty/whitespace href,
    //    or control chars in mime must be rejected; optional URLs with control chars too.
    for (href, mime) in [
        ("\r\n", "font/woff2"),
        ("\t", "font/woff2"),
        ("", "font/woff2"),
        ("   ", "font/woff2"),
        ("/\\evil.example/a.woff2", "font/woff2"),
        ("//evil.example/a.woff2", "font/woff2"),
        ("/fonts/inter.woff2", "font/woff2\r\n"),
        ("/fonts/inter.woff2", "\r\n"),
    ] {
        let mut page = SsrPageOptions::new("BadFont", WebBackend::new);
        page.font_preloads.push(FontPreload {
            href: href.to_owned(),
            mime: mime.to_owned(),
        });
        assert!(
            matches!(
                ReactiveSsr::render_to_string(&page, || Text("ok")),
                Err(SsrError::Render(_))
            ),
            "font href={href:?} mime={mime:?} must be rejected"
        );
    }

    for page in [
        {
            let mut p = SsrPageOptions::new("CtrlMod", WebBackend::new);
            p.modulepreload_src = Some("\r\n".to_owned());
            p
        },
        {
            let mut p = SsrPageOptions::new("CtrlWasm", WebBackend::new);
            p.wasm_preload_src = Some("\t".to_owned());
            p
        },
        {
            let mut p = SsrPageOptions::new("CtrlBoot", WebBackend::new);
            p.async_boot_src = Some("\r\n".to_owned());
            p
        },
    ] {
        assert!(matches!(
            ReactiveSsr::render_to_string(&page, || Text("ok")),
            Err(SsrError::Render(_))
        ));
    }

    // 3. Non-ASCII whitespace (NBSP, U+2000, U+3000, U+2028) must be rejected in font preloads
    //    and optional URLs, while ASCII-space-padded font hrefs emit trimmed.
    for bad_href in [
        "\u{00A0}https://cdn.example/f.woff2",
        "\u{2000}/fonts/a.woff2",
        "\u{3000}/fonts/a.woff2",
        "/fonts/a.woff2\u{2028}",
    ] {
        let mut page = SsrPageOptions::new("BadWsFont", WebBackend::new);
        page.font_preloads.push(FontPreload {
            href: bad_href.to_owned(),
            mime: "font/woff2".to_owned(),
        });
        assert!(
            matches!(
                ReactiveSsr::render_to_string(&page, || Text("ok")),
                Err(SsrError::Render(_))
            ),
            "font href={bad_href:?} must be rejected"
        );
    }
    let mut padded_font_page = SsrPageOptions::new("TrimFont", WebBackend::new);
    padded_font_page.font_preloads.push(FontPreload {
        href: "  /fonts/inter.woff2  ".to_owned(),
        mime: "font/woff2".to_owned(),
    });
    let padded_html = ReactiveSsr::render_to_string(&padded_font_page, || Text("ok")).expect("render");
    assert!(padded_html.contains(r#"href="/fonts/inter.woff2""#), "{padded_html}");

    // 4. Boot plan with unsafe base_path + favicon clears page.favicon and fails validation.
    for bad_base in ["//evil.example", "https://"] {
        let page_after = SsrPageOptions::new("BadBaseAfter", WebBackend::new)
            .with_boot_plan(WebBootPlan::new(bad_base))
            .with_favicon("icon.png");
        assert_eq!(page_after.favicon, None, "unsafe base_path {bad_base:?} leaked into page.favicon");
        assert!(
            matches!(
                ReactiveSsr::render_to_string(&page_after, || Text("ok")),
                Err(SsrError::Render(_))
            ),
            "unsafe base_path {bad_base:?} with favicon must fail validate_resources"
        );

        let page_in_plan = SsrPageOptions::new("BadBaseInPlan", WebBackend::new)
            .with_boot_plan(WebBootPlan::new(bad_base).with_favicon("icon.png"));
        assert_eq!(page_in_plan.favicon, None);
        assert!(matches!(
            ReactiveSsr::render_to_string(&page_in_plan, || Text("ok")),
            Err(SsrError::Render(_))
        ));
    }
}

#[test]
fn snapshot_reader_follows_html5_unquoted_and_quoted_attribute_states() {
    let mut tag = String::new();
    push_state_snapshot_tag("AQ==", &mut tag);

    // Trigger A: apostrophes inside unquoted attribute values must NOT swallow `<template>`.
    let trigger_a = format!("<div a=x'><template><div b=y'>{tag}</template>");
    assert_eq!(
        extract_state_snapshot(&trigger_a).unwrap(),
        None,
        "unquoted attr quote must not desync template depth: {trigger_a}"
    );

    // Trigger B: apostrophe inside unquoted attribute value must NOT swallow live snapshot.
    let trigger_b = format!("<div title=it's>{tag}");
    assert_eq!(
        extract_state_snapshot(&trigger_b).unwrap(),
        Some(vec![1]),
        "unquoted attr quote must not swallow live snapshot: {trigger_b}"
    );

    // Additional HTML5 §13.2.5.32-40 edge cases:
    for (doc, expected) in [
        (format!("<div title=say\"hi>{tag}"), Some(vec![1])),
        (format!("<div a = \"x>y\">{tag}"), Some(vec![1])),
        (format!("<div a=\"x\"b='>'>{tag}"), Some(vec![1])),
        (format!("<div a = '{tag}'>"), None),
        (format!("<div =\"x>\">{tag}"), Some(vec![1])),
        (format!("<template title=it's>{tag}</template>"), None),
        (format!("</1'2>{tag}"), Some(vec![1])),
    ] {
        assert_eq!(extract_state_snapshot(&doc).unwrap(), expected, "{doc}");
    }
}

#[cfg(feature = "hyper")]
#[tokio::test]
async fn post_headers_extreme_keepalive_interval_never_panics_and_emits_stream_end() {
    use core::time::Duration;
    use nativeview_abi::SurfaceId;
    use nativeview_reactive::{SuspenseContext, spawn, try_use_context};
    use nativeview_ssr::{SsrLocalPool, SsrLocalPoolConfig, StreamPlan};
    use nativeview_view::{LazyChildren, ReactiveSurface};

    let pool =
        SsrLocalPool::with_config(SsrLocalPoolConfig::default().with_worker_count(1)).unwrap();

    // Binary-search the largest Duration representable relative to `now`, then back off by
    // 100ms so `pool.rs` admits the render while a 150ms mount pushes `Instant::now() + keepalive`
    // past `Instant::MAX` right before `drive_tokio_prepared_ssr` arms the keepalive timer.
    let t0 = tokio::time::Instant::now();
    let mut lo = 0u128;
    let mut hi = Duration::MAX.as_nanos();
    while lo < hi {
        let mid = lo + (hi - lo).div_ceil(2);
        let d = Duration::new((mid / 1_000_000_000) as u64, (mid % 1_000_000_000) as u32);
        if t0.checked_add(d).is_some() {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    let boundary_ns = lo.saturating_sub(100_000_000);
    let keepalive = Duration::new(
        (boundary_ns / 1_000_000_000) as u64,
        (boundary_ns % 1_000_000_000) as u32,
    );

    let plan = StreamPlan::new()
        .with_total_deadline(Duration::from_millis(30))
        .with_keepalive_interval(keepalive);

    let resp = pool
        .render_reactive_streaming(
            SsrPageOptions::new("TOCTOU Keepalive", super::support::web_backend),
            plan,
            move || {
                std::thread::sleep(Duration::from_millis(150));
                ReactiveSurface::new(SurfaceId::ROOT, || {
                    Node::new().child(StreamingSuspense::new(
                        "slow",
                        LazyChildren::new(|| {
                            if let Some(susp) = try_use_context::<SuspenseContext>() {
                                let guard = susp.suspend();
                                spawn(async move {
                                    let _keep = guard;
                                    core::future::pending::<()>().await;
                                });
                            }
                            Text("Never")
                        }),
                        || Text("Loading..."),
                    ))
                })
            },
        )
        .await
        .expect("pool must admit boundary keepalive budget");

    let html = super::support::collect_all_html(resp.into_body()).await;
    assert!(
        html.contains("<template data-nv-stream-end></template>"),
        "post-headers keepalive overflow must never panic or truncate stream: {html}"
    );
}
