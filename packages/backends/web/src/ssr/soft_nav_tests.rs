use super::*;
use crate::sanitize::is_safe_web_attr;
use crate::ssr::SsrOutput;
use crate::WebBackend;
use nativeview_store::NodeStore;

#[test]
fn soft_nav_policy_defaults_on_for_static_and_islands_only_off_for_full() {
    assert!(!SsrSoftNavigation::Auto.is_enabled_for(SsrHydrationMode::Full));
    assert!(SsrSoftNavigation::Auto.is_enabled_for(SsrHydrationMode::Static));
    assert!(SsrSoftNavigation::Auto.is_enabled_for(SsrHydrationMode::IslandsOnly));
    assert!(SsrSoftNavigation::Enabled.is_enabled_for(SsrHydrationMode::Full));
    assert!(!SsrSoftNavigation::Disabled.is_enabled_for(SsrHydrationMode::Static));
    assert!(!SsrSoftNavigation::Disabled.is_enabled_for(SsrHydrationMode::IslandsOnly));
}

#[test]
fn scripts_and_css_have_no_breakouts_or_vendor_prefixes_and_honor_nonce() {
    let contains_ascii_ci = |haystack: &str, needle: &str| {
        haystack.as_bytes().windows(needle.len()).any(|w| w.eq_ignore_ascii_case(needle.as_bytes()))
    };
    for payload in [SOFT_NAV_SCRIPT_FN, READER_ENHANCE_SCRIPT_FN, NV_READER_ENHANCE_CSS] {
        assert!(!payload.is_empty());
        assert!(
            !contains_ascii_ci(payload, "</script"),
            "must not contain </script breakout"
        );
        assert!(
            !contains_ascii_ci(payload, "</style"),
            "must not contain </style breakout"
        );
        assert!(
            !payload.contains(":-"),
            "emitted CSS/JS must not contain `:-` vendor pseudo-element sequences"
        );
    }
    for script in [SOFT_NAV_SCRIPT_FN, READER_ENHANCE_SCRIPT_FN] {
        assert!(
            !script.contains("._") && !script.contains("__nv"),
            "emitted JS must use clean camelCase property names without `._` or `__nv`"
        );
    }

    let soft = soft_nav_script_tag(Some("n\"1"));
    assert!(soft.starts_with("<script data-nv-soft-nav nonce=\"n&quot;1\">("));
    assert!(soft.ends_with(")();</script>"));

    let reader = reader_enhance_script_tag(None);
    assert!(reader.starts_with("<script data-nv-reader-enhance>("));
    assert!(reader.ends_with(")();</script>"));
}

#[test]
fn render_ssr_document_emits_soft_nav_speculation_and_reader_assets_correctly() {
    let store = NodeStore::new();
    let web = WebBackend::new();

    // Full mode: Auto disables soft nav and reader enhancements when HTML has no table/footnote.
    let full = web.render_ssr_document(&store, &SsrDocumentOptions::default());
    assert!(!full.contains("data-nv-soft-nav"));
    assert!(!full.contains("speculationrules"));
    assert!(!full.contains("data-nv-reader"));

    // Static mode: Auto enables soft nav, speculationrules, and reader enhancements.
    let static_doc = web.render_ssr_document(
        &store,
        &SsrDocumentOptions::default().with_hydration_mode(SsrHydrationMode::Static),
    );
    assert!(static_doc.contains("data-nv-soft-nav"));
    assert!(static_doc.contains("speculationrules"));
    assert!(static_doc.contains("data-nv-reader"));
    assert!(static_doc.contains("data-nv-reader-enhance"));

    // IslandsOnly mode: Auto enables soft nav, speculationrules, and reader enhancements.
    let islands_doc = web.render_ssr_document(
        &store,
        &SsrDocumentOptions::default()
            .with_hydration_mode(SsrHydrationMode::IslandsOnly)
            .with_style_nonce("nonce-xyz"),
    );
    assert!(islands_doc.contains("<script data-nv-soft-nav nonce=\"nonce-xyz\">"));
    assert!(islands_doc.contains("<style data-nv-reader nonce=\"nonce-xyz\">"));
    assert!(islands_doc.contains("<script data-nv-reader-enhance nonce=\"nonce-xyz\">"));
    assert!(islands_doc.contains("<script type=\"speculationrules\" nonce=\"nonce-xyz\">"));

    // Opt-outs work independently.
    let no_spec = web.render_ssr_document(
        &store,
        &SsrDocumentOptions::default()
            .with_hydration_mode(SsrHydrationMode::Static)
            .with_speculation_rules(false)
            .with_reader_enhancements(false),
    );
    assert!(no_spec.contains("data-nv-soft-nav"));
    assert!(!no_spec.contains("type=\"speculationrules\""));
    assert!(!no_spec.contains("<style data-nv-reader"));
    assert!(!no_spec.contains("<script data-nv-reader-enhance"));

    // Existing speculationrules in head_extra is not duplicated.
    let dedup = web.render_ssr_document(
        &store,
        &SsrDocumentOptions {
            head_extra: Some("<script type=\"speculationrules\">{\"prefetch\":[]}</script>".into()),
            ..SsrDocumentOptions::default().with_hydration_mode(SsrHydrationMode::Static)
        },
    );
    assert_eq!(dedup.matches("speculationrules").count(), 1);

    // Full mode still emits reader enhancements on demand when bleed-table or footnote is present.
    let ssr_with_fn = SsrOutput {
        base_css: crate::NV_BASE_RESET_CSS,
        style_css: String::new(),
        rule_hashes: Vec::new(),
        html: r##"<a href="#fn-1" data-nv-fn-ref="1">1</a>"##.to_owned(),
        root_hash: 1,
        discovered_roots: Vec::new(),
    };
    let full_with_fn = WebBackend::format_ssr_document(&ssr_with_fn, &SsrDocumentOptions::default());
    assert!(!full_with_fn.contains("data-nv-soft-nav"));
    assert!(full_with_fn.contains("data-nv-reader"));
    assert!(full_with_fn.contains("data-nv-reader-enhance"));
}

#[test]
fn sanitizer_allowlists_all_public_reading_and_persist_data_attributes() {
    for attr in [
        "data-nv-persist",
        "data-nv-persist-reuse",
        "data-nv-active-href",
        "data-nv-active-class",
        "data-nv-hard-nav",
        "data-nv-bleed-table",
        "data-nv-bleed-scroll",
        "data-nv-bleed-toolbar",
        "data-nv-bleed-expand",
        "data-nv-bleed-title",
        "data-nv-sticky-first-col",
        "data-nv-fn-ref",
        "data-nv-fn-item",
        "data-nv-fn-list",
        "data-nv-fn-backref",
        "data-nv-fn-jump-label",
    ] {
        assert!(is_safe_web_attr(attr, "value"), "{attr} must be allowlisted");
        assert!(is_safe_web_attr(attr, ""), "{attr} must allow empty boolean value");
    }
    assert!(!is_safe_web_attr("data-nv-internal-secret", "1"));
}

#[test]
fn multi_page_ssr_documents_support_persist_reuse_tables_and_footnotes() {
    const PAGE_CSS: &str = concat!(
        "<style data-demo-layout>",
        "body{margin:0;font:15px/1.6 system-ui,-apple-system,sans-serif;",
        "background:light-dark(#f8fafc,#0d1015);color:light-dark(#0f172a,#e6edf3)}",
        ".shell{display:grid;grid-template-columns:240px minmax(0,1fr);min-height:100vh}",
        "@media (max-width:1023px){.shell{grid-template-columns:minmax(0,1fr)}#sidebar{display:none}}",
        "#sidebar{position:sticky;top:0;height:100vh;overflow-y:auto;padding:16px;box-sizing:border-box;",
        "border-right:1px solid light-dark(rgba(15,23,42,.1),rgba(255,255,255,.12));",
        "background:light-dark(#fff,#12161d)}",
        "#sidebar a{display:block;padding:7px 10px;border-radius:8px;color:inherit;text-decoration:none;margin:2px 0}",
        "#sidebar a[aria-current=\"page\"]{background:light-dark(#e0ecff,#1d3557);color:light-dark(#1d4ed8,#93c5fd);font-weight:600}",
        "#sidebar input{width:100%;box-sizing:border-box;padding:7px 10px;margin:8px 0 12px;border-radius:8px;",
        "border:1px solid light-dark(rgba(15,23,42,.16),rgba(255,255,255,.18));background:transparent;color:inherit}",
        ".spacer-nav{height:36px;font-size:12px;opacity:.65;padding:6px 10px}",
        "main{padding:32px 24px 80px;max-width:720px;margin:0 auto;min-width:0;box-sizing:border-box;width:100%}",
        "h1{margin:0 0 12px;font-size:1.75rem;letter-spacing:-.02em}",
        "p{margin:0 0 1rem}",
        "[data-nv-fn-ref]{display:inline-flex;align-items:center;justify-content:center;min-width:1.35em;",
        "padding:0 5px;margin:0 2px;border-radius:6px;font-size:.75rem;font-weight:600;text-decoration:none;",
        "background:light-dark(rgba(29,78,216,.12),rgba(96,165,250,.18));color:light-dark(#1d4ed8,#93c5fd)}",
        "table th,table td{padding:11px 22px;text-align:left;border-bottom:1px solid light-dark(rgba(15,23,42,.1),rgba(255,255,255,.1));white-space:nowrap}",
        "table td:not(:first-child){font-variant-numeric:tabular-nums}",
        ".nv-footnotes ol{padding-left:1.25rem}.nv-footnotes li{padding:6px 8px;margin:4px 0}",
        "</style>",
    );

    let mut sidebar_items = String::from(
        r#"<aside id="sidebar" data-nv-persist="nav-rail" data-nv-active-class="is-current">"#,
    );
    sidebar_items.push_str(
        r#"<strong>Documentation</strong><input id="nav-filter" type="search" placeholder="Filter sections…">"#,
    );
    sidebar_items.push_str(
        r#"<details id="nav-details"><summary>Advanced Topics</summary><p>Persistent disclosure state.</p></details>"#,
    );
    for i in 1..=8 {
        sidebar_items.push_str(&format!(r#"<div class="spacer-nav">Topic {i}.0</div>"#));
    }
    sidebar_items.push_str(
        r#"<nav><a href="/page-a" aria-current="page">Overview &amp; Benchmarks</a><a href="/page-b">Architecture Guide</a><a href="/page-c" data-nv-hard-nav="true">External Release Notes</a></nav>"#,
    );
    for i in 9..=48 {
        sidebar_items.push_str(&format!(r#"<div class="spacer-nav">Section {i}.0</div>"#));
    }
    sidebar_items.push_str("</aside>");

    let table_html = concat!(
        r#"<div data-nv-bleed-table="" data-nv-sticky-first-col="true" data-nv-bleed-title="Quarterly Latency &amp; Throughput Matrix">"#,
        r#"<div data-nv-bleed-toolbar=""><span>Quarterly Latency &amp; Throughput Matrix</span><button type="button" data-nv-bleed-expand="">Expand</button></div>"#,
        r#"<div data-nv-bleed-scroll=""><table><thead><tr>"#,
        r#"<th>Deployment Region</th><th>Median Latency (P50)</th><th>Tail Latency (P95)</th><th>Extreme Tail (P99)</th><th>Sustained Throughput (req/s)</th><th>Edge Cache Hit Ratio</th><th>Cold Instance Boot</th><th>Resident Memory (MB)</th>"#,
        r#"</tr></thead><tbody>"#,
        r#"<tr><td>us-east-1 (Virginia)</td><td>4.2 ms</td><td>11.8 ms</td><td>24.1 ms</td><td>18,400 req/s</td><td>98.4%</td><td>12 ms</td><td>42.5 MB</td></tr>"#,
        r#"<tr><td>eu-central-1 (Frankfurt)</td><td>5.1 ms</td><td>13.4 ms</td><td>27.9 ms</td><td>15,920 req/s</td><td>97.9%</td><td>14 ms</td><td>44.1 MB</td></tr>"#,
        r#"<tr><td>ap-northeast-1 (Tokyo)</td><td>6.0 ms</td><td>15.2 ms</td><td>31.4 ms</td><td>14,210 req/s</td><td>97.1%</td><td>15 ms</td><td>45.8 MB</td></tr>"#,
        r#"<tr><td>sa-east-1 (Sao Paulo)</td><td>7.4 ms</td><td>18.6 ms</td><td>38.2 ms</td><td>11,050 req/s</td><td>96.2%</td><td>18 ms</td><td>46.3 MB</td></tr>"#,
        r#"</tbody></table></div></div>"#,
    );

    let mut filler_paras = String::new();
    for i in 1..=8 {
        filler_paras.push_str(&format!(
            "<p>Paragraph {i}: Editorial layouts keep reading measures near 65 characters while letting wide benchmark tables break cleanly beyond the prose column without triggering horizontal page overflow.</p>"
        ));
    }

    let main_a = format!(
        concat!(
            r##"<main><h1>Overview &amp; Benchmarks</h1>"##,
            r##"<p>Progressive soft navigation preserves persistent navigation rails while negotiating lightweight reuse stubs via HTTP headers"##,
            r##"<a id="fnref-1" href="#fn-1" data-nv-fn-ref="1">1</a>. "##,
            r##"Wide comparison tables expand into a top-layer modal dialog on desktop and bleed edge-to-edge on narrow viewports"##,
            r##"<a id="fnref-2" href="#fn-2" data-nv-fn-ref="2">2</a>.</p>"##,
            r##"{table}"##,
            r##"<p>Long-form technical articles often place citations near viewport edges, requiring automatic viewport clamping"##,
            r##"<a id="fnref-3" href="#fn-3" data-nv-fn-ref="3">3</a>.</p>"##,
            r##"{filler}"##,
            r##"<section class="nv-footnotes" data-nv-fn-list=""><h2>Notes</h2><ol>"##,
            r##"<li id="fn-1" data-nv-fn-item="1">Negotiated via <code>X-NV-Persist</code> with <code>Vary</code> semantics per <a href="/spec-rfc9110">RFC 9110 caching rules</a>. <a href="#fnref-1" data-nv-fn-backref="" aria-label="Back to reference">↩</a></li>"##,
            r##"<li id="fn-2" data-nv-fn-item="2">Sticky headers and optional sticky first columns stay legible across horizontal scrolling. <a href="#fnref-2" data-nv-fn-backref="" aria-label="Back to reference">↩</a></li>"##,
            r##"<li id="fn-3" data-nv-fn-item="3">Popover positioning flips above or below the trigger and clamps inside mobile safe margins. <a href="#fnref-3" data-nv-fn-backref="" aria-label="Back to reference">↩</a></li>"##,
            r##"</ol></section></main>"##,
        ),
        table = table_html,
        filler = filler_paras,
    );

    let ssr_a = SsrOutput {
        base_css: crate::NV_BASE_RESET_CSS,
        style_css: String::new(),
        rule_hashes: Vec::new(),
        html: format!(r#"<div class="shell">{sidebar_items}{main_a}</div>"#),
        root_hash: 101,
        discovered_roots: Vec::new(),
    };
    let ssr_b_full = SsrOutput {
        base_css: crate::NV_BASE_RESET_CSS,
        style_css: String::new(),
        rule_hashes: Vec::new(),
        html: format!(
            r#"<div class="shell">{sidebar_items}<main><h1>Architecture Guide</h1><p>Full-document fallback response for Page B.</p></main></div>"#
        ),
        root_hash: 102,
        discovered_roots: Vec::new(),
    };
    let ssr_b_reuse = SsrOutput {
        // Active document already keeps `<style data-nv-base>` across soft navs.
        base_css: "",
        style_css: String::new(),
        rule_hashes: Vec::new(),
        html: r#"<div class="shell"><div data-nv-persist="nav-rail" data-nv-persist-reuse="" data-nv-active-href="/page-b"></div><main><h1>Architecture Guide</h1><p>Soft-navigated content reusing the mounted sidebar DOM subtree with zero reload.</p></main></div>"#.to_owned(),
        root_hash: 103,
        discovered_roots: Vec::new(),
    };
    let ssr_c = SsrOutput {
        base_css: crate::NV_BASE_RESET_CSS,
        style_css: String::new(),
        rule_hashes: Vec::new(),
        html: r#"<main><h1>External Release Notes</h1><p>Loaded via full hard navigation.</p></main>"#.to_owned(),
        root_hash: 104,
        discovered_roots: Vec::new(),
    };

    let make_opts = |title: &str, canonical: &str, reuse: bool| {
        SsrDocumentOptions {
            title: title.to_owned(),
            description: Some(format!("Description for {title}")),
            canonical_url: Some(canonical.to_owned()),
            head_extra: Some(PAGE_CSS.to_owned()),
            // Reuse stub omits repeated scripts/reader CSS because the active document already holds them.
            soft_navigation: if reuse {
                SsrSoftNavigation::Disabled
            } else {
                SsrSoftNavigation::Auto
            },
            disable_reader_enhancements: reuse,
            disable_view_transitions: reuse,
            ..Default::default()
        }
        .with_hydration_mode(SsrHydrationMode::Static)
    };

    let doc_a = WebBackend::format_ssr_document(&ssr_a, &make_opts("Page A — Benchmarks", "/page-a", false));
    let doc_b_full = WebBackend::format_ssr_document(&ssr_b_full, &make_opts("Page B — Architecture", "/page-b", false));
    let doc_b_reuse = WebBackend::format_ssr_document(&ssr_b_reuse, &make_opts("Page B — Architecture", "/page-b", true));
    let doc_c = WebBackend::format_ssr_document(&ssr_c, &make_opts("Page C — Releases", "/page-c", false));

    assert!(doc_a.contains("data-nv-soft-nav"));
    assert!(doc_a.contains("data-nv-reader-enhance"));
    assert!(doc_b_reuse.contains("data-nv-persist-reuse"));
    assert!(doc_b_reuse.len() < 5120, "reuse stub should be < 5 KB, got {}", doc_b_reuse.len());

    if let Ok(dir) = std::env::var("NV_DUMP_FIXTURE_DIR") {
        let dir = std::path::Path::new(&dir);
        std::fs::create_dir_all(dir).expect("mkdir fixture dir");
        std::fs::write(dir.join("page_a.html"), &doc_a).expect("write page_a");
        std::fs::write(dir.join("page_b_full.html"), &doc_b_full).expect("write page_b_full");
        std::fs::write(dir.join("page_b_reuse.html"), &doc_b_reuse).expect("write page_b_reuse");
        std::fs::write(dir.join("page_c.html"), &doc_c).expect("write page_c");
    }
}
