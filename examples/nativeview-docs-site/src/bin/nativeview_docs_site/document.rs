//! Static HTML document chrome, hydration bootstrap script, and `sitemap.xml` formatting for
//! `nativeview-docs-site build`.

use std::fmt::Write as _;
use std::sync::Arc;

use nativeview_backend_web::{ExternalSsrStylesheet, SsrDocumentOptions, WebBackend};
use nativeview_docs::{DocsSiteConfig, DocsViewport};
use nativeview_mdx::{API_MANIFEST_FILE_NAME, ApiLanguage, CompiledSite, api_crate_shard_path};
use nativeview_ui::{Polarity, Skin, TenantBrand, Theme};
use nativeview_web_delivery::boot_plan::{SpeculationPolicy, WebBootPlan};
use nativeview_web_delivery::manifest::{AssetManifest, resolve_asset_url};

/// Document layout chrome derived strictly from `nativeview_ui::Theme` docs tokens.
/// Appearance-varying colors (canvas, ink, focus ring, landing hero glow) live in
/// `nativeview_docs_site::ssr` keyed on `html[data-nv-appearance]` and OS media queries.
pub(crate) const INTER_WOFF2_ASSET: &str = "assets/fonts/inter-latin.woff2";
pub(crate) const JETBRAINS_MONO_WOFF2_ASSET: &str = "assets/fonts/jetbrains-mono-latin.woff2";

/// Static docs chrome + `@font-face` rules extracted into the shared content-hashed `.css`
/// asset during `nativeview-docs-site build`.
pub(crate) fn docs_chrome_css(base_path: &str) -> String {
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
            "@font-face{{font-family:\"Inter\";src:url(\"{inter_url}\") format(\"woff2\");font-weight:400 700;font-style:normal;font-display:swap;}}",
            "@font-face{{font-family:\"JetBrains Mono\";src:url(\"{mono_url}\") format(\"woff2\");font-weight:400 600;font-style:normal;font-display:swap;}}",
            // What holds for all elements of a kind is in the base layer. Outside of all layers, it would win over the style
            // that a view gives such an element, and links would look like the text around them.
            "@layer nv-base{{",
            ":where(a,button,[role=\"button\"],[role=\"link\"],[role=\"tab\"]):where(:not(:disabled,[aria-disabled=\"true\"])){{cursor:pointer;}}",
            ":where(code,pre){{font-family:{code_font};}}",
            "}}",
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
            "[data-testid=\"landing-page\"],[data-testid=\"examples-gallery-page\"],[data-testid=\"demos-catalog-page\"],[data-testid=\"demo-stage-page\"],[data-testid=\"progress-page\"],[data-testid=\"benchmarks-page\"],[data-testid=\"download-page\"]{{flex-shrink:0;}}",
            "[data-testid=\"docs-inlines\"] a{{text-underline-offset:3px;}}",
            "[data-testid^=\"docs-code-\"][data-testid$=\"-link\"]{{text-decoration-thickness:1px;text-underline-offset:3px;}}",
            "[data-testid=\"landing-cta-row\"] a,[data-testid=\"hero-tab-live\"],[data-testid=\"hero-tab-code\"],[data-testid=\"landing-cli-copy\"],[data-testid^=\"examples-pg-tab-\"]{{white-space:nowrap;}}"
        ),
        inter_url = inter_url,
        mono_url = mono_url,
        code_font = code_font,
    )
}

pub(crate) fn docs_head_chrome(base_path: &str) -> String {
    let inter_url = escape_xml(&resolve_asset_url(base_path, INTER_WOFF2_ASSET));
    format!(
        "<link rel=\"preload\" href=\"{inter_url}\" as=\"font\" type=\"font/woff2\" crossorigin>"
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

pub(crate) fn escape_inline_js_string(raw: &str) -> String {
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
    /// Pre-formatted JSON object mapping normalized route paths (`"/progress"`, …) to their split
    /// chunk IDs so a pre-hydration JS-SPA navigation (`replay_page.js`) loads the target route's
    /// split chunk before `hydrate_docs_app` runs.
    pub route_chunks_json: Option<&'a str>,
}

/// Formats a `</script>`-safe JSON object mapping normalized route paths to split chunk IDs.
pub(crate) fn format_route_chunks_json(routes: &[(&str, &[&str])]) -> String {
    let mut out = String::from("{");
    let mut first_route = true;
    for &(route, chunks) in routes {
        if chunks.is_empty() {
            continue;
        }
        if !first_route {
            out.push(',');
        }
        first_route = false;
        let norm = route.trim_end_matches('/');
        let norm = if norm.is_empty() { "/" } else { norm };
        let _ = write!(out, "\"{}\":[", escape_inline_js_string(norm));
        for (idx, chunk) in chunks.iter().enumerate() {
            if idx > 0 {
                out.push(',');
            }
            let _ = write!(out, "\"{}\"", escape_inline_js_string(chunk));
        }
        out.push(']');
    }
    out.push('}');
    out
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

fn push_meta_tag(out: &mut String, name: &str, content: &str) {
    if !out.is_empty() {
        out.push('\n');
    }
    let _ = write!(
        out,
        "<meta name=\"{name}\" content=\"{}\">",
        escape_xml(content),
    );
}

/// Emits declarative route-preload `<meta name="nv-*">` tags (`nv-page`, `nv-api`,
/// `nv-api-shard`) with normalized asset URLs so pre-hydration JS-SPA swaps (`replay_page.js`)
/// transfer target-route payload URLs into `<head>` in O(1) without cold-load fetches.
pub(crate) fn docs_route_preload_metas(
    base_path: &str,
    initial_page: Option<&str>,
    has_api_index: bool,
    api_crate_shard: Option<&str>,
) -> String {
    let mut out = String::new();
    if let Some(page) = initial_page {
        let url = resolve_asset_url(base_path, page);
        push_meta_tag(&mut out, "nv-page", &url);
    }
    if has_api_index {
        let api_url = resolve_asset_url(base_path, API_MANIFEST_FILE_NAME);
        push_meta_tag(&mut out, "nv-api", &api_url);
        if let Some(crate_name) = api_crate_shard {
            let shard_rel = api_crate_shard_path(crate_name, ApiLanguage::Rust);
            let shard_url = resolve_asset_url(base_path, &shard_rel);
            push_meta_tag(&mut out, "nv-api-shard", &shard_url);
        }
    }
    out
}

pub(crate) fn docs_head_preloads(
    base_path: &str,
    wasm_manifest: &AssetManifest,
    preloads: &RoutePreloads<'_>,
) -> String {
    let mut out = WebBootPlan::from_manifest(wasm_manifest, base_path)
        .with_initial_chunks(preloads.initial_chunks)
        .with_speculation(SpeculationPolicy::Disabled)
        .head_html();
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
    let route_metas = docs_route_preload_metas(
        base_path,
        preloads.initial_page,
        preloads.has_api_index,
        preloads.api_crate_shard,
    );
    if !route_metas.is_empty() {
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(&route_metas);
    }
    if let Some(font_style) = wasm_manifest.font_style_tag(base_path, None) {
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(&font_style);
    }
    out
}

fn push_opt_fetch(
    fetch_stmts: &mut String,
    resolve_stmts: &mut String,
    var_name: &str,
    base_path: &str,
    rel_path: Option<&str>,
) -> String {
    let Some(rel) = rel_path else {
        return "undefined".to_owned();
    };
    let url = escape_inline_js_string(&resolve_asset_url(base_path, rel));
    let _ = writeln!(
        fetch_stmts,
        "             const {var_name} = fetch(\"{url}\").then((r) => (r.ok ? r.arrayBuffer() : null)).then((b) => (b ? new Uint8Array(b) : undefined)).catch(() => undefined);"
    );
    let resolved = format!("_{var_name}");
    let _ = writeln!(resolve_stmts, "                 const {resolved} = await {var_name};");
    resolved
}

pub(crate) fn hydration_bootstrap_script(
    base_path: &str,
    wasm_manifest: &AssetManifest,
    encoded_data_srcs: &str,
    preloads: &RoutePreloads<'_>,
) -> String {
    let entry_url = wasm_manifest.entry_url(base_path);
    let escaped_entry = escape_inline_js_string(&entry_url);
    let escaped_base = escape_inline_js_string(base_path);
    let escaped_data_srcs = escape_inline_js_string(encoded_data_srcs);
    let mut fetch_stmts = String::new();
    let mut resolve_stmts = String::new();
    let nav_arg = push_opt_fetch(&mut fetch_stmts, &mut resolve_stmts, "navManifest", base_path, preloads.nav_manifest);
    let page_arg = push_opt_fetch(&mut fetch_stmts, &mut resolve_stmts, "initialPage", base_path, preloads.initial_page);
    let prog_arg = push_opt_fetch(&mut fetch_stmts, &mut resolve_stmts, "progressData", base_path, preloads.progress_data);
    let bench_arg = push_opt_fetch(&mut fetch_stmts, &mut resolve_stmts, "benchData", base_path, preloads.benchmarks_data);
    let api_rel = preloads.has_api_index.then_some(API_MANIFEST_FILE_NAME);
    let api_arg = push_opt_fetch(&mut fetch_stmts, &mut resolve_stmts, "apiIndex", base_path, api_rel);
    let shard_rel = if preloads.has_api_index {
        preloads
            .api_crate_shard
            .map(|c| api_crate_shard_path(c, ApiLanguage::Rust))
    } else {
        None
    };
    let shard_arg = push_opt_fetch(&mut fetch_stmts, &mut resolve_stmts, "apiShard", base_path, shard_rel.as_deref());
    let route_map_json = preloads
        .route_chunks_json
        .filter(|json| !json.is_empty())
        .unwrap_or("{}");
    let needs_post_nav_sync = route_map_json != "{}"
        || !encoded_data_srcs.is_empty()
        || preloads.nav_manifest.is_some()
        || preloads.initial_page.is_some()
        || preloads.has_api_index;
    let (nav_wait_stmt, hydrate_page_arg, hydrate_prog_arg, hydrate_bench_arg, hydrate_api_arg, hydrate_shard_arg) = if needs_post_nav_sync {
        let norm_base = escape_inline_js_string(&nativeview_docs::normalize_base_path(base_path));
        let initial_page_url = preloads
            .initial_page
            .map(|p| escape_inline_js_string(&resolve_asset_url(base_path, p)))
            .unwrap_or_default();
        let initial_api_url = api_rel
            .map(|p| escape_inline_js_string(&resolve_asset_url(base_path, p)))
            .unwrap_or_default();
        let initial_shard_url = shard_rel
            .as_deref()
            .map(|p| escape_inline_js_string(&resolve_asset_url(base_path, p)))
            .unwrap_or_default();
        let mut seed_cache = String::new();
        if !initial_page_url.is_empty() {
            let _ = writeln!(seed_cache, "                 if ({page_arg}) _binCache.set(\"{initial_page_url}\", {page_arg});");
        }
        if !initial_api_url.is_empty() {
            let _ = writeln!(seed_cache, "                 if ({api_arg}) _binCache.set(\"{initial_api_url}\", {api_arg});");
        }
        if !initial_shard_url.is_empty() {
            let _ = writeln!(seed_cache, "                 if ({shard_arg}) _binCache.set(\"{initial_shard_url}\", {shard_arg});");
        }
        let stmt = format!(
            "{resolve_stmts}\
                 const _nb = \"{norm_base}\";\n\
                 const _normPath = () => (_nb && (location.pathname === _nb || location.pathname.startsWith(_nb + \"/\")) ? location.pathname.slice(_nb.length) : location.pathname).replace(/\\/+$/, \"\") || \"/\";\n\
                 const _rm = {route_map_json};\n\
                 const _ds = new Map(\"{escaped_data_srcs}\".split(\";\").filter(Boolean).map((p) => {{ const i = p.indexOf(\"=\"); return i > 0 ? [p.slice(0, i), p.slice(i + 1)] : [\"\", \"\"]; }}));\n\
                 const _meta = (n) => document.head.querySelector(`meta[name=\"${{n}}\"]`)?.getAttribute(\"content\") || \"\";\n\
                 const _binCache = new Map();\n\
{seed_cache}\
                 const _fetchUrl = (u) => {{ if (!u) return Promise.resolve(undefined); if (_binCache.has(u)) return Promise.resolve(_binCache.get(u)); return fetch(u).then((r) => (r.ok ? r.arrayBuffer() : null)).then((b) => {{ const v = b ? new Uint8Array(b) : undefined; if (v) _binCache.set(u, v); return v; }}).catch(() => undefined); }};\n\
                 const _fetchBin = (rel) => rel ? _fetchUrl((_nb ? _nb + \"/\" : \"/\") + rel.replace(/^\\/+/, \"\")) : Promise.resolve(undefined);\n\
                 const _hasChunk = (id) => {{ const bs = document.__nvHost?._bundles; if (bs instanceof Map) {{ for (const b of bs.values()) if (b.hasChunk?.(id)) return true; return false; }} return typeof document.__nvHost?.loadChunk === \"function\"; }};\n\
                 const _chunksFor = (np) => {{ const out = [], seen = new Set(), add = (l) => {{ if (Array.isArray(l)) for (const id of l) if (typeof id === \"string\" && id && !seen.has(id)) {{ seen.add(id); out.push(id); }} }}; add(document.__nvHost?._initialChunks); if (Object.hasOwn(_rm, np)) add(_rm[np]); return out; }};\n\
                 let _page = {page_arg}, _prog = {prog_arg}, _bench = {bench_arg}, _api = {api_arg}, _shard = {shard_arg};\n\
                 let _pageUrl = \"{initial_page_url}\", _apiUrl = \"{initial_api_url}\", _shardUrl = \"{initial_shard_url}\";\n\
                 for (;;) {{\n\
                   while (document.__nvHost?.nav?.app) await document.__nvHost.nav.app;\n\
                   const _np = _normPath(), _rc = _chunksFor(_np), _ck = _rc.join(\",\");\n\
                   const _pu = _meta(\"nv-page\"), _au = _meta(\"nv-api\"), _su = _meta(\"nv-api-shard\");\n\
                   const _tasks = [];\n\
                   for (const id of _rc) if (_hasChunk(id) && !document.__nvHost?.isChunkLoaded?.(id)) _tasks.push(document.__nvHost.loadChunk(id));\n\
                   if (_pu !== _pageUrl) {{ if (_pu) _tasks.push(_fetchUrl(_pu).then((b) => {{ _page = b; _pageUrl = _pu; }})); else {{ _page = undefined; _pageUrl = \"\"; }} }}\n\
                   if (_au !== _apiUrl) {{ if (_au) _tasks.push(_fetchUrl(_au).then((b) => {{ _api = b; _apiUrl = _au; }})); else {{ _api = undefined; _apiUrl = \"\"; }} }}\n\
                   if (_su !== _shardUrl) {{ if (_su) _tasks.push(_fetchUrl(_su).then((b) => {{ _shard = b; _shardUrl = _su; }})); else {{ _shard = undefined; _shardUrl = \"\"; }} }}\n\
                   if (!_prog && (_np === \"/progress\" || _np === \"/\")) _tasks.push(_fetchBin(_ds.get(\"progress\")).then((b) => {{ _prog = b; }}));\n\
                   if (!_bench && (_np === \"/benchmarks\" || _np === \"/\")) _tasks.push(_fetchBin(_ds.get(\"benchmarks\")).then((b) => {{ _bench = b; }}));\n\
                   if (_tasks.length) await Promise.all(_tasks);\n\
                   if (!document.__nvHost?.nav?.app && _normPath() === _np && _meta(\"nv-page\") === _pu && _meta(\"nv-api\") === _au && _meta(\"nv-api-shard\") === _su && _chunksFor(_np).join(\",\") === _ck) break;\n\
                 }}\n"
        );
        (stmt, "_page".to_owned(), "_prog".to_owned(), "_bench".to_owned(), "_api".to_owned(), "_shard".to_owned())
    } else {
        (
            format!(
                "{resolve_stmts}\
                 while (document.__nvHost?.nav?.app) await document.__nvHost.nav.app;\n"
            ),
            page_arg,
            prog_arg,
            bench_arg,
            api_arg,
            shard_arg,
        )
    };
    let hydrate_args = format!(
        "\"app\", \"{escaped_base}\", \"{escaped_data_srcs}\", {nav_arg}, {hydrate_page_arg}, {hydrate_prog_arg}, {hydrate_bench_arg}, {hydrate_api_arg}, {hydrate_shard_arg}"
    );
    if wasm_manifest.js_fallback.is_some() {
        return format!(
            "<script type=\"module\">\n\
             import init from \"{escaped_entry}\";\n\
             (async () => {{\n\
               try {{\n\
{fetch_stmts}\
                 const mod = await init();\n\
{nav_wait_stmt}\
                 const controller = mod.hydrate_docs_app({hydrate_args});\n\
                 window.__NV_DOCS__ = controller;\n\
                 window.dispatchEvent(new CustomEvent(\"nv:docs-hydrated\", {{ detail: {{ engine: globalThis.__nvWebEngine || \"wasm\", adopted: controller.adopted_nodes, mismatches: controller.mismatches, replayed_events: controller.replayed_events, reconciled_dirty_controls: controller.reconciled_dirty_controls }} }}));\n\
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
           if (typeof WebAssembly !== \"object\") return;\n\
           try {{\n\
{fetch_stmts}\
             await init();\n\
{nav_wait_stmt}\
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
    external_ssr_css: Option<&ExternalSsrStylesheet>,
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
            external_ssr_css: external_ssr_css.cloned(),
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
