//! `nativeview-docs-site build` — emits static Semantic HTML5 + Option 5 CSS pages for every route,
//! binary `search.nv-idx`, `sitemap.xml`, `.nojekyll`, `404.html`, and optional `wasm32`
//! progressive hydration bundle.

use std::env;
use std::ffi::OsStr;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::wasm_bundle::BUNDLE_STEM;

#[cfg(feature = "island-frame0")]
use nativeview_abi::{EventBatchBuf, FrameId, ROOT_NODE_ID, SurfaceId, TimestampUs};
#[cfg(feature = "island-frame0")]
use nativeview_backend_web::{ReplayScope, WebBackend, pre_hydration_replay_script_tag};
use nativeview_backend_web::SsrDocumentOptions;
use nativeview_docs::DocsViewport;
#[cfg(feature = "island-frame0")]
use nativeview_engine::{NvApp, StoreBackend, Viewport};
use nativeview_island_web::IslandFrame0;
use nativeview_mdx::{API_INDEX_FILE_NAME, ApiIndex, CompiledSite, SEARCH_INDEX_FILE_NAME};
use nativeview_ui::{AppBrand, Polarity, Theme};

use crate::api_pages::{
    api_pages_up_to_date, collect_api_ssr_routes, emit_api_routes_parallel,
    load_optional_api_index,
};
use crate::check::validate_content_dir;
use crate::examples::{ExamplesStageSummary, stage_example_apps};
use crate::readme_svgs::emit_readme_svgs;
use crate::wasm_bundle::build_wasm_hydration_bundle;

/// Build configuration for `nativeview-docs-site build`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BuildOptions {
    pub content: PathBuf,
    pub out: PathBuf,
    pub base_path: String,
    pub site_url: String,
    pub skip_wasm: bool,
    pub web_shell_dist: Option<PathBuf>,
    pub with_examples: bool,
    pub target_dir: Option<PathBuf>,
    pub api_index: Option<PathBuf>,
}

/// Metrics returned after a successful static + optional WASM build.
#[derive(Debug, Clone)]
pub(crate) struct BuildSummary {
    pub pages_emitted: usize,
    pub total_html_bytes: usize,
    pub total_css_bytes: usize,
    pub search_index_bytes: usize,
    pub wasm_raw_bytes: Option<usize>,
    pub wasm_gzip_bytes: Option<usize>,
    pub examples: ExamplesStageSummary,
}

/// Document layout chrome derived strictly from `nativeview_ui::Theme` docs tokens.
/// Appearance-varying colors (canvas, ink, focus ring, landing hero glow) live in
/// `nativeview_docs_site::ssr` keyed on `html[data-nv-appearance]` and OS media queries.
fn docs_head_chrome() -> String {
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
            "[data-testid=\"landing-page\"],[data-testid=\"examples-gallery-page\"],[data-testid=\"progress-page\"],[data-testid=\"benchmarks-page\"]{{flex-shrink:0;}}",
            "[data-testid=\"landing-hero-h1\"] span,[data-testid=\"examples-hero-h1\"] span{{letter-spacing:-0.03em;line-height:1.1;}}",
            "[data-testid=\"docs-inlines\"] a{{text-underline-offset:3px;}}",
            "[data-testid=\"docs-api-sig-link\"] span{{text-decoration-style:dotted;text-underline-offset:3px;}}",
            "[data-testid=\"docs-api-sig-link\"]:hover span,[data-testid=\"docs-api-sig-std-link\"]:hover span{{text-decoration:underline;text-decoration-style:solid;text-underline-offset:3px;}}",
            "[data-testid=\"landing-cta-row\"] a,[data-testid=\"hero-tab-live\"],[data-testid=\"hero-tab-code\"],[data-testid=\"hero-tab-ir\"],[data-testid=\"landing-cli-copy\"],[data-testid^=\"examples-pg-tab-\"],[data-testid^=\"hero-host-\"]{{white-space:nowrap;}}",
            "a,button,[role=\"button\"],[role=\"link\"],[role=\"tab\"]{{cursor:pointer;}}",
            "a{{color:inherit;text-decoration:none;}}",
            "code,pre{{font-family:{code_font};}}",
            "</style>"
        ),
        code_font = code_font,
    )
}

/// Execute the full static documentation site build pipeline.
pub(crate) fn run_build(opts: &BuildOptions) -> Result<BuildSummary, String> {
    let report = validate_content_dir(&opts.content)?;
    if !report.diagnostics.is_empty() {
        for diag in &report.diagnostics {
            eprintln!("  [error] {diag}");
        }
        return Err(format!(
            "docs build aborted: {} validation error(s)",
            report.diagnostics.len()
        ));
    }

    let base_path = nativeview_docs::normalize_base_path(&opts.base_path);
    let site_url = opts.site_url.trim().trim_end_matches('/').to_string();
    let repo_root = find_workspace_root();
    let target_dir = resolve_target_dir(&repo_root, opts.target_dir.as_deref());
    let head_chrome = docs_head_chrome();

    fs::create_dir_all(&opts.out)
        .map_err(|e| format!("failed to create output dir {}: {e}", opts.out.display()))?;

    // 0. Stage lazy-loaded content-hashed WASM island bundles FIRST so SSR pages and the browser
    // hydration bootstrap share the exact hashed module URLs.
    let examples = stage_example_apps(
        &repo_root,
        &target_dir,
        &opts.out,
        opts.web_shell_dist.as_deref(),
        opts.with_examples,
        opts.skip_wasm,
    )?;
    nativeview_docs_site::set_island_module_srcs(examples.island_srcs.clone());
    let encoded_island_srcs = nativeview_docs_site::encode_island_srcs(&examples.island_srcs);

    let (wasm_raw_bytes, wasm_gzip_bytes) = if opts.skip_wasm {
        (None, None)
    } else {
        let (raw, gz) = build_wasm_hydration_bundle(&repo_root, &target_dir, &opts.out)?;
        (Some(raw), gz)
    };

    let site = Arc::new(report.site);
    let site_cfg = nativeview_docs_site::nv_docs_site_config(&base_path);
    let has_wasm = !opts.skip_wasm;
    let island_frame0 = build_island_frame0(has_wasm);

    // 1. Emit binary full-text search index + optional cached API reference index (`api.nv-api`).
    let search_bytes = site
        .search_index
        .encode()
        .map_err(|e| format!("failed to encode {SEARCH_INDEX_FILE_NAME}: {e}"))?;
    fs::write(opts.out.join(SEARCH_INDEX_FILE_NAME), &search_bytes)
        .map_err(|e| format!("failed to write {SEARCH_INDEX_FILE_NAME}: {e}"))?;

    let api_index = load_optional_api_index(&target_dir, opts.api_index.as_deref())?;
    let api_ref = api_index.as_ref().map(|(idx, _)| idx);
    let api_routes = collect_api_ssr_routes(api_ref.map(Arc::as_ref), &site_cfg);
    let api_cached = api_index
        .as_ref()
        .is_some_and(|(_, raw)| api_pages_up_to_date(&opts.out, raw, &api_routes, has_wasm));
    if let Some((ref idx, ref raw_bytes)) = api_index {
        if !api_cached {
            fs::write(opts.out.join(API_INDEX_FILE_NAME), raw_bytes)
                .map_err(|e| format!("failed to write {API_INDEX_FILE_NAME}: {e}"))?;
        }
        println!(
            "  API: {API_INDEX_FILE_NAME} ({} crates, {} items, {:.1} KiB{})",
            idx.crates.len(),
            idx.items.len(),
            raw_bytes.len() as f64 / 1024.0,
            if api_cached { ", cached" } else { "" }
        );
    }

    // 2. Emit .nojekyll for GitHub Pages.
    fs::write(opts.out.join(".nojekyll"), b"")
        .map_err(|e| format!("failed to write .nojekyll: {e}"))?;

    // 3. Emit sitemap.xml (Landing, Examples Gallery, Live WASM Examples, /docs/**, and /docs/api/**).
    let sitemap = build_sitemap_xml(&site, api_ref.map(Arc::as_ref), &site_cfg, &site_url);
    fs::write(opts.out.join("sitemap.xml"), &sitemap)
        .map_err(|e| format!("failed to write sitemap.xml: {e}"))?;

    // 4. Emit static semantic HTML5 + Option 5 CSS pages.
    let mut total_html_bytes = 0usize;
    let mut total_css_bytes = 0usize;
    let mut pages_emitted = 0usize;
    let body_scripts = has_wasm.then(|| hydration_bootstrap_script(&base_path, &encoded_island_srcs));

    for meta in nativeview_docs_site::CUSTOM_ROUTES {
        let (html_len, css_len) = emit_ssr_page(
            &site,
            api_ref,
            &opts.out,
            meta.route,
            &base_path,
            &site_url,
            meta.title,
            Some(meta.description),
            &head_chrome,
            body_scripts.as_deref(),
            Some(Arc::clone(&island_frame0)),
        )?;
        total_html_bytes += html_len;
        total_css_bytes += css_len;
        pages_emitted += 1;
    }

    for page in &site.pages {
        let public_route = site_cfg.docs_route_for_content(&page.route);
        let page_title = format!("{} — Native View Engine", page.title);
        let desc = (!page.description.is_empty()).then_some(page.description.as_str());
        let (html_len, css_len) = emit_ssr_page(
            &site,
            api_ref,
            &opts.out,
            public_route.as_str(),
            &base_path,
            &site_url,
            &page_title,
            desc,
            &head_chrome,
            body_scripts.as_deref(),
            None,
        )?;
        total_html_bytes += html_len;
        total_css_bytes += css_len;
        pages_emitted += 1;
    }

    if !api_cached {
        let (api_count, api_html, api_css) =
            emit_api_routes_parallel(&api_routes, |public_route, title, desc| {
                emit_ssr_page(
                    &site,
                    api_ref,
                    &opts.out,
                    public_route,
                    &base_path,
                    &site_url,
                    title,
                    desc,
                    &head_chrome,
                    body_scripts.as_deref(),
                    None,
                )
            })?;
        total_html_bytes += api_html;
        total_css_bytes += api_css;
        pages_emitted += api_count;
    }

    // 5. Emit 404.html fallback (hydrates client-side for GitHub Pages SPA routes).
    let not_found_html =
        render_404_page(&site, &base_path, &site_url, &head_chrome, body_scripts.as_deref())?;
    fs::write(opts.out.join("404.html"), &not_found_html)
        .map_err(|e| format!("failed to write 404.html: {e}"))?;

    // 6. Stage full history JSONL files into `<out>/data/` for lazy full-history access.
    stage_history_data(&repo_root, &opts.out)?;

    // 7. Emit Option 1A Dark/Light GitHub Pages README SVGs into `<out>/assets/` and branded
    // documentation visuals into `<out>/assets/docs/`.
    let svgs = emit_readme_svgs(&opts.out)?;
    for (name, bytes) in &svgs {
        println!("  SVG: assets/{name} ({:.1} KiB)", *bytes as f64 / 1024.0);
    }
    let doc_svgs = crate::crate_svgs::emit_docs_svgs(&opts.out)?;
    for (name, bytes) in &doc_svgs {
        println!("  SVG: assets/{name} ({:.1} KiB)", *bytes as f64 / 1024.0);
    }
    let bento_pngs = crate::bento_export::emit_bento_pngs(&opts.out, None)?;
    for (name, bytes) in &bento_pngs {
        println!("  PNG: assets/{name} ({:.1} KiB)", *bytes as f64 / 1024.0);
    }

    let summary = BuildSummary {
        pages_emitted,
        total_html_bytes,
        total_css_bytes,
        search_index_bytes: search_bytes.len(),
        wasm_raw_bytes,
        wasm_gzip_bytes,
        examples,
    };

    print_build_summary(&opts.out, &summary);
    Ok(summary)
}

#[cfg(feature = "island-frame0")]
fn build_island_frame0(enable_replay: bool) -> IslandFrame0 {
    Arc::new(move |app: &str, instance: &str| {
        let vp = Viewport {
            width: 1280.0,
            height: 800.0,
            scale_factor: 1.0,
        };
        let mut backend = WebBackend::new().with_id_scope(instance);
        let ssr = match app {
            "studio" => {
                let services = Arc::new(nativeview_studio_workspace_app::StudioHostServices::new());
                let mut module = nativeview_studio_workspace_app::StudioWorkspaceModule::with_services(
                    SurfaceId::ROOT,
                    services,
                );
                let mut layout_ev = EventBatchBuf::with_capacity(1, 0);
                layout_ev.push_layout(nativeview_abi::LayoutEventInput { surface: SurfaceId::ROOT, node: ROOT_NODE_ID, timestamp: TimestampUs::ZERO, x: 0.0, y: 0.0, width: vp.width, height: vp.height });
                let _ = module.dispatch_events(layout_ev.as_validated());
                nativeview_studio_workspace_app::register_web_systems(backend.table_registry_mut());
                backend.set_viewport(SurfaceId::ROOT, vp);
                module.commit_to_timed(FrameId(1), &mut backend).ok()?;
                backend.render_ssr(module.surface().store())
            }
            "kitchen-sink" => {
                let mut module =
                    nativeview_example_kitchen_sink_app::KitchenSinkModule::create(SurfaceId::ROOT);
                nativeview_example_kitchen_sink_app::register_web_systems(backend.table_registry_mut());
                backend.set_viewport(SurfaceId::ROOT, vp);
                module.commit_to_timed(FrameId(1), &mut backend).ok()?;
                backend.render_ssr(module.surface().store())
            }
            _ => return None,
        };
        let mut out = String::with_capacity(ssr.style_css.len() + ssr.html.len() + 512);
        out.push_str(&ssr.style_tag(None));
        out.push_str(&ssr.html);
        if enable_replay {
            out.push_str(&pre_hydration_replay_script_tag(
                instance,
                ReplayScope::Island,
            ));
        }
        Some(out)
    })
}

#[cfg(not(feature = "island-frame0"))]
fn build_island_frame0(_enable_replay: bool) -> IslandFrame0 {
    Arc::new(|_app: &str, _instance: &str| None)
}

#[allow(clippy::too_many_arguments)]
fn emit_ssr_page(
    site: &Arc<CompiledSite>,
    api_index: Option<&Arc<ApiIndex>>,
    out_dir: &Path,
    public_route: &str,
    base_path: &str,
    site_url: &str,
    title: &str,
    description: Option<&str>,
    head_chrome: &str,
    body_scripts: Option<&str>,
    island_frame0: Option<IslandFrame0>,
) -> Result<(usize, usize), String> {
    let ssr = nativeview_docs_site::render_docs_ssr_with_api(
        site,
        api_index,
        public_route,
        base_path,
        DocsViewport::desktop_default(),
        island_frame0,
    )?;
    let ssr_preview = ssr.output();
    let css_bytes = ssr_preview.base_css.len() + ssr_preview.style_css.len() + ssr.head.len();

    let canonical = canonical_url_for(site_url, public_route);
    let og_image = module_bento_og_url(site_url, base_path, public_route);
    let doc_html = ssr.backend.render_ssr_document(
        ssr.surface.store(),
        &SsrDocumentOptions {
            title: title.to_string(),
            description: description.map(str::to_string),
            canonical_url: Some(canonical),
            og_image,
            lang: Some("en".to_string()),
            head_extra: Some(format!("{}{head_chrome}", ssr.head)),
            body_scripts: body_scripts.map(str::to_string),
            enable_event_replay: body_scripts.is_some(),
            style_nonce: None,
        },
    );

    let out_file = route_output_path(out_dir, public_route);
    if let Some(parent) = out_file.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create {}: {e}", parent.display()))?;
    }
    fs::write(&out_file, &doc_html)
        .map_err(|e| format!("failed to write {}: {e}", out_file.display()))?;
    Ok((doc_html.len(), css_bytes))
}

fn module_bento_og_url(site_url: &str, base_path: &str, public_route: &str) -> Option<String> {
    let trimmed = public_route.trim_end_matches('/');
    let rest = trimmed.strip_prefix("/docs/modules/")?;
    let slug = rest.split('/').next()?;
    let spec = nativeview_docs_site::bento::find_module_bento(slug)?;
    Some(format!(
        "{site_url}{base_path}/assets/docs/bento/{}-og.png",
        spec.id
    ))
}

fn print_build_summary(out: &Path, s: &BuildSummary) {
    println!(
        "✓ docs build complete -> {} ({} pages | examples: studio={}, kitchen-sink={})",
        out.display(),
        s.pages_emitted,
        s.examples.studio_mode,
        s.examples.kitchen_sink_mode,
    );
    println!(
        "  HTML: {:.1} KiB | CSS (inlined across pages): {:.1} KiB | {SEARCH_INDEX_FILE_NAME}: {:.1} KiB",
        s.total_html_bytes as f64 / 1024.0,
        s.total_css_bytes as f64 / 1024.0,
        s.search_index_bytes as f64 / 1024.0
    );
    if let Some(raw) = s.wasm_raw_bytes {
        match s.wasm_gzip_bytes {
            Some(gz) => println!(
                "  WASM: {} bytes ({:.1} KiB raw, {:.1} KiB gzip)",
                raw,
                raw as f64 / 1024.0,
                gz as f64 / 1024.0
            ),
            None => println!("  WASM: {} bytes ({:.1} KiB raw)", raw, raw as f64 / 1024.0),
        }
    }
}

fn route_output_path(out_dir: &Path, route: &str) -> PathBuf {
    let trimmed = route.trim().trim_matches('/');
    if trimmed.is_empty() {
        out_dir.join("index.html")
    } else {
        out_dir.join(trimmed).join("index.html")
    }
}

fn canonical_url_for(site_url: &str, route: &str) -> String {
    let trimmed = route.trim().trim_matches('/');
    if trimmed.is_empty() {
        format!("{site_url}/")
    } else {
        format!("{site_url}/{trimmed}/")
    }
}

fn stage_history_data(repo_root: &Path, out_dir: &Path) -> Result<(), String> {
    let data_dir = out_dir.join("data");
    fs::create_dir_all(&data_dir)
        .map_err(|e| format!("failed to create {}: {e}", data_dir.display()))?;
    for (src_rel, dst_name) in [
        ("docs/progress-history.jsonl", "progress-history.jsonl"),
        ("benchmarks/history.jsonl", "bench-history.jsonl"),
    ] {
        let src = repo_root.join(src_rel);
        if src.is_file() {
            let dst = data_dir.join(dst_name);
            fs::copy(&src, &dst).map_err(|e| {
                format!("failed to copy {} -> {}: {e}", src.display(), dst.display())
            })?;
        }
    }
    Ok(())
}

fn build_sitemap_xml(
    site: &CompiledSite,
    api_index: Option<&ApiIndex>,
    site_cfg: &nativeview_docs::DocsSiteConfig,
    site_url: &str,
) -> String {
    let api_routes = collect_api_ssr_routes(api_index, site_cfg);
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
    for (public_route, _, _) in &api_routes {
        let loc = canonical_url_for(site_url, public_route);
        let _ = writeln!(xml, "  <url><loc>{}</loc></url>", escape_xml(&loc));
    }
    xml.push_str("</urlset>\n");
    xml
}

fn escape_xml(raw: &str) -> String {
    raw.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

fn hydration_bootstrap_script(base_path: &str, encoded_island_srcs: &str) -> String {
    let assets_prefix = if base_path.is_empty() {
        "/assets".to_string()
    } else {
        format!("{base_path}/assets")
    };
    let escaped_base = base_path.replace('\\', "\\\\").replace('"', "\\\"");
    let escaped_srcs = encoded_island_srcs.replace('\\', "\\\\").replace('"', "\\\"");
    format!(
        "<script type=\"module\">\n\
         import init, {{ hydrate_docs_app }} from \"{assets_prefix}/{BUNDLE_STEM}.js\";\n\
         (async () => {{\n\
           try {{\n\
             await init();\n\
             const controller = hydrate_docs_app(\"app\", \"{escaped_base}\", \"{escaped_srcs}\");\n\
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

fn render_404_page(
    site: &Arc<CompiledSite>,
    base_path: &str,
    site_url: &str,
    head_chrome: &str,
    body_scripts: Option<&str>,
) -> Result<String, String> {
    let ssr = nativeview_docs_site::render_docs_ssr(site, "/", base_path, DocsViewport::desktop_default())?;
    Ok(ssr.backend.render_ssr_document(
        ssr.surface.store(),
        &SsrDocumentOptions {
            title: "Native View Engine — Documentation".to_string(),
            description: Some("Native View Engine documentation".to_string()),
            canonical_url: Some(format!("{site_url}/")),
            og_image: None,
            lang: Some("en".to_string()),
            head_extra: Some(format!("{}{head_chrome}", ssr.head)),
            body_scripts: body_scripts.map(str::to_string),
            enable_event_replay: body_scripts.is_some(),
            style_nonce: None,
        },
    ))
}

fn find_workspace_root() -> PathBuf {
    if let Ok(mut cur) = env::current_dir() {
        loop {
            let candidate = cur.join("Cargo.toml");
            if candidate.is_file()
                && fs::read_to_string(&candidate)
                    .map(|s| s.contains("[workspace]"))
                    .unwrap_or(false)
            {
                return cur;
            }
            if !cur.pop() {
                break;
            }
        }
    }
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
}

fn resolve_target_dir_with_env(
    repo_root: &Path,
    cwd: &Path,
    explicit: Option<&Path>,
    env_target_dir: Option<&OsStr>,
) -> PathBuf {
    if let Some(dir) = explicit {
        return if dir.is_absolute() {
            dir.to_path_buf()
        } else {
            cwd.join(dir)
        };
    }
    if let Some(raw) = env_target_dir {
        if let Some(trimmed) = raw.to_str().map(str::trim) {
            if !trimmed.is_empty() {
                let p = PathBuf::from(trimmed);
                return if p.is_absolute() { p } else { cwd.join(p) };
            }
        } else if !raw.is_empty() {
            let p = PathBuf::from(raw);
            return if p.is_absolute() { p } else { cwd.join(p) };
        }
    }
    repo_root.join("target")
}

fn resolve_target_dir(repo_root: &Path, explicit: Option<&Path>) -> PathBuf {
    let cwd = env::current_dir().unwrap_or_else(|_| repo_root.to_path_buf());
    let env_target = env::var_os("CARGO_TARGET_DIR");
    resolve_target_dir_with_env(repo_root, &cwd, explicit, env_target.as_deref())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_target_dir_resolves_relative_cargo_target_dir_against_cwd() {
        let root = Path::new("/repo");
        let cwd = Path::new("/work/sub");
        assert_eq!(
            resolve_target_dir_with_env(root, cwd, None, None),
            PathBuf::from("/repo/target")
        );
        assert_eq!(
            resolve_target_dir_with_env(root, cwd, None, Some(OsStr::new("rel-target"))),
            PathBuf::from("/work/sub/rel-target")
        );
        assert_eq!(
            resolve_target_dir_with_env(root, cwd, Some(Path::new("cli-target")), Some(OsStr::new("/ignored"))),
            PathBuf::from("/work/sub/cli-target")
        );
    }
}
