//! Static HTML document chrome, hydration bootstrap script, and `sitemap.xml` formatting for
//! `nativeview-docs-site build`.

use std::fmt::Write as _;
use std::sync::Arc;

use nativeview_backend_web::{SsrDocumentOptions, WebBackend};
use nativeview_docs::{DocsSiteConfig, DocsViewport};
use nativeview_interop::CHANNEL_ID_THEME;
use nativeview_island::attr as island_attr;
use nativeview_mdx::{API_MANIFEST_FILE_NAME, ApiLanguage, CompiledSite, api_crate_shard_path};
use nativeview_system_env::{ColorScheme, ContrastLevel, ThemeSnapshot};
use nativeview_ui::{Polarity, Skin, TenantBrand, Theme};
use nativeview_web_delivery::boot_plan::{IslandAssetSpec, SpeculationPolicy, WebBootPlan};
use nativeview_web_delivery::manifest::{AssetManifest, resolve_asset_url};

/// Document layout chrome derived strictly from `nativeview_ui::Theme` docs tokens.
/// Appearance-varying colors (canvas, ink, focus ring, landing hero glow) live in
/// `nativeview_docs_site::ssr` keyed on `html[data-nv-appearance]` and OS media queries.
pub(crate) const INTER_WOFF2_ASSET: &str = "assets/fonts/inter-latin.woff2";
pub(crate) const JETBRAINS_MONO_WOFF2_ASSET: &str = "assets/fonts/jetbrains-mono-latin.woff2";

pub(crate) fn docs_head_chrome(base_path: &str) -> String {
    let code_font = Theme::preset(Polarity::Dark, Skin::Precision)
        .with_tenant(TenantBrand::DOCS)
        .typography
        .code
        .family
        .css();
    let inter_url = escape_xml(&resolve_asset_url(base_path, INTER_WOFF2_ASSET));
    let mono_url = escape_xml(&resolve_asset_url(base_path, JETBRAINS_MONO_WOFF2_ASSET));
    format!(
        concat!(
            "<link rel=\"preload\" href=\"{inter_url}\" as=\"font\" type=\"font/woff2\" crossorigin>",
            "<style data-nv-docs-chrome>",
            "@font-face{{font-family:\"Inter\";src:url(\"{inter_url}\") format(\"woff2\");font-weight:400 700;font-style:normal;font-display:swap;}}",
            "@font-face{{font-family:\"JetBrains Mono\";src:url(\"{mono_url}\") format(\"woff2\");font-weight:400 600;font-style:normal;font-display:swap;}}",
            "*,*::before,*::after{{box-sizing:border-box;}}",
            "h1,h2,h3,h4,h5,h6{{margin:0;font-size:inherit;font-weight:inherit;}}",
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
            "[data-testid=\"docs-inlines\"] a{{text-underline-offset:3px;}}",
            "[data-testid^=\"docs-code-\"][data-testid$=\"-link\"]{{text-decoration-style:dotted;text-decoration-thickness:1px;text-underline-offset:3px;}}",
            "[data-testid=\"landing-cta-row\"] a,[data-testid=\"hero-tab-live\"],[data-testid=\"hero-tab-code\"],[data-testid=\"landing-cli-copy\"],[data-testid^=\"examples-pg-tab-\"]{{white-space:nowrap;}}",
            "a,button,[role=\"button\"],[role=\"link\"],[role=\"tab\"]{{cursor:pointer;}}",
            "a{{color:inherit;text-decoration:none;}}",
            "code,pre{{font-family:{code_font};}}",
            "</style>"
        ),
        inter_url = inter_url,
        mono_url = mono_url,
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

/// Route-scoped binary payloads and split chunks preloaded in `<head>` and fetched in parallel
/// with `init()` before Frame 0 hydration so every route mounts with 0 hydration mismatches.
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct RoutePreloads<'a> {
    pub initial_chunks: &'a [&'a str],
    pub nav_manifest: Option<&'a str>,
    pub initial_page: Option<&'a str>,
    pub progress_data: Option<&'a str>,
    pub benchmarks_data: Option<&'a str>,
    pub has_api_index: bool,
    pub api_crate_shard: Option<&'a str>,
}

fn push_fetch_preload(out: &mut String, base_path: &str, rel_path: &str) {
    let url = resolve_asset_url(base_path, rel_path);
    if !out.is_empty() {
        out.push('\n');
    }
    let _ = write!(
        out,
        "<link rel=\"preload\" href=\"{}\" as=\"fetch\" crossorigin>",
        escape_xml(&url),
    );
}

pub(crate) fn docs_head_preloads(
    base_path: &str,
    wasm_manifest: &AssetManifest,
    preloads: &RoutePreloads<'_>,
) -> String {
    let mut out = if wasm_manifest.wasm.is_none() && wasm_manifest.js_fallback.is_some() {
        String::new()
    } else {
        WebBootPlan::from_manifest(wasm_manifest, base_path)
            .with_initial_chunks(preloads.initial_chunks)
            .with_speculation(SpeculationPolicy::Disabled)
            .head_html()
    };
    if let Some(nav) = preloads.nav_manifest {
        push_fetch_preload(&mut out, base_path, nav);
    }
    if let Some(page) = preloads.initial_page {
        push_fetch_preload(&mut out, base_path, page);
    }
    if let Some(prog) = preloads.progress_data {
        push_fetch_preload(&mut out, base_path, prog);
    }
    if let Some(bench) = preloads.benchmarks_data {
        push_fetch_preload(&mut out, base_path, bench);
    }
    if preloads.has_api_index {
        push_fetch_preload(&mut out, base_path, API_MANIFEST_FILE_NAME);
        if let Some(crate_name) = preloads.api_crate_shard {
            let shard_rel = api_crate_shard_path(crate_name, ApiLanguage::Rust);
            push_fetch_preload(&mut out, base_path, &shard_rel);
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
/// an island-hosted example page (`/examples/kitchen-sink/`, `/examples/studio/`), delegating to
/// [`WebBootPlan::islands_only`] so zero `docs_site.wasm` assets are preloaded.
pub(crate) fn island_head_preloads(
    base_path: &str,
    js_rel: &str,
    wasm_rel: Option<&str>,
) -> String {
    let mut island = IslandAssetSpec::new(js_rel);
    if let Some(wasm) = wasm_rel {
        island = island.with_wasm(wasm);
    }
    WebBootPlan::islands_only(base_path)
        .with_island(island)
        .with_speculation(SpeculationPolicy::Disabled)
        .head_html()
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
        r#"<script data-nv-example-chrome>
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
      const btn=d.querySelector('[data-testid="docs-theme-mode-option-'+m+'"]');
      if(btn)btn.setAttribute("aria-checked",m===mode?"true":"false");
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
      const btn=d.querySelector('[data-testid="docs-theme-mode-option-'+m+'"]');
      if(btn){{
        btn.setAttribute("aria-checked",m===currentMode()?"true":"false");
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
        suspBtn.setAttribute("aria-label",next?"Resume example":"Pause example");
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

fn push_opt_fetch(
    stmts: &mut String,
    var_name: &str,
    base_path: &str,
    rel_path: Option<&str>,
) -> String {
    let Some(rel) = rel_path else {
        return "undefined".to_owned();
    };
    let url = escape_inline_js_string(&resolve_asset_url(base_path, rel));
    let _ = writeln!(
        stmts,
        "             const {var_name} = fetch(\"{url}\").then((r) => (r.ok ? r.arrayBuffer() : null)).then((b) => (b ? new Uint8Array(b) : undefined)).catch(() => undefined);"
    );
    format!("await {var_name}")
}

pub(crate) fn hydration_bootstrap_script(
    base_path: &str,
    wasm_manifest: &AssetManifest,
    encoded_island_srcs: &str,
    encoded_data_srcs: &str,
    preloads: &RoutePreloads<'_>,
) -> String {
    let entry_url = wasm_manifest.entry_url(base_path);
    let escaped_entry = escape_inline_js_string(&entry_url);
    let escaped_base = escape_inline_js_string(base_path);
    let escaped_srcs = escape_inline_js_string(encoded_island_srcs);
    let escaped_data_srcs = escape_inline_js_string(encoded_data_srcs);
    let mut fetch_stmts = String::new();
    let nav_arg = push_opt_fetch(&mut fetch_stmts, "navManifest", base_path, preloads.nav_manifest);
    let page_arg = push_opt_fetch(&mut fetch_stmts, "initialPage", base_path, preloads.initial_page);
    let prog_arg = push_opt_fetch(&mut fetch_stmts, "progressData", base_path, preloads.progress_data);
    let bench_arg = push_opt_fetch(&mut fetch_stmts, "benchData", base_path, preloads.benchmarks_data);
    let api_rel = preloads.has_api_index.then_some(API_MANIFEST_FILE_NAME);
    let api_arg = push_opt_fetch(&mut fetch_stmts, "apiIndex", base_path, api_rel);
    let shard_rel = if preloads.has_api_index {
        preloads
            .api_crate_shard
            .map(|c| api_crate_shard_path(c, ApiLanguage::Rust))
    } else {
        None
    };
    let shard_arg = push_opt_fetch(&mut fetch_stmts, "apiShard", base_path, shard_rel.as_deref());
    let hydrate_args = format!(
        "\"app\", \"{escaped_base}\", \"{escaped_srcs}\", \"{escaped_data_srcs}\", {nav_arg}, {page_arg}, {prog_arg}, {bench_arg}, {api_arg}, {shard_arg}"
    );
    if let Some(fb) = &wasm_manifest.js_fallback {
        let shim_url = escape_inline_js_string(&resolve_asset_url(base_path, &fb.shim.path));
        let shim_sri = escape_inline_js_string(fb.shim.integrity.as_deref().unwrap_or(""));
        let app_url = escape_inline_js_string(&resolve_asset_url(base_path, &fb.app.path));
        let app_sri = escape_inline_js_string(fb.app.integrity.as_deref().unwrap_or(""));
        let load_engine = if wasm_manifest.wasm.is_some() {
            format!(
                "             let hydrate, engine;\n\
                 if (typeof WebAssembly === \"object\") {{\n\
                   const m = await import(\"{escaped_entry}\");\n\
                   await m.default();\n\
                   hydrate = m.hydrate_docs_app;\n\
                   engine = \"wasm\";\n\
                 }} else {{\n\
                   await loadScript(\"{shim_url}\", \"{shim_sri}\");\n\
                   await loadScript(\"{app_url}\", \"{app_sri}\");\n\
                   hydrate = globalThis.__rt.initWbg().hydrate_docs_app;\n\
                   engine = \"js\";\n\
                 }}\n"
            )
        } else {
            format!(
                "             await loadScript(\"{shim_url}\", \"{shim_sri}\");\n\
                 await loadScript(\"{app_url}\", \"{app_sri}\");\n\
                 const hydrate = globalThis.__rt.initWbg().hydrate_docs_app;\n\
                 const engine = \"js\";\n"
            )
        };
        return format!(
            "<script type=\"module\">\n\
             const loadScript = (src, sri) => new Promise((resolve, reject) => {{\n\
               const s = document.createElement(\"script\");\n\
               s.src = src;\n\
               if (sri) {{ s.integrity = sri; s.crossOrigin = \"anonymous\"; }}\n\
               s.onload = resolve;\n\
               s.onerror = reject;\n\
               document.head.appendChild(s);\n\
             }});\n\
             (async () => {{\n\
               try {{\n\
{fetch_stmts}\
{load_engine}\
                 while (document.__nvHost?.nav?.app) await document.__nvHost.nav.app;\n\
                 const controller = hydrate({hydrate_args});\n\
                 window.__NV_DOCS__ = controller;\n\
                 window.dispatchEvent(new CustomEvent(\"nv:docs-hydrated\", {{ detail: {{ engine, adopted: controller.adopted_nodes, mismatches: controller.mismatches, replayed_events: controller.replayed_events, reconciled_dirty_controls: controller.reconciled_dirty_controls }} }}));\n\
               }} catch (err) {{\n\
                 console.error(\"[nativeview-docs] hydration failed:\", err);\n\
                 window.__NV_DOCS_ERROR__ = String(err);\n\
               }}\n\
             }})();\n\
             </script>"
        );
    }

    format!(
        "<script type=\"module\">\n\
         import init, {{ hydrate_docs_app }} from \"{escaped_entry}\";\n\
         (async () => {{\n\
           try {{\n\
{fetch_stmts}\
             await init();\n\
             while (document.__nvHost?.nav?.app) await document.__nvHost.nav.app;\n\
             const controller = hydrate_docs_app({hydrate_args});\n\
             window.__NV_DOCS__ = controller;\n\
             window.dispatchEvent(new CustomEvent(\"nv:docs-hydrated\", {{ detail: {{ engine: \"wasm\", adopted: controller.adopted_nodes, mismatches: controller.mismatches, replayed_events: controller.replayed_events, reconciled_dirty_controls: controller.reconciled_dirty_controls }} }}));\n\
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
    base_path: &str,
    site_root: &str,
    build_head: impl Fn(&[&str]) -> String,
    body_scripts: Option<&str>,
) -> Result<String, String> {
    let (ssr_out, head, chunks) = nativeview_docs_site::ssr::render_docs_ssr_with_chunks(
        backend,
        site,
        None,
        "/",
        base_path,
        DocsViewport::desktop_default(),
    )?;
    let head_chrome = build_head(&chunks);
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
#[path = "document_tests.rs"]
mod tests;
