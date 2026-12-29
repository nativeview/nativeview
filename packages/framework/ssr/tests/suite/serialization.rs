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
