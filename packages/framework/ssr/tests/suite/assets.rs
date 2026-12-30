//! Preload ordering and early hints for buffered and streaming SSR.
use nativeview_abi::SurfaceId;
use nativeview_reactive::{spawn, try_use_context, SuspenseContext};
use nativeview_ssr::{
    render_reactive_stream, SsrLocalPool, SsrLocalPoolConfig, SsrPageOptions, StreamPlan,
    StreamingSuspense,
};
use nativeview_view::{ReactiveSurface, Text};
use tokio::sync::oneshot;

use super::support::{collect_all_html, web_backend};

#[tokio::test(flavor = "current_thread")]
async fn reactive_ssr_asset_manifest_emits_preloads_and_early_hints_link_header() {
    use nativeview_web_delivery::manifest::{AssetManifest, AssetRecord};

    let manifest = AssetManifest {
        chunks: vec![AssetRecord {
            path: "assets/chunk.77889900aabb.js".to_owned(),
            hash: "77889900aabb".to_owned(),
            raw_bytes: 600,
            gz_bytes: Some(250),
            br_bytes: Some(200),
            integrity: None,
        }],
        wasm: Some(AssetRecord {
            path: "assets/app.aabbccddeeff.wasm".to_owned(),
            hash: "aabbccddeeff".to_owned(),
            raw_bytes: 16384,
            gz_bytes: Some(8192),
            br_bytes: Some(6400),
            integrity: None,
        }),
        ..AssetManifest::new(AssetRecord {
            path: "assets/app.112233445566.js".to_owned(),
            hash: "112233445566".to_owned(),
            raw_bytes: 1200,
            gz_bytes: Some(500),
            br_bytes: Some(420),
            integrity: None,
        })
    };

    let expected_link = format!(
        "<https://api.example.com>; rel=preconnect; crossorigin, {}",
        manifest.early_hints_link_header("/")
    );
    let page = SsrPageOptions::new("Manifest SSR", web_backend)
        .with_asset_manifest(&manifest, "/")
        .with_preconnect_url("wss://api.example.com:443/ws", Some("https://app.example.com"));
    assert_eq!(page.early_hints_link_header(), Some(expected_link.as_str()));

    let pool = SsrLocalPool::with_config(SsrLocalPoolConfig::default().with_worker_count(1))
        .expect("pool");

    // Fast path response carries Link header + HTML preload/modulepreload/boot tags.
    let resp = render_reactive_stream(
        &pool,
        page.clone(),
        StreamPlan::default(),
        || ReactiveSurface::new(SurfaceId::ROOT, || Text("Fast Manifest")),
    )
    .await
    .expect("fast render");
    assert_eq!(
        resp.headers().get("link").and_then(|v| v.to_str().ok()),
        Some(expected_link.as_str())
    );
    let html = collect_all_html(resp.into_body()).await;
    assert!(html.contains("<link rel=\"preconnect\" href=\"https://api.example.com\" crossorigin>"), "{html}");
    assert!(html.contains("<link rel=\"modulepreload\" href=\"/assets/app.112233445566.js\">"), "{html}");
    assert!(html.contains("<link rel=\"modulepreload\" href=\"/assets/chunk.77889900aabb.js\">"), "{html}");
    assert!(html.contains("<link rel=\"preload\" href=\"/assets/app.aabbccddeeff.wasm\" as=\"fetch\" crossorigin>"), "{html}");
    assert!(html.contains("<script type=\"speculationrules\">{\"prefetch\":"), "{html}");
    assert!(html.contains("<script type=\"module\" async src=\"/assets/app.112233445566.js\"></script>"), "{html}");

    // Also verify fonts from `AssetManifest`: inlined critical font + external critical font + non-critical font,
    // with CSP nonce stamped onto `<style nonce="..." data-nv-fonts>`.
    use nativeview_web_delivery::font::{FontAssetRecord, FontDelivery, FontDisplay};
    let mut font_manifest = manifest.clone();
    font_manifest.fonts = vec![
        FontAssetRecord {
            family: "Geist".to_owned(),
            weight: "100 900".to_owned(),
            style: "normal".to_owned(),
            critical: true,
            display: FontDisplay::Block,
            unicode_range: Some("U+0000-00FF".to_owned()),
            mime: "font/woff2".to_owned(),
            format: "woff2".to_owned(),
            delivery: FontDelivery::Inlined {
                data_uri: "data:font/woff2;base64,d09GMg==".to_owned(),
                raw_bytes: 4,
            },
        },
        FontAssetRecord {
            family: "DisplaySerif".to_owned(),
            weight: "700".to_owned(),
            style: "normal".to_owned(),
            critical: true,
            display: FontDisplay::Optional,
            unicode_range: None,
            mime: "font/woff2".to_owned(),
            format: "woff2".to_owned(),
            delivery: FontDelivery::External {
                asset: AssetRecord {
                    path: "assets/display.1234567890ab.woff2".to_owned(),
                    hash: "1234567890ab".to_owned(),
                    raw_bytes: 40_000,
                    gz_bytes: None,
                    br_bytes: None,
                    integrity: None,
                },
            },
        },
        FontAssetRecord {
            family: "Mono".to_owned(),
            weight: "400".to_owned(),
            style: "normal".to_owned(),
            critical: false,
            display: FontDisplay::Swap,
            unicode_range: None,
            mime: "font/woff2".to_owned(),
            format: "woff2".to_owned(),
            delivery: FontDelivery::External {
                asset: AssetRecord {
                    path: "assets/mono.abcdef012345.woff2".to_owned(),
                    hash: "abcdef012345".to_owned(),
                    raw_bytes: 12_000,
                    gz_bytes: None,
                    br_bytes: None,
                    integrity: None,
                },
            },
        },
    ];
    let font_page = SsrPageOptions::new("Font Manifest SSR", web_backend)
        .with_asset_manifest(&font_manifest, "/")
        .with_style_nonce("csp-nonce-42");
    let font_resp = render_reactive_stream(
        &pool,
        font_page,
        StreamPlan::default(),
        || ReactiveSurface::new(SurfaceId::ROOT, || Text("Fast Font Manifest")),
    )
    .await
    .expect("fast font render");
    let font_link = font_resp
        .headers()
        .get("link")
        .and_then(|v| v.to_str().ok())
        .expect("font link header");
    assert!(
        font_link.contains("</assets/display.1234567890ab.woff2>; rel=preload; as=font; type=font/woff2; crossorigin; fetchpriority=high"),
        "font_link={font_link}"
    );
    assert!(!font_link.contains("mono.abcdef012345.woff2"), "non-critical font in Link: {font_link}");
    let font_html = collect_all_html(font_resp.into_body()).await;
    assert!(
        font_html.contains("<link rel=\"preload\" href=\"/assets/display.1234567890ab.woff2\" as=\"font\" type=\"font/woff2\" crossorigin fetchpriority=\"high\">"),
        "{font_html}"
    );
    assert!(!font_html.contains("rel=\"preload\" href=\"/assets/mono.abcdef012345.woff2\""), "{font_html}");
    assert!(font_html.contains("<style nonce=\"csp-nonce-42\" data-nv-fonts>"), "{font_html}");
    assert!(font_html.contains("data:font/woff2;base64,d09GMg=="), "{font_html}");
    assert!(font_html.contains("font-display:block"), "{font_html}");
    assert!(font_html.contains("url(\"/assets/display.1234567890ab.woff2\")"), "{font_html}");
    assert!(font_html.contains("url(\"/assets/mono.abcdef012345.woff2\")"), "{font_html}");

    // Streaming path also carries the Link header and wasm preload in its shell.
    let (tx, rx) = oneshot::channel::<()>();
    let resp_stream = render_reactive_stream(
        &pool,
        page,
        StreamPlan::default(),
        move || {
            ReactiveSurface::new(SurfaceId::ROOT, move || {
                let mut rx = Some(rx);
                StreamingSuspense::new(
                    "hero",
                    nativeview_view::LazyChildren::new(move || {
                        if let (Some(susp), Some(rx)) = (try_use_context::<SuspenseContext>(), rx.take()) {
                            let guard = susp.suspend();
                            spawn(async move {
                                let _ = rx.await;
                                drop(guard);
                            });
                        }
                        Text("Streamed Content")
                    }),
                    || Text("Loading..."),
                )
            })
        },
    )
    .await
    .expect("stream render");
    assert_eq!(
        resp_stream.headers().get("link").and_then(|v| v.to_str().ok()),
        Some(expected_link.as_str())
    );
    let _ = tx.send(());
    let streamed_html = collect_all_html(resp_stream.into_body()).await;
    assert!(streamed_html.contains("<link rel=\"preconnect\" href=\"https://api.example.com\" crossorigin>"), "{streamed_html}");
    assert!(streamed_html.contains("<link rel=\"preload\" href=\"/assets/app.aabbccddeeff.wasm\" as=\"fetch\" crossorigin>"), "{streamed_html}");
    assert!(streamed_html.contains("<script type=\"speculationrules\">{\"prefetch\":"), "{streamed_html}");
}

#[test]
fn style_nonce_forwards_to_early_start_and_speculation_script_tags() {
    use nativeview_ssr::{ReactiveSsr, SpeculationPolicy};

    let nonced = SsrPageOptions::new("Nonced Boot", web_backend)
        .with_style_nonce("cspNonce42==")
        .with_early_get_fetch("/rpc/demo.v1.Health/Ping?q=AQ")
        .with_speculation(SpeculationPolicy::ModeratePrefetch);
    let html = ReactiveSsr::render_to_string(&nonced, || Text("ok")).expect("render");
    assert!(
        html.contains(r#"<script data-nv-early nonce="cspNonce42==">"#),
        "early-start script must inherit style_nonce: {html}"
    );
    assert!(
        html.contains(r#"<script type="speculationrules" nonce="cspNonce42==">"#),
        "speculationrules script must inherit style_nonce: {html}"
    );
    assert!(
        html.contains(r#"<script data-nv-device-tier nonce="cspNonce42==">"#),
        "adaptive script must inherit style_nonce: {html}"
    );

    let plain = SsrPageOptions::new("Plain Boot", web_backend)
        .with_early_get_fetch("/rpc/demo.v1.Health/Ping?q=AQ")
        .with_speculation(SpeculationPolicy::ModeratePrefetch);
    let plain_html = ReactiveSsr::render_to_string(&plain, || Text("ok")).expect("render");
    assert!(plain_html.contains("<script data-nv-early>"), "{plain_html}");
    assert!(
        plain_html.contains(r#"<script type="speculationrules">"#),
        "{plain_html}"
    );
}
