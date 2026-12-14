//! Static HTML document chrome, hydration bootstrap script, and `sitemap.xml` formatting for
//! `nativeview-docs-site build`.

use std::fmt::Write as _;
use std::sync::Arc;

use nativeview_backend_web::{SsrDocumentOptions, WebBackend};
use nativeview_docs::{DemoManifest, DocsSiteConfig, DocsViewport};
use nativeview_interop::CHANNEL_ID_THEME;
use nativeview_island::attr as island_attr;
use nativeview_mdx::{API_MANIFEST_FILE_NAME, CompiledSite, api_crate_shard_path};
use nativeview_system_env::{ColorScheme, ContrastLevel, ThemeSnapshot};
use nativeview_ui::{AppBrand, Polarity, Theme};
use nativeview_web_pack::manifest::{
    ASSET_MANIFEST_SCHEMA_VERSION, AssetManifest, AssetRecord, resolve_asset_url,
};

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
    api_crate_shard: Option<&str>,
) -> String {
    let mut out = wasm_manifest.head_preload_tags(base_path);
    if has_api_index {
        let api_url = resolve_asset_url(base_path, API_MANIFEST_FILE_NAME);
        let _ = write!(
            out,
            "\n<link rel=\"preload\" href=\"{}\" as=\"fetch\" crossorigin>",
            escape_xml(&api_url),
        );
        if let Some(crate_name) = api_crate_shard {
            let shard_url = resolve_asset_url(base_path, &api_crate_shard_path(crate_name));
            let _ = write!(
                out,
                "\n<link rel=\"preload\" href=\"{}\" as=\"fetch\" crossorigin>",
                escape_xml(&shard_url),
            );
        }
    }
    if let Some(font_style) = wasm_manifest.font_style_tag(base_path, None) {
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(&font_style);
    }
    out
}

/// Emits route-scoped `<link rel="modulepreload">` / `<link rel="preload" as="fetch">` tags for
/// an island-hosted example page (`/examples/kitchen-sink/`, `/examples/studio/`), reusing
/// [`AssetManifest::head_preload_tags`] so zero `docs_site.wasm` assets are preloaded.
pub(crate) fn island_head_preloads(
    base_path: &str,
    js_rel: &str,
    wasm_rel: Option<&str>,
) -> String {
    let manifest = AssetManifest {
        schema_version: ASSET_MANIFEST_SCHEMA_VERSION,
        entry: AssetRecord {
            path: js_rel.trim_start_matches('/').to_string(),
            hash: String::new(),
            raw_bytes: 0,
            gz_bytes: None,
            br_bytes: None,
            integrity: None,
        },
        chunks: Vec::new(),
        wasm: wasm_rel.map(|w| AssetRecord {
            path: w.trim_start_matches('/').to_string(),
            hash: String::new(),
            raw_bytes: 0,
            gz_bytes: None,
            br_bytes: None,
            integrity: None,
        }),
        assets: std::collections::BTreeMap::new(),
        dictionaries: Vec::new(),
        fonts: Vec::new(),
    };
    manifest.head_preload_tags(base_path)
}

fn theme_snapshot_js_array(scheme: ColorScheme, contrast: ContrastLevel) -> String {
    let bytes = ThemeSnapshot {
        color_scheme: Some(scheme),
        contrast,
        ..ThemeSnapshot::default()
    }
    .to_repr_c_bytes();
    let mut out = String::with_capacity(48);
    out.push('[');
    for (i, b) in bytes.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let _ = write!(out, "{b}");
    }
    out.push(']');
    out
}

/// Body scripts for standalone island-hosted example routes (`/examples/studio/`,
/// `/examples/kitchen-sink/`): wires static chrome (`?demo=` deep links, appearance toggle +
/// `CHANNEL_ID_THEME` broadcast, Suspend/Resume/Reset toolbar controls, and Search navigation)
/// before booting the SSR island directly via [`nativeview_island_web::standalone_island_boot_script`]
/// with zero `docs_site.wasm`.
pub(crate) fn island_example_body_scripts(base_path: &str) -> String {
    let search_href = escape_inline_js_string(&resolve_asset_url(base_path, "docs/?search=1"));
    let storage_key = escape_inline_js_string(nativeview_docs_site::THEME_MODE_STORAGE_KEY);
    let light_wire = theme_snapshot_js_array(ColorScheme::Light, ContrastLevel::Standard);
    let dark_wire = theme_snapshot_js_array(ColorScheme::Dark, ContrastLevel::Standard);
    let light_hc_wire = theme_snapshot_js_array(ColorScheme::Light, ContrastLevel::High);
    let dark_hc_wire = theme_snapshot_js_array(ColorScheme::Dark, ContrastLevel::High);
    let boot = nativeview_island_web::standalone_island_boot_script();
    format!(
        r#"<script data-nv-island-chrome>
(()=>{{
  const d=document,de=d.documentElement,KEY="{storage_key}",CH={channel_theme};
  const WIRES={{light:{light_wire},dark:{dark_wire},"light-hc":{light_hc_wire},"dark-hc":{dark_hc_wire}}};
  const mqDark=window.matchMedia?.("(prefers-color-scheme: dark)");
  const mqHc=window.matchMedia?.("(prefers-contrast: more)");
  const host=()=>(d.__nvHost??={{}});
  function publishTheme(token){{
    const arr=WIRES[token]||WIRES.dark;
    const bytes=new Uint8Array(arr);
    const h=host();
    h.channels??=new Map();
    let c=h.channels.get(CH);
    if(!c)h.channels.set(CH,(c={{last:undefined,subs:new Set()}}));
    c.last=bytes;
    for(const f of [...c.subs]){{try{{f(bytes.slice());}}catch(e){{console.error(e);}}}}
  }}
  function resolveToken(mode){{
    const scheme=(mode==="light"||mode==="dark")?mode:(mqDark?.matches?"dark":"light");
    return scheme+(mqHc?.matches?"-hc":"");
  }}
  function currentMode(){{
    try{{const m=localStorage.getItem(KEY);return(m==="light"||m==="dark")?m:"system";}}catch(_){{return"system";}}
  }}
  function applyMode(mode){{
    try{{if(mode==="system")localStorage.removeItem(KEY);else localStorage.setItem(KEY,mode);}}catch(_){{}}
    if(mode==="system")de.removeAttribute("data-theme-mode");else de.setAttribute("data-theme-mode",mode);
    const token=resolveToken(mode);
    de.setAttribute("data-nv-appearance",token);
    de.setAttribute("data-theme",token.startsWith("light")?"light":"dark");
    for(const m of["system","light","dark"]){{
      const btn=d.querySelector('[data-testid="docs-theme-mode-'+m+'"]');
      if(btn)btn.setAttribute("aria-pressed",m===mode?"true":"false");
    }}
    publishTheme(token);
  }}
  const initialToken=de.getAttribute("data-nv-appearance")||resolveToken(currentMode());
  const isDark=!initialToken.startsWith("light");
  const demo=(new URLSearchParams(location.search).get("demo")||"").trim();
  const hostEl=d.querySelector("[{attr_island}][{attr_src}]");
  if(hostEl){{
    const app=hostEl.getAttribute("{attr_app}")||"";
    let cfg="theme="+(isDark?"dark":"light");
    if(app==="kitchen-sink"&&demo)cfg+="&chrome=minimal";
    if(demo)cfg+="&demo="+encodeURIComponent(demo);
    hostEl.setAttribute("{attr_config}",cfg);
  }}
  publishTheme(initialToken);
  function wire(){{
    for(const m of["system","light","dark"]){{
      const btn=d.querySelector('[data-testid="docs-theme-mode-'+m+'"]');
      if(btn){{
        btn.setAttribute("aria-pressed",m===currentMode()?"true":"false");
        btn.addEventListener("click",(e)=>{{e.preventDefault();applyMode(m);}});
      }}
    }}
    const tog=d.querySelector('[data-testid="docs-theme-toggle"]');
    if(tog)tog.addEventListener("click",(e)=>{{
      e.preventDefault();
      const darkNow=!(de.getAttribute("data-nv-appearance")||"dark").startsWith("light");
      applyMode(darkNow?"light":"dark");
    }});
    const onMq=()=>{{if(currentMode()==="system")applyMode("system");}};
    mqDark?.addEventListener?.("change",onMq);
    mqHc?.addEventListener?.("change",onMq);
    const islandId=hostEl?.getAttribute("{attr_island}");
    const suspBtn=d.querySelector('[data-testid="portal-suspend-btn"]');
    if(suspBtn&&islandId){{
      suspBtn.addEventListener("click",(e)=>{{
        e.preventDefault();
        const api=host().islandApi;
        const cur=api?.get(islandId);
        if(!cur)return;
        const next=!cur.suspended;
        const ok=next?api.suspend(islandId):api.resume(islandId);
        if(!ok)return;
        suspBtn.textContent=next?"Resume":"Suspend";
        suspBtn.setAttribute("aria-label",next?"Resume example island":"Suspend example island");
      }});
    }}
    const resetBtn=d.querySelector('[data-testid="portal-reset-btn"]');
    if(resetBtn&&islandId){{
      resetBtn.addEventListener("click",(e)=>{{
        e.preventDefault();
        host().islandApi?.reset(islandId);
      }});
    }}
    const searchBtn=d.getElementById("docs-search-trigger")||d.querySelector('[data-testid="docs-search-trigger"]');
    if(searchBtn)searchBtn.addEventListener("click",(e)=>{{
      e.preventDefault();
      location.assign("{search_href}");
    }});
  }}
  if(d.readyState==="loading")d.addEventListener("DOMContentLoaded",wire,{{once:true}});else wire();
}})();
</script>
{boot}"#,
        storage_key = storage_key,
        channel_theme = CHANNEL_ID_THEME,
        light_wire = light_wire,
        dark_wire = dark_wire,
        light_hc_wire = light_hc_wire,
        dark_hc_wire = dark_hc_wire,
        attr_island = island_attr::ISLAND,
        attr_src = island_attr::SRC,
        attr_app = island_attr::APP,
        attr_config = island_attr::CONFIG,
        search_href = search_href,
        boot = boot,
    )
}

pub(crate) fn hydration_bootstrap_script(
    base_path: &str,
    wasm_manifest: &AssetManifest,
    encoded_island_srcs: &str,
    demos_manifest_json: &str,
    include_api_index: bool,
    api_crate_shard: Option<&str>,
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
    let (mut api_fetch_stmt, api_arg) = if include_api_index {
        let api_index_url = resolve_asset_url(base_path, API_MANIFEST_FILE_NAME);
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
    let shard_arg = if include_api_index
        && let Some(crate_name) = api_crate_shard
    {
        let shard_url = resolve_asset_url(base_path, &api_crate_shard_path(crate_name));
        let escaped_shard = escape_inline_js_string(&shard_url);
        let _ = writeln!(
            api_fetch_stmt,
            "             const apiShard = fetch(\"{escaped_shard}\").then((r) => (r.ok ? r.arrayBuffer() : null)).then((b) => (b ? new Uint8Array(b) : undefined)).catch(() => undefined);"
        );
        ", await apiShard"
    } else {
        ""
    };
    // SSR rendered API links from `api-manifest.nv-api` (on `/docs/**`) plus the per-crate
    // `api/<crate>.nv-api` shard (on `/docs/api/<crate>/**`) and platform showcases from
    // `demos_manifest_json`: inline the demos manifest on `window.__NV_DEMOS_MANIFEST__` (zero
    // extra fetch) and hand `apiIndex` / `apiShard` only when this route requires them so Frame 0
    // adopts every node unchanged without fetching API data on custom non-docs routes.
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
             const controller = hydrate_docs_app(\"app\", \"{escaped_base}\", \"{escaped_srcs}\", {api_arg}, manifestJson{shard_arg});\n\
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
        let empty = hydration_bootstrap_script("", &manifest, "", "", false, None);
        assert!(empty.contains("<script>window.__NV_DEMOS_MANIFEST__={};</script>"));
        assert!(empty.contains("from \"/assets/nativeview_docs_site.a1b2c3d4e5f6.js\""));
        assert!(
            !empty.contains(API_MANIFEST_FILE_NAME),
            "custom route bootstrap must not fetch api-manifest.nv-api: {empty}"
        );
        assert!(empty.contains("hydrate_docs_app(\"app\", \"\", \"\", undefined, manifestJson)"));

        let tricky = r#"{"studio":[{"platform":"macos","dark":"/a/</script><!--b-->"}]}"#;
        let script =
            hydration_bootstrap_script("/nv", &manifest, "studio=/nv/assets/s.js", tricky, true, None);
        assert!(script.contains("from \"/nv/assets/nativeview_docs_site.a1b2c3d4e5f6.js\""));
        assert!(script.contains(&format!("fetch(\"/nv/{API_MANIFEST_FILE_NAME}\")")));
        assert!(!script.contains("apiShard"));
        assert!(script.contains("while (document.__nvHost?.nav?.app) await document.__nvHost.nav.app;"));
        assert!(script.contains("hydrate_docs_app(\"app\", \"/nv\", \"studio=/nv/assets/s.js\", await apiIndex, manifestJson)"));
        // Exactly two closing </script> tags (one for manifest script, one for module script).
        assert_eq!(script.matches("</script>").count(), 2, "script breakout detected: {script}");
        assert!(!script.contains("<!--"), "raw HTML comment leaked into script: {script}");

        // Per-crate API page fetches both `api-manifest.nv-api` and `api/<crate>.nv-api`.
        let shard_script = hydration_bootstrap_script(
            "/nv",
            &manifest,
            "",
            "{}",
            true,
            Some("nativeview-camera"),
        );
        assert!(shard_script.contains(&format!("fetch(\"/nv/{API_MANIFEST_FILE_NAME}\")")));
        assert!(shard_script.contains("fetch(\"/nv/api/nativeview-camera.nv-api\")"));
        assert!(shard_script.contains("hydrate_docs_app(\"app\", \"/nv\", \"\", await apiIndex, manifestJson, await apiShard)"));

        // Escapes `<` in `<script type="module">` string interpolations & normalizes base_path == "/".
        let breakout =
            hydration_bootstrap_script("/", &manifest, "x=</script><!--y-->", "{}", true, None);
        assert!(breakout.contains(&format!("fetch(\"/{API_MANIFEST_FILE_NAME}\")")));
        assert!(!breakout.contains(&format!("fetch(\"//{API_MANIFEST_FILE_NAME}\")")));
        assert!(breakout.contains("x=\\u003c/script\\u003e\\u003c!--y--\\u003e"));
        assert_eq!(breakout.matches("</script>").count(), 2, "module script breakout: {breakout}");
        assert!(!breakout.contains("<!--"), "HTML comment leaked into module script: {breakout}");
    }

    #[test]
    fn docs_head_preloads_emits_hashed_js_wasm_and_optional_api_index() {
        let manifest = sample_manifest();
        let without_api = docs_head_preloads("", &manifest, false, None);
        assert!(without_api.contains("<link rel=\"modulepreload\" href=\"/assets/nativeview_docs_site.a1b2c3d4e5f6.js\" integrity=\"sha384-jsHash\" crossorigin=\"anonymous\">"));
        assert!(without_api.contains("<link rel=\"preload\" href=\"/assets/nativeview_docs_site.112233445566.wasm\" as=\"fetch\" integrity=\"sha384-wasmHash\" crossorigin>"));
        assert!(!without_api.contains(API_MANIFEST_FILE_NAME));

        let with_api = docs_head_preloads("/nv", &manifest, true, None);
        assert!(with_api.contains("<link rel=\"modulepreload\" href=\"/nv/assets/nativeview_docs_site.a1b2c3d4e5f6.js\" integrity=\"sha384-jsHash\" crossorigin=\"anonymous\">"));
        assert!(with_api.contains("<link rel=\"preload\" href=\"/nv/assets/nativeview_docs_site.112233445566.wasm\" as=\"fetch\" integrity=\"sha384-wasmHash\" crossorigin>"));
        assert!(with_api.contains(&format!("<link rel=\"preload\" href=\"/nv/{API_MANIFEST_FILE_NAME}\" as=\"fetch\" crossorigin>")));
        assert!(!with_api.contains("/api/"));

        let with_shard = docs_head_preloads("/nv", &manifest, true, Some("nativeview-camera"));
        assert!(with_shard.contains(&format!("<link rel=\"preload\" href=\"/nv/{API_MANIFEST_FILE_NAME}\" as=\"fetch\" crossorigin>")));
        assert!(with_shard.contains("<link rel=\"preload\" href=\"/nv/api/nativeview-camera.nv-api\" as=\"fetch\" crossorigin>"));

        let root_slash = docs_head_preloads("/", &manifest, true, None);
        assert!(root_slash.contains(&format!("<link rel=\"preload\" href=\"/{API_MANIFEST_FILE_NAME}\" as=\"fetch\" crossorigin>")));
        assert!(!root_slash.contains(&format!("href=\"//{API_MANIFEST_FILE_NAME}\"")));
    }

    #[test]
    fn island_head_preloads_and_body_scripts_exclude_docs_site_wasm() {
        let head = island_head_preloads(
            "/nv",
            "examples/_islands/kitchen-sink/dist/nativeview_web_shell.abc123.js",
            Some("examples/_islands/kitchen-sink/dist/nativeview_web_shell.998877.wasm"),
        );
        assert!(
            head.contains("<link rel=\"modulepreload\" href=\"/nv/examples/_islands/kitchen-sink/dist/nativeview_web_shell.abc123.js\">"),
            "{head}"
        );
        assert!(
            head.contains("<link rel=\"preload\" href=\"/nv/examples/_islands/kitchen-sink/dist/nativeview_web_shell.998877.wasm\" as=\"fetch\" crossorigin>"),
            "{head}"
        );
        assert!(!head.contains("nativeview_docs_site"), "{head}");

        let body = island_example_body_scripts("/nv");
        assert!(body.contains("data-nv-island-chrome"), "{body}");
        assert!(body.contains("data-nv-island-boot"), "{body}");
        assert!(body.contains("location.assign(\"/nv/docs/?search=1\")"), "{body}");
        assert!(body.contains("portal-suspend-btn"), "{body}");
        assert!(body.contains("portal-reset-btn"), "{body}");
        assert!(body.contains("docs-theme-toggle"), "{body}");
        assert!(body.contains("docs-theme-mode-"), "{body}");
        assert!(!body.contains("hydrate_docs_app"), "{body}");
        assert!(!body.contains("nativeview_docs_site"), "{body}");
        assert_eq!(body.matches("</script>").count(), 2, "script breakout: {body}");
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
