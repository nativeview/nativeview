use std::collections::BTreeMap;

use nativeview_view::Text;
use nativeview_web_delivery::boot_plan::{IslandAssetSpec, WebBootPlan, WebHydrationMode};
use nativeview_web_delivery::manifest::{ASSET_MANIFEST_SCHEMA_VERSION, AssetManifest, AssetRecord};

use super::*;
use crate::ReactiveSsr;

fn dummy_backend() -> WebBackend {
    WebBackend::new()
}

fn sample_manifest() -> AssetManifest {
    AssetManifest {
        schema_version: ASSET_MANIFEST_SCHEMA_VERSION,
        entry: AssetRecord {
            path: "assets/app.112233445566.js".to_owned(),
            hash: "112233445566".to_owned(),
            raw_bytes: 512,
            gz_bytes: None,
            br_bytes: None,
            integrity: None,
        },
        chunks: Vec::new(),
        wasm: None,
        wasm_chunks: BTreeMap::new(),
        assets: BTreeMap::new(),
        dictionaries: Vec::new(),
        fonts: Vec::new(),
    }
}

#[test]
fn custom_early_hints_link_preserved_with_manifest_and_rfc8288_commas() {
    let manifest = sample_manifest();
    let custom = r#"<https://cdn.example.com/img/w_400,f_auto/hero.avif>; rel=preload; as=image; imagesrcset="/a.avif 1x, /b.avif 2x"; title="a, \"b\", c""#;

    // Custom set before manifest is preserved.
    let before = SsrPageOptions::new("Before", dummy_backend)
        .with_early_hints_link(custom)
        .with_asset_manifest(&manifest, "/");
    assert_eq!(
        before.early_hints_link_header(),
        Some(
            format!(
                "</assets/app.112233445566.js>; rel=modulepreload; crossorigin, {custom}"
            )
            .as_str()
        )
    );

    // Custom set after manifest is preserved and deduplicated cleanly.
    let after = SsrPageOptions::new("After", dummy_backend)
        .with_asset_manifest(&manifest, "/")
        .with_early_hints_link(format!(
            "</assets/app.112233445566.js>; rel=modulepreload; crossorigin, {custom}"
        ));
    assert_eq!(after.early_hints_link_header(), before.early_hints_link_header());

    // Clearing custom link leaves only manifest entries.
    let cleared = after.with_early_hints_link("");
    assert_eq!(
        cleared.early_hints_link_header(),
        Some("</assets/app.112233445566.js>; rel=modulepreload; crossorigin")
    );

    // Without manifest, preconnect + custom with commas merge without corrupting parameters.
    let no_manifest = SsrPageOptions::new("NoManifest", dummy_backend)
        .with_early_hints_link(custom)
        .with_preconnect_url("https://api.example.com", None);
    assert_eq!(
        no_manifest.early_hints_link_header(),
        Some(format!("<https://api.example.com>; rel=preconnect; crossorigin, {custom}").as_str())
    );
}

#[test]
fn early_fetch_and_sync_flow_through_boot_plan_and_early_hints() {
    let manifest = sample_manifest();
    let page = SsrPageOptions::new("Early", dummy_backend)
        .with_early_rpc_query("https://api.example.com", "/rpc", "demo.v1.Items/List", "GCo")
        .with_early_sync(EarlySyncSpec::ws("wss://sync.example.com/room/1"))
        .with_asset_manifest(&manifest, "/");

    let plan = page.boot_plan.as_ref().expect("boot plan");
    assert_eq!(plan.early_fetches.len(), 1);
    assert!(plan.early_sync.is_some());
    assert!(plan.early_start_script_tag().is_some());

    let link = page.early_hints_link_header().expect("early hints");
    assert!(link.contains("<https://api.example.com>; rel=preconnect; crossorigin"));
    assert!(link.contains("<https://sync.example.com>; rel=preconnect; crossorigin"));
    assert!(link.contains("</assets/app.112233445566.js>; rel=modulepreload; crossorigin"));
}

#[test]
fn page_options_favicon_avoids_duplicates_and_filters_control_chars() {
    let manifest = sample_manifest();

    // Favicon set on both boot plan and SsrPageOptions emits exactly one <link rel="icon">.
    let plan = WebBootPlan::from_manifest(&manifest, "/nv").with_favicon("assets/favicon.svg");
    let page = SsrPageOptions::new("Favicon", dummy_backend)
        .with_boot_plan(plan)
        .with_favicon("/nv/assets/favicon.svg?a=1&b=\"2\"");
    let html = ReactiveSsr::render_to_string(&page, || Text("Hi")).expect("render");
    assert_eq!(html.matches("rel=\"icon\"").count(), 1, "{html}");
    assert!(
        html.contains("<link rel=\"icon\" type=\"image/svg+xml\" href=\"/nv/assets/favicon.svg?a=1&amp;b=&quot;2&quot;\">"),
        "{html}"
    );

    // Relative favicon from boot_plan alone is resolved against base_path and emitted once.
    let from_plan = SsrPageOptions::new("FromPlan", dummy_backend)
        .with_boot_plan(WebBootPlan::static_document("/docs").with_favicon("favicon.svg"));
    let from_plan_html = ReactiveSsr::render_to_string(&from_plan, || Text("Hi")).expect("render");
    assert_eq!(from_plan_html.matches("rel=\"icon\"").count(), 1, "{from_plan_html}");
    assert!(
        from_plan_html.contains("<link rel=\"icon\" type=\"image/svg+xml\" href=\"/docs/favicon.svg\">"),
        "{from_plan_html}"
    );

    // Control characters are rejected.
    let bad = SsrPageOptions::new("Bad", dummy_backend).with_favicon("/bad\r\nicon.svg");
    let bad_html = ReactiveSsr::render_to_string(&bad, || Text("Hi")).expect("render");
    assert!(!bad_html.contains("rel=\"icon\""), "{bad_html}");
}

#[test]
fn page_options_hydration_mode_forwards_islands_and_disables_parent_replay() {
    let manifest = sample_manifest();
    let island = IslandAssetSpec::new("islands/studio.abc.js").with_wasm("islands/studio.999.wasm");

    let islands_plan = WebBootPlan::from_manifest(&manifest, "/nv")
        .with_hydration_mode(WebHydrationMode::IslandsOnly)
        .with_island(island);
    let page = SsrPageOptions::new("IslandPage", dummy_backend)
        .with_boot_plan(islands_plan)
        .with_enable_event_replay(true);
    assert_eq!(page.hydration_mode, WebHydrationMode::IslandsOnly);
    assert!(page.modulepreload_src.is_none());
    assert!(page.async_boot_src.is_none());

    let html = ReactiveSsr::render_to_string(&page, || Text("Island")).expect("render");
    assert!(!html.contains("data-nv-replay"), "IslandsOnly must suppress parent replay: {html}");
    assert!(!html.contains("app.112233445566.js"), "IslandsOnly must skip parent manifest: {html}");
    assert!(html.contains("/nv/islands/studio.abc.js"), "{html}");
    assert!(html.contains("/nv/islands/studio.999.wasm"), "{html}");

    let static_page = SsrPageOptions::new("StaticPage", dummy_backend)
        .with_asset_manifest(&manifest, "/")
        .with_enable_event_replay(true)
        .with_hydration_mode(WebHydrationMode::Static);
    assert!(static_page.early_hints_link_header().is_none());
    let static_html = ReactiveSsr::render_to_string(&static_page, || Text("Static")).expect("render");
    assert!(!static_html.contains("data-nv-replay"), "{static_html}");
    assert!(!static_html.contains("app.112233445566.js"), "{static_html}");
}

#[test]
fn client_hints_and_device_tier_adapt_boot_plan_speculation_preloads_and_nonce() {
    let mut manifest = sample_manifest();
    manifest.chunks.push(AssetRecord {
        path: "assets/chunk.77889900aabb.js".to_owned(),
        hash: "77889900aabb".to_owned(),
        raw_bytes: 256,
        gz_bytes: None,
        br_bytes: None,
        integrity: None,
    });

    let constrained_hints = ClientHintsSnapshot::from_headers([("Save-Data", "on")]);
    assert_eq!(constrained_hints.device_tier(), DeviceTier::Constrained);

    // Order A: client hints before asset manifest.
    let page_a = SsrPageOptions::new("ConstrainedA", dummy_backend)
        .with_style_nonce("nonce-xyz")
        .with_client_hints(&constrained_hints)
        .with_asset_manifest(&manifest, "/");
    // Order B: asset manifest before client hints.
    let page_b = SsrPageOptions::new("ConstrainedB", dummy_backend)
        .with_style_nonce("nonce-xyz")
        .with_asset_manifest(&manifest, "/")
        .with_client_hints(&constrained_hints);

    for page in [&page_a, &page_b] {
        assert_eq!(page.device_tier, Some(DeviceTier::Constrained));
        assert!(page.extra_modulepreload_srcs.is_empty());
        let link = page.early_hints_link_header().expect("link header");
        assert!(link.contains("/assets/app.112233445566.js"), "{link}");
        assert!(!link.contains("chunk.77889900aabb.js"), "{link}");

        let html = ReactiveSsr::render_to_string(page, || Text("Constrained")).expect("render");
        assert!(!html.contains("speculationrules"), "{html}");
        assert!(!html.contains("chunk.77889900aabb.js"), "{html}");
        assert!(html.contains("/assets/app.112233445566.js"), "{html}");
        assert!(
            html.contains("<script data-nv-device-tier nonce=\"nonce-xyz\">"),
            "{html}"
        );
    }

    // High tier keeps speculation + chunks and respects AdaptiveBootPolicy::Disabled.
    let high_hints = ClientHintsSnapshot::from_headers([
        ("ECT", "4g"),
        ("RTT", "50"),
        ("Device-Memory", "8"),
    ]);
    let high_page = SsrPageOptions::new("High", dummy_backend)
        .with_asset_manifest(&manifest, "/")
        .with_client_hints(&high_hints)
        .with_adaptive_boot(AdaptiveBootPolicy::Disabled);
    assert_eq!(high_page.device_tier, Some(DeviceTier::High));
    assert_eq!(high_page.extra_modulepreload_srcs.len(), 1);
    let high_html = ReactiveSsr::render_to_string(&high_page, || Text("High")).expect("render");
    assert!(high_html.contains("speculationrules"), "{high_html}");
    assert!(high_html.contains("chunk.77889900aabb.js"), "{high_html}");
    assert!(!high_html.contains("data-nv-device-tier"), "{high_html}");
}
