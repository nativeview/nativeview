//! Static HTML document chrome, hydration bootstrap script, and `sitemap.xml` formatting for
//! `nativeview-docs-site build`.

use std::fmt::Write as _;

use nativeview_docs::DocsSiteConfig;
use nativeview_mdx::{API_INDEX_FILE_NAME, CompiledSite};
use nativeview_ui::{AppBrand, Polarity, Theme};

use crate::wasm_bundle::BUNDLE_STEM;

/// Document layout chrome derived strictly from `nativeview_ui::Theme` docs tokens.
/// Appearance-varying colors (canvas, ink, focus ring, landing hero glow) live in
/// `nativeview_docs_site::ssr` keyed on `html[data-nv-appearance]` and OS media queries.
pub(crate) fn docs_head_chrome() -> String {
    let code_font = Theme::preset(Polarity::Dark, AppBrand::Docs)
        .typography
        .code
        .family
        .css();
    format!(
        concat!(
            "<style data-nv-docs-chrome>",
            "*,*::before,*::after{{box-sizing:border-box;}}",
            "html,body{{margin:0;padding:0;width:100%;height:100%;",
            "font-family:Inter,-apple-system,BlinkMacSystemFont,\"Segoe UI\",Roboto,Helvetica,Arial,sans-serif;",
            "-webkit-font-smoothing:antialiased;text-rendering:optimizeLegibility;}}",
            "#app{{width:100%;height:100%;}}",
            "#app>[data-nv-id=\"1\"]{{width:100%;height:100%;}}",
            "[data-testid=\"docs-root\"]{{width:100%;height:100vh;overflow:hidden;}}",
            "[data-testid=\"docs-body\"]{{min-height:0;overflow:hidden;flex:1 1 0%;}}",
            "[data-testid=\"docs-sidebar-desktop\"]{{min-height:0;height:100%;}}",
            "[data-testid=\"docs-sidebar-scroll\"]{{min-height:0;overflow-y:auto;scrollbar-width:thin;}}",
            "[data-testid=\"docs-toc\"]{{min-height:0;height:100%;overflow-y:auto;}}",
            "[data-testid=\"docs-main-scroll\"]{{min-height:0;height:100%;overflow-y:auto;align-items:center;scrollbar-width:thin;}}",
            "[data-testid=\"docs-custom-scroll\"]{{min-height:0;width:100%;height:100%;overflow-y:auto;overflow-x:hidden;align-items:center;scrollbar-width:thin;}}",
            "[data-testid=\"docs-article-container\"]{{flex-shrink:0;padding-bottom:64px;}}",
            "[data-testid=\"landing-page\"],[data-testid=\"examples-gallery-page\"],[data-testid=\"progress-page\"],[data-testid=\"benchmarks-page\"],[data-testid=\"download-page\"]{{flex-shrink:0;}}",
            "[data-testid=\"landing-hero-h1\"] span,[data-testid=\"examples-hero-h1\"] span{{letter-spacing:-0.03em;line-height:1.1;}}",
            "[data-testid=\"docs-inlines\"] a{{text-underline-offset:3px;}}",
            "[data-testid^=\"docs-code-\"][data-testid$=\"-link\"]{{text-decoration-style:dotted;text-decoration-thickness:1px;text-underline-offset:3px;}}",
            "[data-testid=\"landing-cta-row\"] a,[data-testid=\"hero-tab-live\"],[data-testid=\"hero-tab-code\"],[data-testid=\"hero-tab-ir\"],[data-testid=\"landing-cli-copy\"],[data-testid^=\"examples-pg-tab-\"],[data-testid^=\"hero-host-\"]{{white-space:nowrap;}}",
            "a,button,[role=\"button\"],[role=\"link\"],[role=\"tab\"]{{cursor:pointer;}}",
            "a{{color:inherit;text-decoration:none;}}",
            "code,pre{{font-family:{code_font};}}",
            "</style>"
        ),
        code_font = code_font,
    )
}

pub(crate) fn canonical_url_for(site_url: &str, route: &str) -> String {
    let trimmed = route.trim().trim_matches('/');
    if trimmed.is_empty() {
        format!("{site_url}/")
    } else {
        format!("{site_url}/{trimmed}/")
    }
}

pub(crate) fn build_sitemap_xml(
    site: &CompiledSite,
    api_routes: &[(String, String, Option<String>)],
    site_cfg: &DocsSiteConfig,
    site_url: &str,
) -> String {
    let mut xml = String::with_capacity(
        (site.pages.len() + api_routes.len() + nativeview_docs_site::CUSTOM_ROUTES.len()) * 96 + 160,
    );
    xml.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    xml.push_str("<urlset xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\">\n");
    for meta in nativeview_docs_site::CUSTOM_ROUTES {
        let loc = canonical_url_for(site_url, meta.route);
        let _ = writeln!(xml, "  <url><loc>{}</loc></url>", escape_xml(&loc));
    }
    for page in &site.pages {
        let public_route = site_cfg.docs_route_for_content(&page.route);
        let loc = canonical_url_for(site_url, public_route.as_str());
        let _ = writeln!(xml, "  <url><loc>{}</loc></url>", escape_xml(&loc));
    }
    for (public_route, _, _) in api_routes {
        let loc = canonical_url_for(site_url, public_route);
        let _ = writeln!(xml, "  <url><loc>{}</loc></url>", escape_xml(&loc));
    }
    xml.push_str("</urlset>\n");
    xml
}

pub(crate) fn escape_xml(raw: &str) -> String {
    raw.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

/// Escapes JSON text for safe embedding inside an inline HTML `<script>` element.
///
/// Replaces `<`, `>`, U+2028, and U+2029 with standard RFC 8259 / JavaScript Unicode escapes so
/// `</script>`, `<!--`, `-->`, and line-separator characters can never break out of `<script>`.
pub(crate) fn escape_inline_script_json(json: &str) -> String {
    json.replace('<', "\\u003c")
        .replace('>', "\\u003e")
        .replace('\u{2028}', "\\u2028")
        .replace('\u{2029}', "\\u2029")
}

pub(crate) fn docs_head_preloads(base_path: &str, has_api_index: bool) -> String {
    let assets_prefix = if base_path.is_empty() {
        "/assets".to_string()
    } else {
        format!("{base_path}/assets")
    };
    let mut out = format!(
        "<link rel=\"modulepreload\" href=\"{assets_prefix}/{BUNDLE_STEM}.js\">\n\
         <link rel=\"preload\" href=\"{assets_prefix}/{BUNDLE_STEM}_bg.wasm\" as=\"fetch\" crossorigin>"
    );
    if has_api_index {
        let _ = write!(
            out,
            "\n<link rel=\"preload\" href=\"{base_path}/{API_INDEX_FILE_NAME}\" as=\"fetch\" crossorigin>"
        );
    }
    out
}

pub(crate) fn hydration_bootstrap_script(
    base_path: &str,
    encoded_island_srcs: &str,
    demos_manifest_json: &str,
) -> String {
    let assets_prefix = if base_path.is_empty() {
        "/assets".to_string()
    } else {
        format!("{base_path}/assets")
    };
    let escaped_base = base_path.replace('\\', "\\\\").replace('"', "\\\"");
    let escaped_srcs = encoded_island_srcs.replace('\\', "\\\\").replace('"', "\\\"");
    let safe_manifest = if demos_manifest_json.trim().is_empty() {
        "{}".to_owned()
    } else {
        escape_inline_script_json(demos_manifest_json)
    };
    // SSR rendered API links from `api.nv-api` and platform showcases from `demos_manifest_json`:
    // inline the demos manifest on `window.__NV_DEMOS_MANIFEST__` (zero extra fetch) and hand both
    // to Frame 0 so hydration adopts every node unchanged.
    format!(
        "<script>window.__NV_DEMOS_MANIFEST__={safe_manifest};</script>\n\
         <script type=\"module\">\n\
         import init, {{ hydrate_docs_app }} from \"{assets_prefix}/{BUNDLE_STEM}.js\";\n\
         (async () => {{\n\
           try {{\n\
             const apiIndex = fetch(\"{escaped_base}/{API_INDEX_FILE_NAME}\").then((r) => (r.ok ? r.arrayBuffer() : null)).then((b) => (b ? new Uint8Array(b) : undefined)).catch(() => undefined);\n\
             await init();\n\
             while (document.__nvHost?.nav?.app) await document.__nvHost.nav.app;\n\
             const manifestJson = window.__NV_DEMOS_MANIFEST__ ? JSON.stringify(window.__NV_DEMOS_MANIFEST__) : undefined;\n\
             const controller = hydrate_docs_app(\"app\", \"{escaped_base}\", \"{escaped_srcs}\", await apiIndex, manifestJson);\n\
             window.__NV_DOCS__ = controller;\n\
             window.dispatchEvent(new CustomEvent(\"nv:docs-hydrated\", {{ detail: {{ adopted: controller.adopted_nodes, mismatches: controller.mismatches, replayed_events: controller.replayed_events, reconciled_dirty_controls: controller.reconciled_dirty_controls }} }}));\n\
           }} catch (err) {{\n\
             console.error(\"[nativeview-docs] WASM hydration failed:\", err);\n\
             window.__NV_DOCS_ERROR__ = String(err);\n\
           }}\n\
         }})();\n\
         </script>"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_docs::DemoManifest;

    #[test]
    fn escape_inline_script_json_uses_valid_json_unicode_escapes() {
        let raw = r#"{"camera":[{"platform":"macos","dark":"</script><!--x-->\u0020"}]}"#
            .replace("\\u0020", "\u{2028}\u{2029}");
        let escaped = escape_inline_script_json(&raw);
        assert!(!escaped.contains('<'), "raw '<' leaked: {escaped}");
        assert!(!escaped.contains('>'), "raw '>' leaked: {escaped}");
        assert!(!escaped.contains("</script>"));
        assert!(!escaped.contains("<!--"));
        assert!(!escaped.contains("-->"));
        assert!(!escaped.contains("\\!"), "must not emit invalid JSON \\! escape");
        assert!(escaped.contains("\\u003c/script\\u003e"));
        assert!(escaped.contains("\\u003c!--x--\\u003e"));
        assert!(escaped.contains("\\u2028\\u2029"));

        // Must remain strictly valid JSON parseable by `DemoManifest`.
        let parsed = DemoManifest::from_json(&escaped).expect("escaped JSON must remain valid");
        assert_eq!(parsed.entries_for("camera").len(), 1);
    }

    #[test]
    fn hydration_bootstrap_script_inlines_safe_manifest_and_base_path() {
        let empty = hydration_bootstrap_script("", "", "");
        assert!(empty.contains("<script>window.__NV_DEMOS_MANIFEST__={};</script>"));
        assert!(empty.contains("from \"/assets/"));

        let tricky = r#"{"studio":[{"platform":"macos","dark":"/a/</script><!--b-->"}]}"#;
        let script = hydration_bootstrap_script("/nv", "studio=/nv/assets/s.js", tricky);
        assert!(script.contains("from \"/nv/assets/"));
        assert!(script.contains("while (document.__nvHost?.nav?.app) await document.__nvHost.nav.app;"));
        assert!(script.contains("hydrate_docs_app(\"app\", \"/nv\", \"studio=/nv/assets/s.js\", await apiIndex, manifestJson)"));
        // Exactly two closing </script> tags (one for manifest script, one for module script).
        assert_eq!(script.matches("</script>").count(), 2, "script breakout detected: {script}");
        assert!(!script.contains("<!--"), "raw HTML comment leaked into script: {script}");
    }

    #[test]
    fn docs_head_preloads_emits_js_wasm_and_optional_api_index() {
        let without_api = docs_head_preloads("", false);
        assert!(without_api.contains(&format!("<link rel=\"modulepreload\" href=\"/assets/{BUNDLE_STEM}.js\">")));
        assert!(without_api.contains(&format!("<link rel=\"preload\" href=\"/assets/{BUNDLE_STEM}_bg.wasm\" as=\"fetch\" crossorigin>")));
        assert!(!without_api.contains(API_INDEX_FILE_NAME));

        let with_api = docs_head_preloads("/nv", true);
        assert!(with_api.contains(&format!("<link rel=\"modulepreload\" href=\"/nv/assets/{BUNDLE_STEM}.js\">")));
        assert!(with_api.contains(&format!("<link rel=\"preload\" href=\"/nv/assets/{BUNDLE_STEM}_bg.wasm\" as=\"fetch\" crossorigin>")));
        assert!(with_api.contains(&format!("<link rel=\"preload\" href=\"/nv/{API_INDEX_FILE_NAME}\" as=\"fetch\" crossorigin>")));
    }
}
