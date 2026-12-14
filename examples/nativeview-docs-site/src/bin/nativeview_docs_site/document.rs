//! Static HTML document chrome, hydration bootstrap script, and `sitemap.xml` formatting for
//! `nativeview-docs-site build`.

use std::fmt::Write as _;
use std::sync::Arc;

use nativeview_backend_web::{SsrDocumentOptions, WebBackend};
use nativeview_docs::{DemoManifest, DocsSiteConfig, DocsViewport};
use nativeview_mdx::{API_INDEX_FILE_NAME, CompiledSite};
use nativeview_ui::{AppBrand, Polarity, Theme};
use nativeview_web_pack::manifest::{AssetManifest, resolve_asset_url};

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

fn escape_inline_js_string(raw: &str) -> String {
    raw.replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('<', "\\u003c")
        .replace('>', "\\u003e")
        .replace('\n', "\\n")
        .replace('\r', "\\r")
        .replace('\u{2028}', "\\u2028")
        .replace('\u{2029}', "\\u2029")
}

pub(crate) fn docs_head_preloads(
    base_path: &str,
    wasm_manifest: &AssetManifest,
    has_api_index: bool,
) -> String {
    let mut out = wasm_manifest.head_preload_tags(base_path);
    if has_api_index {
        let api_url = resolve_asset_url(base_path, API_INDEX_FILE_NAME);
        let _ = write!(
            out,
            "\n<link rel=\"preload\" href=\"{}\" as=\"fetch\" crossorigin>",
            escape_xml(&api_url),
        );
    }
    if let Some(font_style) = wasm_manifest.font_style_tag(base_path, None) {
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(&font_style);
    }
    out
}

pub(crate) fn hydration_bootstrap_script(
    base_path: &str,
    wasm_manifest: &AssetManifest,
    encoded_island_srcs: &str,
    demos_manifest_json: &str,
    include_api_index: bool,
) -> String {
    let entry_url = wasm_manifest.entry_url(base_path);
    let escaped_entry = escape_inline_js_string(&entry_url);
    let escaped_base = escape_inline_js_string(base_path);
    let escaped_srcs = escape_inline_js_string(encoded_island_srcs);
    let safe_manifest = if demos_manifest_json.trim().is_empty() {
        "{}".to_owned()
    } else {
        escape_inline_script_json(demos_manifest_json)
    };
    let (api_fetch_stmt, api_arg) = if include_api_index {
        let api_index_url = resolve_asset_url(base_path, API_INDEX_FILE_NAME);
        let escaped_api_index = escape_inline_js_string(&api_index_url);
        (
            format!(
                "             const apiIndex = fetch(\"{escaped_api_index}\").then((r) => (r.ok ? r.arrayBuffer() : null)).then((b) => (b ? new Uint8Array(b) : undefined)).catch(() => undefined);\n"
            ),
            "await apiIndex",
        )
    } else {
        (String::new(), "undefined")
    };
    // SSR rendered API links from `api.nv-api` (on `/docs/**` and `/docs/api/**` routes) and
    // platform showcases from `demos_manifest_json`: inline the demos manifest on
    // `window.__NV_DEMOS_MANIFEST__` (zero extra fetch) and hand `apiIndex` only when this route
    // requires it so Frame 0 adopts every node unchanged without fetching `api.nv-api` on custom
    // non-docs routes.
    format!(
        "<script>window.__NV_DEMOS_MANIFEST__={safe_manifest};</script>\n\
         <script type=\"module\">\n\
         import init, {{ hydrate_docs_app }} from \"{escaped_entry}\";\n\
         (async () => {{\n\
           try {{\n\
{api_fetch_stmt}\
             await init();\n\
             while (document.__nvHost?.nav?.app) await document.__nvHost.nav.app;\n\
             const manifestJson = window.__NV_DEMOS_MANIFEST__ ? JSON.stringify(window.__NV_DEMOS_MANIFEST__) : undefined;\n\
             const controller = hydrate_docs_app(\"app\", \"{escaped_base}\", \"{escaped_srcs}\", {api_arg}, manifestJson);\n\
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

#[allow(clippy::too_many_arguments)]
pub(crate) fn render_404_page(
    backend: &WebBackend,
    site: &Arc<CompiledSite>,
    demo_manifest: Option<&Arc<DemoManifest>>,
    base_path: &str,
    site_root: &str,
    head_chrome: &str,
    body_scripts: Option<&str>,
) -> Result<String, String> {
    let (ssr_out, head) = nativeview_docs_site::ssr::render_docs_ssr_with_backend(
        backend,
        site,
        None,
        demo_manifest,
        "/",
        base_path,
        DocsViewport::desktop_default(),
    )?;
    let favicon = resolve_asset_url(base_path, "assets/docs/favicon.svg");
    Ok(WebBackend::format_ssr_document(
        &ssr_out,
        &SsrDocumentOptions {
            title: "Native View Engine — Documentation".to_string(),
            description: Some("Native View Engine documentation".to_string()),
            canonical_url: Some(format!("{site_root}/")),
            og_image: None,
            favicon: Some(favicon),
            lang: Some("en".to_string()),
            stylesheet_links: Vec::new(),
            head_extra: Some(format!("{head}{head_chrome}")),
            body_scripts: body_scripts.map(str::to_string),
            enable_event_replay: body_scripts.is_some(),
            style_nonce: None,
            ..Default::default()
        },
    ))
}

/// Builds a compact, standards-compliant 16×16 1-bit BMP-in-ICO (`/favicon.ico`, 198 bytes)
/// displaying a crisp white "NV" monogram on a dark slate badge so root `/favicon.ico` requests
/// never 404.
pub(crate) fn build_minimal_favicon_ico() -> Vec<u8> {
    // 16 rows top-to-bottom (bit 15 = leftmost pixel; 1 = light foreground, 0 = dark background).
    const ROWS_TOP_DOWN: [u16; 16] = [
        0x0000, 0x0000, 0x0000, 0x0000,
        0x4242, 0x6242, 0x7242, 0x5A42,
        0x4E42, 0x4624, 0x4224, 0x4218,
        0x0000, 0x0000, 0x0000, 0x0000,
    ];
    let mut ico = Vec::with_capacity(198);
    // ICONDIR (6 bytes): reserved=0, type=1 (ICO), count=1.
    ico.extend_from_slice(&[0, 0, 1, 0, 1, 0]);
    // ICONDIRENTRY (16 bytes): 16x16, 2 colors, 1 plane, 1 bpp, size=176, offset=22.
    ico.extend_from_slice(&[16, 16, 2, 0, 1, 0, 1, 0, 176, 0, 0, 0, 22, 0, 0, 0]);
    // BITMAPINFOHEADER (40 bytes): size=40, w=16, h=32 (XOR+AND), planes=1, bpp=1, img=128.
    ico.extend_from_slice(&40u32.to_le_bytes());
    ico.extend_from_slice(&16i32.to_le_bytes());
    ico.extend_from_slice(&32i32.to_le_bytes());
    ico.extend_from_slice(&1u16.to_le_bytes());
    ico.extend_from_slice(&1u16.to_le_bytes());
    ico.extend_from_slice(&0u32.to_le_bytes());
    ico.extend_from_slice(&128u32.to_le_bytes());
    ico.extend_from_slice(&[0u8; 16]);
    // Color palette (2 entries, BGRA): 0 = #0F172A, 1 = #F8FAFC.
    ico.extend_from_slice(&[0x2A, 0x17, 0x0F, 0x00, 0xFC, 0xFA, 0xF8, 0x00]);
    // XOR bitmap (16 rows bottom-up, 4-byte aligned per row).
    for &row in ROWS_TOP_DOWN.iter().rev() {
        let [hi, lo] = row.to_be_bytes();
        ico.extend_from_slice(&[hi, lo, 0, 0]);
    }
    // AND mask (16 rows × 4 bytes, all 0 = opaque).
    ico.extend_from_slice(&[0u8; 64]);
    ico
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use nativeview_docs::DemoManifest;
    use nativeview_web_pack::manifest::{ASSET_MANIFEST_SCHEMA_VERSION, AssetRecord};

    fn sample_manifest() -> AssetManifest {
        AssetManifest {
            schema_version: ASSET_MANIFEST_SCHEMA_VERSION,
            entry: AssetRecord {
                path: "assets/nativeview_docs_site.a1b2c3d4e5f6.js".into(),
                hash: "a1b2c3d4e5f6".into(),
                raw_bytes: 12000,
                gz_bytes: Some(4000),
                br_bytes: Some(3200),
                integrity: Some("sha384-jsHash".into()),
            },
            chunks: Vec::new(),
            wasm: Some(AssetRecord {
                path: "assets/nativeview_docs_site.112233445566.wasm".into(),
                hash: "112233445566".into(),
                raw_bytes: 250000,
                gz_bytes: Some(90000),
                br_bytes: Some(72000),
                integrity: Some("sha384-wasmHash".into()),
            }),
            assets: BTreeMap::new(),
            dictionaries: Vec::new(),
            fonts: Vec::new(),
        }
    }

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
    fn hydration_bootstrap_script_inlines_safe_manifest_and_hashed_entry() {
        let manifest = sample_manifest();
        let empty = hydration_bootstrap_script("", &manifest, "", "", false);
        assert!(empty.contains("<script>window.__NV_DEMOS_MANIFEST__={};</script>"));
        assert!(empty.contains("from \"/assets/nativeview_docs_site.a1b2c3d4e5f6.js\""));
        assert!(!empty.contains(API_INDEX_FILE_NAME), "custom route bootstrap must not fetch api.nv-api: {empty}");
        assert!(empty.contains("hydrate_docs_app(\"app\", \"\", \"\", undefined, manifestJson)"));

        let tricky = r#"{"studio":[{"platform":"macos","dark":"/a/</script><!--b-->"}]}"#;
        let script = hydration_bootstrap_script("/nv", &manifest, "studio=/nv/assets/s.js", tricky, true);
        assert!(script.contains("from \"/nv/assets/nativeview_docs_site.a1b2c3d4e5f6.js\""));
        assert!(script.contains(&format!("fetch(\"/nv/{API_INDEX_FILE_NAME}\")")));
        assert!(script.contains("while (document.__nvHost?.nav?.app) await document.__nvHost.nav.app;"));
        assert!(script.contains("hydrate_docs_app(\"app\", \"/nv\", \"studio=/nv/assets/s.js\", await apiIndex, manifestJson)"));
        // Exactly two closing </script> tags (one for manifest script, one for module script).
        assert_eq!(script.matches("</script>").count(), 2, "script breakout detected: {script}");
        assert!(!script.contains("<!--"), "raw HTML comment leaked into script: {script}");

        // Escapes `<` in `<script type="module">` string interpolations & normalizes base_path == "/".
        let breakout = hydration_bootstrap_script("/", &manifest, "x=</script><!--y-->", "{}", true);
        assert!(breakout.contains(&format!("fetch(\"/{API_INDEX_FILE_NAME}\")")));
        assert!(!breakout.contains(&format!("fetch(\"//{API_INDEX_FILE_NAME}\")")));
        assert!(breakout.contains("x=\\u003c/script\\u003e\\u003c!--y--\\u003e"));
        assert_eq!(breakout.matches("</script>").count(), 2, "module script breakout: {breakout}");
        assert!(!breakout.contains("<!--"), "HTML comment leaked into module script: {breakout}");
    }

    #[test]
    fn docs_head_preloads_emits_hashed_js_wasm_and_optional_api_index() {
        let manifest = sample_manifest();
        let without_api = docs_head_preloads("", &manifest, false);
        assert!(without_api.contains("<link rel=\"modulepreload\" href=\"/assets/nativeview_docs_site.a1b2c3d4e5f6.js\" integrity=\"sha384-jsHash\" crossorigin=\"anonymous\">"));
        assert!(without_api.contains("<link rel=\"preload\" href=\"/assets/nativeview_docs_site.112233445566.wasm\" as=\"fetch\" integrity=\"sha384-wasmHash\" crossorigin>"));
        assert!(!without_api.contains(API_INDEX_FILE_NAME));

        let with_api = docs_head_preloads("/nv", &manifest, true);
        assert!(with_api.contains("<link rel=\"modulepreload\" href=\"/nv/assets/nativeview_docs_site.a1b2c3d4e5f6.js\" integrity=\"sha384-jsHash\" crossorigin=\"anonymous\">"));
        assert!(with_api.contains("<link rel=\"preload\" href=\"/nv/assets/nativeview_docs_site.112233445566.wasm\" as=\"fetch\" integrity=\"sha384-wasmHash\" crossorigin>"));
        assert!(with_api.contains(&format!("<link rel=\"preload\" href=\"/nv/{API_INDEX_FILE_NAME}\" as=\"fetch\" crossorigin>")));

        let root_slash = docs_head_preloads("/", &manifest, true);
        assert!(root_slash.contains(&format!("<link rel=\"preload\" href=\"/{API_INDEX_FILE_NAME}\" as=\"fetch\" crossorigin>")));
        assert!(!root_slash.contains(&format!("href=\"//{API_INDEX_FILE_NAME}\"")));
    }

    #[test]
    fn minimal_favicon_ico_has_valid_header_and_size() {
        let ico = build_minimal_favicon_ico();
        assert_eq!(ico.len(), 198);
        assert_eq!(&ico[0..6], &[0, 0, 1, 0, 1, 0]);
        assert_eq!(ico[6], 16);
        assert_eq!(ico[7], 16);
        assert_eq!(u32::from_le_bytes(ico[14..18].try_into().unwrap()), 176);
        assert_eq!(u32::from_le_bytes(ico[18..22].try_into().unwrap()), 22);
    }
}
